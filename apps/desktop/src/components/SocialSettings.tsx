import { useEffect, useRef, useState } from 'react';
import type { Identity, IdentityKind, ProfileEdit, PublishReport, RelayEntry, SignerApi, SocialApi, SocialProfile, SocialSnapshot } from '../api/types';
import { socialErrorCode, socialErrorMessage } from '../api/socialErrors';
import { relayUrlPolicy } from '../api/relayUrls';
import { Dialog, Status, type LoadState } from './shared';
import './settings.css';
import { PresenceSettings } from './PresenceSettings';

const secretInput = { type: 'password', autoComplete: 'off', spellCheck: false } as const;
const kindLabels: Record<IdentityKind, string> = { local: 'Key on this PC', remote: 'Signer app', 'read-only': 'Watch-only' };
const kindHints: Record<IdentityKind, string> = {
    local: 'Your secret key is stored on this PC, protected by your Windows account.',
    remote: 'Your signer app holds the key and approves every change.',
    'read-only': "You can see this identity's friends, but you can't follow, unfollow or edit the profile.",
};
const choices = [
    { mode: 'create', title: 'Create new', hint: 'Make a new Nostr identity on this PC.' },
    { mode: 'signer', title: 'Use a signer app', hint: 'Keep your key in nsec.app, Amber or a bunker. Safest.' },
    { mode: 'import', title: 'Import key', hint: 'Use an nsec you already have.' },
    { mode: 'restore', title: 'Restore backup', hint: 'Use an ncryptsec backup and its password.' },
    { mode: 'watch', title: 'Watch an npub', hint: "See someone's friends without signing anything." },
] as const;
export function IdentityPanel({ api, identity, changed, corrupt = false }: {
    api: SocialApi & SignerApi; identity: Identity | null; changed: () => void; corrupt?: boolean;
}) {
    const [mode, setMode] = useState<'import' | 'restore' | 'watch' | 'signer' | 'backup' | 'remove' | null>(null);
    const [secret, setSecret] = useState('');
    const [password, setPassword] = useState('');
    const [repeat, setRepeat] = useState('');
    const [publicKey, setPublicKey] = useState('');
    const [backup, setBackup] = useState('');
    const [error, setError] = useState('');
    const [notice, setNotice] = useState('');
    const [busy, setBusy] = useState(false);
    const backupRequest = useRef(0);
    const [copied, setCopied] = useState(false);
    const copiedTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    useEffect(() => () => clearTimeout(copiedTimer.current), []);
    const clearSecrets = () => { setSecret(''); setPassword(''); setRepeat(''); };
    const close = () => { backupRequest.current++; clearSecrets(); setBackup(''); setMode(null); setError(''); setNotice(''); };
    const copy = async (text: string) => {
        try { await navigator.clipboard.writeText(text); setNotice('Copied.'); }
        catch { setError('Could not copy. Select and copy the text yourself.'); }
    };
    const copyNpub = async (npub: string) => {
        try {
            await navigator.clipboard.writeText(npub); setCopied(true);
            clearTimeout(copiedTimer.current); copiedTimer.current = setTimeout(() => setCopied(false), 2000);
        }
        catch { setError('Could not copy. Select and copy the text yourself.'); }
    };
    const create = async () => {
        setBusy(true); setError('');
        try { await api.createIdentity(); changed(); setNotice('Back up your new identity now.'); setMode('backup'); }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); }
    };
    const submit = async () => {
        if (backup) return;
        setError(''); setNotice('');
        if (mode === 'backup' && (password !== repeat || [...password].length < 8)) {
            setError(password !== repeat ? 'Passwords must match.' : 'Use at least 8 characters.'); clearSecrets(); return;
        }
        setBusy(true);
        clearSecrets();
        try {
            if (mode === 'backup') {
                const request = ++backupRequest.current;
                const exported = await api.exportIdentityBackup(password);
                if (request === backupRequest.current) setBackup(exported);
            }
            else {
                if (mode === 'import') await api.importIdentity(secret);
                if (mode === 'restore') await api.importEncryptedIdentity(secret, password);
                if (mode === 'watch') await api.watchIdentity(publicKey);
                if (mode === 'signer') await api.connectRemoteSigner(secret);
                if (mode === 'remove') await api.removeIdentity(true);
                setMode(null); setPublicKey(''); changed();
            }
        }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { clearSecrets(); setBusy(false); }
    };
    const choose = (choice: typeof choices[number]['mode']) => {
        if (choice === 'create') void create();
        else { setError(''); setMode(choice); }
    };
    const actions = !identity && !corrupt ? <>
        <p className="hint">Choose how nosblox should hold your Nostr identity.</p>
        <div className="settings-choices">{choices.map(choice => <button key={choice.mode} type="button" className={choice.mode === 'create' ? 'settings-choice is-primary' : 'settings-choice'} disabled={busy} onClick={() => choose(choice.mode)}>
            <strong>{choice.title}</strong><span className="hint">{choice.hint}</span>
        </button>)}</div>
    </> : <>
        {identity && <><p className="hint">{kindHints[identity.kind]}</p>
            <details className="identity-advanced"><summary>Advanced: your public key (npub)</summary><div className="social-key"><span className="mono">{identity.npub}</span><button className="small-btn" type="button" onClick={() => void copyNpub(identity.npub)}>{copied ? 'Copied' : 'Copy npub'}</button></div></details></>}
        <div className="actions">
            {identity?.kind === 'local' && <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('backup'); }}>Back up</button>}
            <button className="btn btn-danger" disabled={busy} onClick={() => { setError(''); setMode('remove'); }}>Remove</button>
        </div>
    </>;
    return <section className="panel settings-identity" aria-label="Nostr identity">
        <h2>Nostr identity{identity && <span className="badge b-plain">{kindLabels[identity.kind]}</span>}</h2>
        <div className="settings-body">{actions}
            {!mode && error && <p className="error-text" role="alert">{error}</p>}
            {!mode && notice && <p role="status">{notice}</p>}
        </div>
        {mode && <Dialog title={{ import: 'Import key', restore: 'Restore backup', watch: 'Watch an npub', signer: 'Use a signer app', backup: 'Back up identity', remove: 'Remove identity' }[mode]} onClose={close}>
            <form onSubmit={e => { e.preventDefault(); if (!busy) void submit(); }}>
                <fieldset disabled={busy}>
                    {mode === 'remove' && <p>Removing deletes the key from this PC. Without a backup it is lost forever.</p>}
                    {mode === 'remove' && identity?.kind === 'remote' && <p>Also revoke nosblox in your signer app.</p>}
                    {mode === 'import' && <label className="field">Secret key (nsec or hex)<input {...secretInput} value={secret} onChange={e => setSecret(e.target.value)}/></label>}
                    {mode === 'restore' && <label className="field">Backup (ncryptsec)<input {...secretInput} value={secret} onChange={e => setSecret(e.target.value)}/></label>}
                    {mode === 'watch' && <label className="field">Public key (npub)<input autoComplete="off" spellCheck={false} value={publicKey} onChange={e => setPublicKey(e.target.value)}/></label>}
                    {mode === 'signer' && <><label className="field">Connection string (bunker://...)<input {...secretInput} value={secret} onChange={e => setSecret(e.target.value)}/></label>
                    <p className="hint">Copy it from nsec.app, Amber or your bunker.</p></>}
                    {(mode === 'restore' || mode === 'backup' && !backup) && <label className="field">Password<input {...secretInput} value={password} onChange={e => setPassword(e.target.value)}/></label>}
                    {mode === 'backup' && !backup && <label className="field">Repeat password<input {...secretInput} value={repeat} onChange={e => setRepeat(e.target.value)}/></label>}
                    {backup && <><label className="field">Encrypted backup<textarea autoComplete="off" spellCheck={false} readOnly value={backup}/></label>
                    <p>Anyone with this backup and its password controls your identity. Store it offline.</p></>}
                    <div className="actions">
                        {backup ? <button type="button" className="btn" onClick={() => void copy(backup)}>Copy backup</button>
                            : <button className={mode === 'remove' ? 'btn btn-danger' : 'btn btn-play'} type="submit">{busy ? mode === 'signer' ? 'Waiting for approval in your signer app...' : 'Working…' : mode === 'signer' ? 'Connect' : mode === 'remove' ? 'Confirm remove' : mode === 'backup' ? 'Export backup' : mode === 'watch' ? 'Watch identity' : mode === 'restore' ? 'Restore identity' : 'Import identity'}</button>}
                        <button className="btn" type="button" disabled={busy} onClick={close}>{backup ? 'Close' : 'Cancel'}</button>
                    </div>
                </fieldset>
            </form>
            {error && <p className="error-text" role="alert">{error}</p>}{notice && <p role="status">{notice}</p>}
        </Dialog>}
    </section>;
}

const relayHost = (url: string) => { try { return new URL(url).host || url; } catch { return url; } };
/** `unsent`: the text for a save that went to no relay at all, when that is not a failure. */
export function PublishResults({ report, unsent }: { report: PublishReport | null; unsent?: string }) {
    if (!report) return null;
    const accepted = report.acceptedBy.length;
    const total = accepted + report.rejectedBy.length;
    return <div role="status" className="settings-results">
        {total === 0 && unsent ? <p>{unsent}</p>
            : accepted === 0 ? <p className="error-text">Not saved: no relay accepted it.</p> : <p>{`Saved to ${accepted} of ${total} ${total === 1 ? 'relay' : 'relays'}.`}</p>}
        {report.rejectedBy.length > 0 && <ul>{report.rejectedBy.map((relay, i) => <li key={`${relay.url}-${i}`}>{`${relayHost(relay.url)}: ${socialErrorMessage(relay.error)}`}</li>)}</ul>}
    </div>;
}
type Reported = { report: PublishReport | null; setReport: (report: PublishReport | null) => void };
export function ProfilePanel({ api, profile, changed, remote = false, report, setReport }: { api: SocialApi; profile: SocialProfile | null; changed: () => void; remote?: boolean } & Reported) {
    const initial = { name: profile?.name ?? '', displayName: profile?.displayName ?? '', about: profile?.about ?? '' };
    const [fields, setFields] = useState(initial);
    const [baseline, setBaseline] = useState(initial);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const dirty = (['name', 'displayName', 'about'] as const).some(field => fields[field] !== baseline[field]);
    const editFields = (next: typeof fields) => { setFields(next); setReport(null); };
    const save = async () => {
        const edit: ProfileEdit = {};
        for (const field of ['name', 'displayName', 'about'] as const) if (fields[field] !== baseline[field]) edit[field] = fields[field];
        setBusy(true); setError(''); setReport(null);
        try { setReport(await api.updateProfile(edit)); setBaseline(fields); changed(); }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); }
    };
    return <section className="panel" aria-label="Profile"><h2>Profile</h2><div className="settings-body">
        <form onSubmit={e => { e.preventDefault(); if (!busy) void save(); }}><fieldset className="settings-body" disabled={busy}>
            <label className="field">Name<input maxLength={64} value={fields.name} onChange={e => editFields({ ...fields, name: e.target.value })}/></label>
            <label className="field">Display name<input maxLength={64} value={fields.displayName} onChange={e => editFields({ ...fields, displayName: e.target.value })}/></label>
            <label className="field">About<textarea maxLength={500} value={fields.about} onChange={e => editFields({ ...fields, about: e.target.value })}/></label>
            <p className="hint settings-counter">{`${fields.about.length}/500`}</p>
            <div className="actions"><button className="btn" type="submit" disabled={!dirty}>{busy && remote ? 'Approve in your signer app...' : 'Save profile'}</button>{dirty && <span className="hint">Unsaved changes</span>}</div>
        </fieldset></form>
        {error && <p className="error-text" role="alert">{error}</p>}<PublishResults report={report}/>
    </div></section>;
}
const sameRelays = (a: RelayEntry[], b: RelayEntry[]) => a.length === b.length
    && a.every((relay, i) => relay.url === b[i]?.url && relay.read === b[i]?.read && relay.write === b[i]?.write
        && Boolean(relay.private) === Boolean(b[i]?.private) && Boolean(relay.plaintextConfirmed) === Boolean(b[i]?.plaintextConfirmed));
export function RelaysPanel({ api, initial, privateOnly = false, changed, remote = false, report, setReport }: { api: SocialApi; initial: RelayEntry[]; privateOnly?: boolean; changed: () => void; remote?: boolean } & Reported) {
    const [relays, setRelays] = useState(initial);
    const [privateOnlyMode, setPrivateOnlyMode] = useState(privateOnly);
    useEffect(() => { setPrivateOnlyMode(privateOnly); }, [privateOnly]);
    const [baseline, setBaseline] = useState(initial);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const focusNew = useRef(false);
    const lastInput = useRef<HTMLInputElement>(null);
    useEffect(() => { if (focusNew.current) { focusNew.current = false; lastInput.current?.focus(); } });
    const dirty = !sameRelays(relays, baseline);
    const invalid = relays.some(relay => {
        const policy = relayUrlPolicy(relay.url);
        return policy === 'invalid' || policy === 'lan-plaintext' && (!relay.private || !relay.plaintextConfirmed);
    });
    const edit = (next: RelayEntry[]) => { setRelays(next); setReport(null); };
    const change = (index: number, update: Partial<RelayEntry>) => edit(relays.map((relay, i) => i === index ? { ...relay, ...update } : relay));
    const save = async () => {
        if (invalid) return;
        setBusy(true); setError(''); setReport(null);
        try { const report = await api.setRelays(relays); setReport(report); setRelays(report.snapshot.relays); setBaseline(report.snapshot.relays); setPrivateOnlyMode(report.snapshot.privateOnly); changed(); }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); }
    };
    return <section className="panel" aria-label="Relays"><h2>Relays</h2><div className="settings-body">
        <p className="hint">Read relays are where nosblox looks for your friends' updates. Write relays are where your changes are published.</p>
        {privateOnlyMode && <p role="status">Private only: nosblox contacts only your private relays.{remote && " Your signer app's relay is still used for signing."}</p>}
        <form onSubmit={e => { e.preventDefault(); if (!busy && !invalid) void save(); }}><fieldset className="settings-body" disabled={busy}>
            {relays.map((relay, i) => <div className="social-relay" key={i}>
                <input className="social-relay-url" aria-label={`Relay ${i + 1} URL`} ref={i === relays.length - 1 ? lastInput : undefined} value={relay.url} spellCheck={false} onChange={e => change(i, { url: e.target.value, ...(relay.plaintextConfirmed ? { plaintextConfirmed: false } : {}) })}/>
                <label className="check"><input type="checkbox" checked={relay.read} onChange={e => change(i, { read: e.target.checked })}/>Read</label>
                <label className="check"><input type="checkbox" checked={relay.write} onChange={e => change(i, { write: e.target.checked })}/>Write</label>
                <label className="check"><input type="checkbox" checked={relay.private ?? false} onChange={e => change(i, { private: e.target.checked, ...(!e.target.checked ? { plaintextConfirmed: false } : {}) })}/>Private — don't publish</label>
                {relay.private && <span className="tag">Private</span>}
                {relayUrlPolicy(relay.url) === 'lan-plaintext' && <>
                    <p className="relay-warning" id={`relay-warning-${i}`} role="alert">This relay is unencrypted. Anyone on your network can read what passes through it. Use it only on a network you trust.</p>
                    <label className="check"><input type="checkbox" required aria-describedby={`relay-warning-${i}`} checked={relay.plaintextConfirmed ?? false} onChange={e => change(i, { plaintextConfirmed: e.target.checked, ...(e.target.checked ? { private: true } : {}) })}/>I understand</label>
                </>}
                {relay.url.trim() && relayUrlPolicy(relay.url) === 'invalid' && <p className="error-text" role="alert">{socialErrorMessage('INVALID_RELAY_URL:')}</p>}
                <button className="small-btn small-btn-danger" type="button" aria-label={`Remove relay ${i + 1}`} onClick={() => edit(relays.filter((_, index) => index !== i))}>Remove</button>
            </div>)}
            <div className="actions">
                <button className="btn" type="button" onClick={() => { focusNew.current = true; edit([...relays, { url: '', read: true, write: true }]); }}>Add relay</button>
                <button className="btn" type="submit" disabled={!dirty || invalid}>{busy && remote ? 'Approve in your signer app...' : 'Save relays'}</button>
                {dirty && <span className="hint">Unsaved changes</span>}
            </div>
        </fieldset></form>
        {error && <p className="error-text" role="alert">{error}</p>}<PublishResults report={report} unsent={report?.snapshot.privateOnly ? privateRelaysSaved : undefined}/>
    </div></section>;
}
/** A list of only private relays is kept on this PC and never published (nosblox-social `set_relays`). */
export const privateRelaysSaved = 'Saved on this PC. Private relays are never published, so no relay was asked.';
/** How many relays this identity uses, in words. */
export function relayCount(count: number): string {
    return count ? `You use ${count} ${count === 1 ? 'relay' : 'relays'}.` : 'No relays yet.';
}
export function SocialSettings({ api, revision, saved }: { api: SocialApi & SignerApi; revision: number; saved: () => void }) {
    const [retryRevision, setRetryRevision] = useState(0);
    const [load, setLoad] = useState<LoadState<{ identity: Identity | null; snapshot: SocialSnapshot | null; corrupt: boolean }>>({ status: 'loading' });
    // Reports live here so they survive the panel remount that follows a save.
    const [profileReport, setProfileReport] = useState<PublishReport | null>(null);
    const [relaysReport, setRelaysReport] = useState<PublishReport | null>(null);
    const retry = () => setRetryRevision(n => n + 1);
    useEffect(() => {
        let current = true;
        void (async () => {
            try {
                const identity = await api.getIdentity();
                if (!current) return;
                const snapshot = identity ? await api.getSocial() : null;
                if (current) setLoad({ status: 'ready', data: { identity, snapshot, corrupt: false } });
            }
            catch (e) {
                if (!current) return;
                setLoad(socialErrorCode(e) === 'IDENTITY_CORRUPT' ? { status: 'ready', data: { identity: null, snapshot: null, corrupt: true } } : { status: 'error', message: socialErrorMessage(e) });
            }
        })();
        return () => { current = false; };
    }, [api, revision, retryRevision]);
    const changed = () => { setProfileReport(null); setRelaysReport(null); retry(); saved(); };
    return <div className="settings-stack"><Status state={load} retry={retry}/>{load.status === 'ready' && <>
        {load.data.corrupt && <p role="alert" className="error-text">{socialErrorMessage('IDENTITY_CORRUPT:')}</p>}
        <IdentityPanel api={api} identity={load.data.identity} changed={changed} corrupt={load.data.corrupt}/>
        <PresenceSettings key={load.data.identity?.pubkey ?? 'none'} api={api} identity={load.data.identity} snapshot={load.data.snapshot} revision={revision}/>
        {load.data.identity && load.data.identity.kind !== 'read-only' && <ProfilePanel key={JSON.stringify(load.data.snapshot?.ownProfile)} api={api} profile={load.data.snapshot?.ownProfile ?? null} changed={saved} remote={load.data.identity.kind === 'remote'} report={profileReport} setReport={setProfileReport}/>}
        {load.data.identity && <details className="profile-advanced"><summary>Advanced: relays</summary><div className="advanced-body"><p className="hint">Relays are the servers that carry your friends list, invites and presence. {relayCount(load.data.snapshot?.relays.length ?? 0)}</p><RelaysPanel key={JSON.stringify(load.data.snapshot?.relays)} api={api} initial={load.data.snapshot?.relays ?? []} privateOnly={load.data.snapshot?.privateOnly ?? false} changed={saved} remote={load.data.identity.kind === 'remote'} report={relaysReport} setReport={setRelaysReport}/></div></details>}</>}
    </div>;
}
