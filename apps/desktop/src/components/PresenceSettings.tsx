import { useEffect, useRef, useState } from 'react';
import type { Identity, PresenceView, SocialApi, SocialSnapshot } from '../api/types';
import { contactName, untrustedText } from '../api/socialMapping';
import { presenceErrorMessage, presenceSettingsErrorMessage, socialErrorCode } from '../api/socialErrors';
import './presence.css';

/** S7.2a rule 4: why one read relay does not carry friends' status, in plain words. */
export const presenceRelayTexts = {
    summary: (live: number, total: number) => `Friends' status reaches you through ${live} of ${total} relays.`,
    details: (count: number) => count === 1 ? '1 relay does not carry it' : `${count} relays do not carry it`,
    recheck: 'Check again',
    reasons: {
        RELAY_AUTH_REQUIRED: 'This relay asks for a sign-in. nosblox signs in only to relays on your own list.',
        RELAY_AUTH_REFUSED: 'nosblox signed in with your identity, and this relay still refused.',
    } as Record<string, string>,
    fallback: "Not connected for friends' status right now.",
} as const;
export const presenceTexts = {
    title: 'Online status',
    about: 'Friends see when you are online. A friend is someone you follow who follows you back. Nobody else sees your status.',
    appearOffline: 'Appear offline',
    appearOfflineHint: 'Friends see you as offline. You still see who is online.',
    remote: 'Online status needs a key on this PC for now. Your signer app cannot encrypt it yet.',
    readOnly: 'Watch-only identities cannot send or receive online status.',
    noIdentity: 'Add a Nostr identity first.',
    waiting: 'Waiting for a presence connection.',
    offlineNotSent: (name: string) => `Couldn't tell ${name} you went offline. Their app shows you as offline within 3 minutes.`,
} as const;
/** The plain reason for a relay's error code; any other text gets the neutral fallback, never the raw reason. */
export function relayReason(error: string | null): string {
    const code = error?.match(/^([A-Z_]+):/)?.[1];
    return code && Object.hasOwn(presenceRelayTexts.reasons, code) ? presenceRelayTexts.reasons[code]! : presenceRelayTexts.fallback;
}
const MAX_RELAY_TEXT = 200;
const observedTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
type RelayProblem = { at: number; count: number; reasons: string[] };
const initial: PresenceView = { appearOffline: false, contacts: [], live: false, settingsError: null };

/** The one global Appear offline choice (multiplayer-m3.md D6). Used in Settings and on the friends list. */
export function useAppearOffline(api: SocialApi, identity: Identity | null, revision: number) {
    const [presence, setPresence] = useState<PresenceView>(initial);
    const [loading, setLoading] = useState(true);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [offlineUndelivered, setOfflineUndelivered] = useState<{ pubkey: string; npub: string }[]>([]);
    useEffect(() => {
        let current = true;
        setPresence(initial); setLoading(true); setError(''); setOfflineUndelivered([]);
        void api.getPresence().then(value => { if (current) setPresence(value); }, e => { if (current) setError(presenceErrorMessage(e)); })
            .finally(() => { if (current) setLoading(false); });
        return () => { current = false; };
    }, [api, identity?.pubkey, revision]);
    const save = async (appearOffline: boolean) => {
        setBusy(true); setError(''); setOfflineUndelivered([]);
        try {
            const result = await api.setPresence(appearOffline);
            setPresence(result.presence); setOfflineUndelivered(result.offlineUndelivered);
            if (result.statusError) setError(presenceErrorMessage(result.statusError));
        }
        catch (e) {
            setError(presenceErrorMessage(e));
            // A send may fail after the choice was saved. Read the actual setting
            // back; never claim that the previous setting survived.
            try {
                const actual = await api.getPresence();
                setPresence(actual);
                if (actual.settingsError && socialErrorCode(e) === 'IO') setError('');
            } catch { /* Keep the last known state if the backend is unavailable. */ }
        }
        finally { setBusy(false); }
    };
    return { presence, setPresence, loading, busy, error, setError, offlineUndelivered, save };
}

/** Called as a function (not a component) so both panels render the same plain label. */
export function appearOfflineSwitch({ checked, disabled, save }: { checked: boolean; disabled: boolean; save: (appearOffline: boolean) => void }) {
    return <label className="check presence-appear-offline"><input type="checkbox" role="switch" checked={checked} disabled={disabled} onChange={e => save(e.target.checked)}/>{presenceTexts.appearOffline}</label>;
}

export function PresenceSettings({ api, identity, snapshot, revision }: { api: SocialApi; identity: Identity | null; snapshot: SocialSnapshot | null; revision: number }) {
    const { presence, setPresence, loading, busy, error, setError, offlineUndelivered, save } = useAppearOffline(api, identity, revision);
    const owner = identity?.pubkey;
    /** Check again: reads the view once more and changes nothing else on the panel. */
    const [checking, setChecking] = useState(false);
    const recheckRequest = useRef(0);
    useEffect(() => {
        setChecking(false);
        return () => { recheckRequest.current++; };
    }, [api, owner, revision]);
    const recheck = async () => {
        const request = ++recheckRequest.current;
        const current = () => recheckRequest.current === request;
        setChecking(true);
        try { const result = await api.getPresence(); if (current()) setPresence(result); }
        catch (e) { if (current()) setError(presenceErrorMessage(e)); }
        finally { if (current()) setChecking(false); }
    };
    const local = identity?.kind === 'local';
    const relays = local ? presence.relays ?? [] : [];
    const notLive = relays.filter(relay => !relay.live);
    const previousOwner = useRef(owner);
    const [lastRelayProblem, setLastRelayProblem] = useState<RelayProblem | null>(null);
    // Remember only one observation for this visit; keep no URLs or raw errors in the history.
    useEffect(() => {
        if (previousOwner.current !== owner) {
            previousOwner.current = owner;
            setLastRelayProblem(null);
            return;
        }
        if (loading || !local) return;
        const failed = (presence.relays ?? []).filter(relay => !relay.live);
        if (failed.length) setLastRelayProblem({
            at: Date.now(), count: failed.length, reasons: [...new Set(failed.map(relay => relayReason(relay.error)))],
        });
    }, [owner, local, loading, presence]);
    const recovered = local && !loading && previousOwner.current === owner && notLive.length === 0 ? lastRelayProblem : null;
    const contacts = snapshot?.contacts ?? [];
    return <section className="panel presence-settings" aria-label={presenceTexts.title}>
        <h2>{presenceTexts.title}</h2>
        <p>{presenceTexts.about}</p>
        {loading && <p role="status">Loading online status…</p>}
        {appearOfflineSwitch({ checked: presence.appearOffline, disabled: loading || busy || !identity, save: appearOffline => void save(appearOffline) })}
        <p className="hint">{presenceTexts.appearOfflineHint}</p>
        {!identity && <p className="hint">{presenceTexts.noIdentity}</p>}
        {identity && identity.kind !== 'local' && <p className="hint">{identity.kind === 'remote' ? presenceTexts.remote : presenceTexts.readOnly}</p>}
        {local && !loading && !presence.live && <p className="hint">{presenceTexts.waiting}</p>}
        {relays.length > 0 && <section className="presence-relays" aria-label="Relay health">
            <h3>Relay health</h3>
            <p className="hint">{presenceRelayTexts.summary(relays.length - notLive.length, relays.length)}</p>
            {notLive.length > 0 && <details><summary>{presenceRelayTexts.details(notLive.length)}</summary><ul>{notLive.map(relay =>
                <li key={relay.url}><bdi className="mono">{untrustedText(relay.url, MAX_RELAY_TEXT)}</bdi><span className="hint">{relayReason(relay.error)}</span></li>)}</ul></details>}
            {notLive.length > 0 && <button className="small-btn" disabled={loading || busy || checking} onClick={() => void recheck()}>{presenceRelayTexts.recheck}</button>}
            {recovered && <details><summary>Last observed relay problem this visit</summary>
                <p className="hint">{recovered.count === 1 ? '1 relay was not connected' : `${recovered.count} relays were not connected`} · <time dateTime={new Date(recovered.at).toISOString()}>{observedTime.format(recovered.at)}</time></p>
                <ul>{recovered.reasons.map(reason => <li key={reason}>{reason}</li>)}</ul>
            </details>}
        </section>}
        {snapshot?.privateOnly && <p className="hint">Friends receive your status only through a private relay you both added.</p>}
        {busy && <p role="status">Saving online status…</p>}
        {presence.settingsError && <p className="error-text" role="alert">{presenceSettingsErrorMessage(presence.settingsError)}</p>}
        {offlineUndelivered.map(friend => {
            const contact = contacts.find(contact => contact.pubkey === friend.pubkey);
            const name = contact ? contactName(contact) : friend.npub;
            return <p className="error-text" role="alert" key={friend.pubkey}>{presenceTexts.offlineNotSent(name)}</p>;
        })}
        {error && <p className="error-text" role="alert">{error}</p>}
    </section>;
}
