import { useEffect, useRef, useState } from 'react';
import type { Identity, ProfileEdit, PublishReport, RelayEntry, SignerApi, SocialApi, SocialProfile, SocialSnapshot } from '../api/types';
import { socialErrorCode, socialErrorMessage } from '../api/socialErrors';
import { Dialog, Status, type LoadState } from './shared';

const secretInput = { type: 'password', autoComplete: 'off', spellCheck: false } as const;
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
    const clearSecrets = () => { setSecret(''); setPassword(''); setRepeat(''); };
    const close = () => { backupRequest.current++; clearSecrets(); setBackup(''); setMode(null); setError(''); setNotice(''); };
    const copy = async (text: string) => {
        try { await navigator.clipboard.writeText(text); setNotice('Copied.'); }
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
    const actions = <>{!identity && !corrupt ? <div className="actions">
        <button className="btn" disabled={busy} onClick={() => void create()}>Create new</button>
        <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('import'); }}>Import key</button>
        <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('restore'); }}>Restore backup</button>
        <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('watch'); }}>Watch an npub</button>
        <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('signer'); }}>Use a signer app</button>
    </div> : <>
        {identity && <><p className="mono social-key">{identity.npub}</p><button className="small-btn" onClick={() => void copy(identity.npub)}>Copy npub</button>
        <p>{identity.kind === 'local' ? 'Key on this PC' : identity.kind === 'remote' ? 'Signer app' : 'Watch-only'}</p>
        {identity.kind === 'local' && <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('backup'); }}>Back up</button>}</>}
        <button className="btn" disabled={busy} onClick={() => { setError(''); setMode('remove'); }}>Remove</button>
    </>}</>;
    return <section className="panel" aria-label="Nostr identity"><h2>Nostr identity</h2>{actions}
        {!mode && error && <p className="error-text" role="alert">{error}</p>}
        {!mode && notice && <p role="status">{notice}</p>}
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
                    <button type="button" className="btn" onClick={() => void copy(backup)}>Copy backup</button>
                    <p>Anyone with this backup and its password controls your identity. Store it offline.</p></>}
                    {!backup && <button className="btn btn-play" type="submit">{busy ? mode === 'signer' ? 'Waiting for approval in your signer app...' : 'Working…' : mode === 'signer' ? 'Connect' : mode === 'remove' ? 'Confirm remove' : mode === 'backup' ? 'Export backup' : mode === 'watch' ? 'Watch identity' : mode === 'restore' ? 'Restore identity' : 'Import identity'}</button>}
                </fieldset>
                <button className="btn" type="button" disabled={busy} onClick={close}>{backup ? 'Close' : 'Cancel'}</button>
            </form>
            {error && <p className="error-text" role="alert">{error}</p>}{notice && <p role="status">{notice}</p>}
        </Dialog>}
    </section>;
}

export function PublishResults({ report }: { report: PublishReport | null }) {
    return report && <div role="status">{report.acceptedBy.map(url => <p key={url}>{url}: accepted</p>)}
        {report.rejectedBy.map((relay, i) => <p key={`${relay.url}-${i}`}>{relay.url}: rejected — {socialErrorMessage(relay.error)}</p>)}</div>;
}
export function ProfilePanel({ api, profile, changed, remote = false }: { api: SocialApi; profile: SocialProfile | null; changed: () => void; remote?: boolean }) {
    const initial = { name: profile?.name ?? '', displayName: profile?.displayName ?? '', about: profile?.about ?? '' };
    const [fields, setFields] = useState(initial);
    const [baseline, setBaseline] = useState(initial);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const [report, setReport] = useState<PublishReport | null>(null);
    const save = async () => {
        const edit: ProfileEdit = {};
        for (const field of ['name', 'displayName', 'about'] as const) if (fields[field] !== baseline[field]) edit[field] = fields[field];
        setBusy(true); setError(''); setReport(null);
        try { setReport(await api.updateProfile(edit)); setBaseline(fields); changed(); }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); }
    };
    return <section className="panel" aria-label="Profile"><h2>Profile</h2><form onSubmit={e => { e.preventDefault(); if (!busy) void save(); }}><fieldset disabled={busy}>
        <label className="field">Name<input maxLength={64} value={fields.name} onChange={e => setFields({ ...fields, name: e.target.value })}/></label>
        <label className="field">Display name<input maxLength={64} value={fields.displayName} onChange={e => setFields({ ...fields, displayName: e.target.value })}/></label>
        <label className="field">About<textarea maxLength={500} value={fields.about} onChange={e => setFields({ ...fields, about: e.target.value })}/></label>
        <button className="btn" type="submit">{busy && remote ? 'Approve in your signer app...' : 'Save profile'}</button></fieldset></form>{error && <p className="error-text" role="alert">{error}</p>}<PublishResults report={report}/></section>;
}
export function RelaysPanel({ api, initial, changed, remote = false }: { api: SocialApi; initial: RelayEntry[]; changed: () => void; remote?: boolean }) {
    const [relays, setRelays] = useState(initial);
    const [report, setReport] = useState<PublishReport | null>(null);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const change = (index: number, edit: Partial<RelayEntry>) => setRelays(relays.map((relay, i) => i === index ? { ...relay, ...edit } : relay));
    const save = async () => {
        setBusy(true); setError(''); setReport(null);
        try { const report = await api.setRelays(relays); setReport(report); setRelays(report.snapshot.relays); changed(); }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); }
    };
    return <section className="panel" aria-label="Relays"><h2>Relays</h2><form onSubmit={e => { e.preventDefault(); if (!busy) void save(); }}><fieldset disabled={busy}>
        {relays.map((relay, i) => <div className="social-relay" key={i}>
            <label className="field">Relay {i + 1} URL<input value={relay.url} spellCheck={false} onChange={e => change(i, { url: e.target.value })}/></label>
            <label className="check"><input type="checkbox" checked={relay.read} onChange={e => change(i, { read: e.target.checked })}/>Read</label>
            <label className="check"><input type="checkbox" checked={relay.write} onChange={e => change(i, { write: e.target.checked })}/>Write</label>
            <button className="small-btn" type="button" aria-label={`Remove relay ${i + 1}`} onClick={() => setRelays(relays.filter((_, index) => index !== i))}>Remove</button>
        </div>)}
        <div className="actions"><button className="btn" type="button" onClick={() => setRelays([...relays, { url: '', read: true, write: true }])}>Add row</button><button className="btn" type="submit">{busy && remote ? 'Approve in your signer app...' : 'Save relays'}</button></div>
        </fieldset></form>{error && <p className="error-text" role="alert">{error}</p>}<PublishResults report={report}/></section>;
}
export function SocialSettings({ api, revision, saved }: { api: SocialApi & SignerApi; revision: number; saved: () => void }) {
    const [retryRevision, setRetryRevision] = useState(0);
    const [load, setLoad] = useState<LoadState<{ identity: Identity | null; snapshot: SocialSnapshot | null; corrupt: boolean }>>({ status: 'loading' });
    const retry = () => setRetryRevision(n => n + 1);
    useEffect(() => {
        let current = true;
        void (async () => {
            try {
                const identity = await api.getIdentity();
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
    const changed = () => { retry(); saved(); };
    return <div className="settings-stack"><Status state={load} retry={retry}/>{load.status === 'ready' && <>
        {load.data.corrupt && <p role="alert" className="error-text">{socialErrorMessage('IDENTITY_CORRUPT:')}</p>}
        <IdentityPanel api={api} identity={load.data.identity} changed={changed} corrupt={load.data.corrupt}/>
        {load.data.identity && load.data.identity.kind !== 'read-only' && <ProfilePanel key={JSON.stringify(load.data.snapshot?.ownProfile)} api={api} profile={load.data.snapshot?.ownProfile ?? null} changed={saved} remote={load.data.identity.kind === 'remote'}/>}
        {load.data.identity && <RelaysPanel key={JSON.stringify(load.data.snapshot?.relays)} api={api} initial={load.data.snapshot?.relays ?? []} changed={saved} remote={load.data.identity.kind === 'remote'}/>}</>}
    </div>;
}
