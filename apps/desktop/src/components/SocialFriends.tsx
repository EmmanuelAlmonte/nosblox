import { useEffect, useState } from 'react';
import type { Contact, Identity, SocialApi, SocialSnapshot } from '../api/types';
import { contactName } from '../api/socialMapping';
import { socialErrorMessage } from '../api/socialErrors';
import { Dialog } from './shared';
import './social.css';

export function lastSynced(syncedAt: number | null, now = Date.now()): string {
    if (syncedAt === null) return 'Not synced yet';
    const minutes = Math.max(0, Math.floor((now / 1000 - syncedAt) / 60));
    return `Last synced ${minutes === 0 ? 'just now' : minutes < 60 ? `${minutes} minute${minutes === 1 ? '' : 's'} ago` : minutes < 1440 ? `${Math.floor(minutes / 60)} hour${Math.floor(minutes / 60) === 1 ? '' : 's'} ago` : `${Math.floor(minutes / 1440)} day${Math.floor(minutes / 1440) === 1 ? '' : 's'} ago`}`;
}
export function SocialFriends({ api, revision, settings, changed }: {
    api: SocialApi; revision: number; settings: () => void; changed: () => void;
}) {
    const [snapshot, setSnapshot] = useState<SocialSnapshot | null>(null);
    const [identity, setIdentity] = useState<Identity | null>(null);
    const [loading, setLoading] = useState(true);
    const [busy, setBusy] = useState(false);
    const [signing, setSigning] = useState(false);
    const [error, setError] = useState('');
    const [target, setTarget] = useState('');
    const [petname, setPetname] = useState('');
    const [removing, setRemoving] = useState<Contact | null>(null);
    const [, setClock] = useState(0);
    useEffect(() => { const timer = setInterval(() => setClock(n => n + 1), 60_000); return () => clearInterval(timer); }, []);
    useEffect(() => {
        let current = true;
        setLoading(true); setError(''); setSnapshot(null); setIdentity(null);
        void (async () => {
            try {
                const [cached, identity] = await Promise.all([api.getSocial(), api.getIdentity()]);
                if (!current) return;
                setSnapshot(cached); setIdentity(identity); setLoading(false);
                if (!cached) return;
                setBusy(true);
                const report = await api.syncSocial();
                if (current) { setSnapshot(report.snapshot); changed(); }
            }
            catch (e) { if (current) setError(socialErrorMessage(e)); }
            finally { if (current) { setLoading(false); setBusy(false); } }
        })();
        return () => { current = false; };
        // changed only refreshes the header; it does not change this request's inputs.
    }, [api, revision]);
    const act = async (action: 'sync' | 'follow' | 'unfollow') => {
        setBusy(true); setSigning(action !== 'sync'); setError('');
        try {
            const report = action === 'sync' ? await api.syncSocial() : action === 'follow' ? await api.follow(target, petname || undefined) : await api.unfollow(removing!.pubkey);
            setSnapshot(report.snapshot); changed();
            if (action === 'follow') { setTarget(''); setPetname(''); }
            if (action === 'unfollow') setRemoving(null);
        }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); setSigning(false); }
    };
    return <section className="panel social-friends" aria-label="Friends"><h2>Friends</h2>
        {loading ? <p role="status">Loading friends…</p> : snapshot ? <>
            <button className="small-btn" disabled={busy} onClick={() => void act('sync')}>Sync</button><p className="hint">{lastSynced(snapshot.syncedAt)}</p>
            {identity?.kind === 'read-only' && <p className="hint">Watch-only: you can't change this list from nosblox.</p>}
            {snapshot.contacts.length === 0 && <p>No friends yet.</p>}
            {snapshot.contacts.map(contact => <div className="social-contact" key={contact.pubkey}><div className="who"><strong>{contactName(contact)}</strong>
                {contact.profile?.nip05 && <p className="hint">says they are {contact.profile.nip05}</p>}</div>
                {identity && identity.kind !== 'read-only' && <button className="small-btn" disabled={busy} aria-label={`Unfollow ${contactName(contact)}`} onClick={() => { setError(''); setRemoving(contact); }}>Unfollow</button>}</div>)}
            {identity && identity.kind !== 'read-only' && <form onSubmit={e => { e.preventDefault(); if (!busy) void act('follow'); }}><fieldset disabled={busy}>
                <label className="field">Add friend (npub/nprofile)<input autoComplete="off" spellCheck={false} value={target} onChange={e => setTarget(e.target.value)}/></label>
                <label className="field">Nickname (optional)<input value={petname} onChange={e => setPetname(e.target.value)}/></label>
                <button className="btn" type="submit" disabled={!target.trim()}>{busy && signing && !removing && identity.kind === 'remote' ? 'Approve in your signer app...' : 'Add friend'}</button></fieldset></form>}
        </> : !error && <p>Add an identity in <button className="small-btn" onClick={settings}>Settings</button> to see your friends.</p>}
        {error && !removing && <p className="error-text" role="alert">{error}</p>}
        {removing && <Dialog title="Unfollow friend" onClose={() => { setRemoving(null); setError(''); }}><p>Unfollow {contactName(removing)}?</p>
            <button className="btn" disabled={busy} onClick={() => void act('unfollow')}>{busy && signing && identity?.kind === 'remote' ? 'Approve in your signer app...' : 'Confirm unfollow'}</button>
            <button className="btn" disabled={busy} onClick={() => { setRemoving(null); setError(''); }}>Cancel</button>
            {error && <p className="error-text" role="alert">{error}</p>}</Dialog>}
    </section>;
}
