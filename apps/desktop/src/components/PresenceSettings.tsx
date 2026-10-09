import { useEffect, useState } from 'react';
import { MAX_PRESENCE_RECIPIENTS, type Identity, type PresenceView, type SocialApi, type SocialSnapshot } from '../api/types';
import { contactName } from '../api/socialMapping';
import { presenceErrorMessage, presenceSettingsErrorMessage, socialErrorCode } from '../api/socialErrors';
import './presence.css';

const off: PresenceView = { enabled: false, shared: [], contacts: [], live: false, settingsError: null };
export function PresenceSettings({ api, identity, snapshot, revision }: { api: SocialApi; identity: Identity | null; snapshot: SocialSnapshot | null; revision: number }) {
    const [presence, setPresence] = useState<PresenceView>(off);
    const [query, setQuery] = useState('');
    const [loading, setLoading] = useState(true);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [offlineUndelivered, setOfflineUndelivered] = useState<{ pubkey: string; npub: string }[]>([]);
    useEffect(() => {
        let current = true;
        setPresence(off); setLoading(true); setError(''); setQuery(''); setOfflineUndelivered([]);
        void api.getPresence().then(value => { if (current) setPresence(value); }, e => { if (current) setError(presenceErrorMessage(e)); })
            .finally(() => { if (current) setLoading(false); });
        return () => { current = false; };
    }, [api, identity?.pubkey, revision]);
    const shared = presence.shared.map(contact => contact.pubkey);
    const save = async (enabled: boolean, picked: string[]) => {
        setBusy(true); setError(''); setOfflineUndelivered([]);
        try {
            const result = await api.setPresence(enabled, picked);
            setPresence(result.presence); setOfflineUndelivered(result.offlineUndelivered);
            if (result.statusError) setError(presenceErrorMessage(result.statusError));
        }
        catch (e) {
            setError(presenceErrorMessage(e));
            // A send may fail after consent was persisted. Read the actual
            // settings back; never claim that the previous setting survived.
            try {
                const actual = await api.getPresence();
                setPresence(actual);
                if (actual.settingsError && socialErrorCode(e) === 'IO') setError('');
            } catch { /* Keep the last known state if the backend is unavailable. */ }
        }
        finally { setBusy(false); }
    };
    const contacts = snapshot?.contacts ?? [];
    const needle = query.trim().toLowerCase();
    const shown = contacts.filter(contact => !needle || [contactName(contact), contact.npub, contact.pubkey].some(text => text.toLowerCase().includes(needle)));
    const disabled = loading || busy || !identity;
    return <section className="panel presence-settings" aria-label="Online status">
        <h2>Online status</h2>
        <p>Friends you choose see when you're online or playing. Nobody else does.</p>
        {loading && <p role="status">Loading online status…</p>}
        <label className="check"><input type="checkbox" role="switch" checked={presence.enabled} disabled={disabled} onChange={e => void save(e.target.checked, shared)}/>Online status</label>
        {!identity && <p className="hint">Add a Nostr identity first.</p>}
        {identity && identity.kind !== 'local' && <p className="hint">{identity.kind === 'remote' ? 'Online status needs a key on this PC for now. Your signer app cannot encrypt it yet.' : 'Watch-only identities cannot send or receive online status.'}</p>}
        {presence.enabled && shared.length === 0 && <p className="hint">Sharing with nobody</p>}
        {presence.enabled && !presence.live && <p className="hint">Waiting for a presence connection.</p>}
        {snapshot?.privateOnly && <p className="hint">Friends receive your status only through a private relay you both added.</p>}
        <fieldset disabled={disabled || identity?.kind !== 'local'}>
            <legend>Share my status with</legend>
            <label className="field">Search friends<input type="search" autoComplete="off" value={query} onChange={e => setQuery(e.target.value)}/></label>
            <p className="hint" role="status">{shared.length} of {MAX_PRESENCE_RECIPIENTS}</p>
            {contacts.length === 0 && <p className="hint">No friends yet.</p>}
            {contacts.length > 0 && shown.length === 0 && <p className="hint">No friends match your search.</p>}
            <div className="presence-picker">{shown.map(contact => {
                const picked = shared.includes(contact.pubkey);
                return <label className="check" key={contact.pubkey}><input type="checkbox" checked={picked} disabled={!picked && shared.length >= MAX_PRESENCE_RECIPIENTS}
                    onChange={e => void save(presence.enabled, e.target.checked ? [...shared, contact.pubkey] : shared.filter(key => key !== contact.pubkey))}/>{contactName(contact)}</label>;
            })}</div>
        </fieldset>
        {busy && <p role="status">Saving online status…</p>}
        {presence.settingsError && <p className="error-text" role="alert">{presenceSettingsErrorMessage(presence.settingsError)}</p>}
        {offlineUndelivered.map(friend => {
            const contact = contacts.find(contact => contact.pubkey === friend.pubkey);
            const name = contact ? contactName(contact) : friend.npub;
            return <p className="error-text" role="alert" key={friend.pubkey}>Couldn't tell {name} you went offline. Their app will show you as away until it expires.</p>;
        })}
        {error && <p className="error-text" role="alert">{error}</p>}
    </section>;
}
