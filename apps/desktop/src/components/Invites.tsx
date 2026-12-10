import { useEffect, useRef, useState } from 'react';
import type { PortSession, Compat, HostedInvite, Identity, InviteLists, InviteSyncReport, Join, JoinAddressCheck, LauncherApi, ReceivedInvite, SocialSnapshot } from '../api/types';
import { MAX_PACKAGE_TEXT, boundedText, contactName, shortNpub, visibleText } from '../api/socialMapping';
import { clockBehindTimes, clockResetTexts, inviteErrorMessage, socialErrorCode } from '../api/socialErrors';
import { PORT_ID } from '../api/ports';
import { mockMode } from '../features';
import { lastSynced } from './SocialFriends';
import { Dialog, type Notify } from './shared';
import { CopyMyKey } from './CopyMyKey';
import { portRunningHere, startLobbyJoin } from './LobbyInvites';
import { arrangeHosted, arrangeReceived, exactTime, expiresSoon, inThisLobby, isoTime, joinedLobby, mayBeInLobby, receivedDeadline, receivedSentAt, relativeTime, supersededText, useMinuteClock, type EarlierInvite } from './inviteTimes';
import { action as diagAction, inlineError } from '../diag';
import { inQuietHours, observeInviteArrivals, readArrivalPreferences, saveArrivalPreferences, type ArrivalBaseline, type ArrivalPreferences } from './inviteArrivalNotices';
import './invites.css';

export const inviteIdentityNote = (identity: Identity | null): string => identity?.kind === 'remote'
    ? 'Invites need a key on this PC for now.' : identity?.kind === 'read-only'
        ? "Watch-only: you can't receive or send invites with this identity." : identity ? '' : 'Add a Nostr identity in Settings to use invites.';
function internetError(error: unknown, role: 'host' | 'join'): string {
    const code = (typeof error === 'string' ? error : error instanceof Error ? error.message : '').split(':', 1)[0];
    switch (code) {
        case 'INTERNET_CONFIG':
        case 'INTERNET_PLATFORM': return 'Internet play isn’t available on this PC.';
        case 'INTERNET_INVITE': return role === 'join' ? 'This invite is no longer usable. Sync your invites or ask for a new one.' : 'This invite is no longer usable. Sync your invites or send a new one.';
        case 'SESSION_RUNNING': return 'Stop the current BO2Rust session first.';
        case 'CONTENT_MISSING':
        case 'INTERNET_RUNTIME': return 'Finish approved BO2Rust setup before playing over the internet.';
        case 'INTERNET_SIGNAL': return role === 'join'
            ? 'Couldn’t connect to the private Internet session. Check that your friend started hosting over the internet, or ask for a new invite.'
            : 'Couldn’t connect the private Internet seat. Check that your friend is ready, then send a new invite.';
        default: return role === 'join' ? 'Couldn’t join over the internet.' : 'Internet hosting couldn’t start.';
    }
}
export const privateInviteNote = 'Friends receive invites only through a private relay you both use.';
export function compatLabel(compat: Compat | null): string {
    switch (compat?.status) {
        case 'ready': return 'Ready to join';
        case 'installRequired': return 'Install required';
        case 'updateRequired': return `Update required: installed ${boundedText(compat.installed, MAX_PACKAGE_TEXT)}, wanted ${boundedText(compat.wanted, MAX_PACKAGE_TEXT)}`;
        case 'hashMismatch': return 'Hash mismatch';
        default: return 'Compatibility unknown';
    }
}
export { visibleText };
export const joinText = (join: Join): string => join.kind === 'game-link' ? visibleText(join.value)
    : `${join.host.includes(':') ? `[${join.host}]` : join.host}:${join.port}`;
type SyncSummary = InviteSyncReport['summary'];
type RelayScan = SyncSummary['relays'][number];
/**
 * A relay scan that may have missed messages. Since S8.1 signal F2 the crate
 * reports `stalledPage` only for a full page with no new ids, so it is a real
 * stop. `windowBoundary` is a full page at the window start and is not shown.
 */
const incompleteScan = (relay: RelayScan): boolean => relay.stoppedBy !== 'windowBoundary'
    && (relay.error !== null || relay.stoppedBy !== null || !relay.complete);
/** True when a relay failed, hit a fetch limit or failed on a later page. */
export const syncIncomplete = (summary: SyncSummary): boolean => summary.failed.length > 0
    || summary.relays.some(incompleteScan) || (summary.truncated && summary.relays.length === 0);
export function connectionText(check: JoinAddressCheck): string {
    switch (check.status) {
        case 'reachable': return `Reachable (${check.elapsedMs} ms)`;
        case 'refused': return 'Connection refused';
        case 'timedOut': return 'Connection timed out';
        case 'failed': return `Connection failed: ${inviteErrorMessage(check.error)}`;
    }
}
const controls = (value: string) => [...value].some(char => char.charCodeAt(0) < 32 || char.charCodeAt(0) >= 127 && char.charCodeAt(0) <= 159);
/** Match IP literal syntax without DNS, sockets or a browser navigation. The API also checks usability. */
const isIpLiteral = (host: string): boolean => {
    if (host.includes(':')) {
        if (!/^[a-fA-F0-9:.]+$/.test(host)) return false;
        try { new URL(`http://[${host}]`); return true; } catch { return false; }
    }
    const bytes = host.split('.');
    return bytes.length === 4 && bytes.every(byte => /^(0|[1-9][0-9]{0,2})$/.test(byte) && Number(byte) <= 255);
};
/** The raw host error when it is SIGNAL_CLOCK_BEHIND (S7.2b F3), else null. */
const clockBehind = (e: unknown): string | null => socialErrorCode(e) === 'SIGNAL_CLOCK_BEHIND' ? (typeof e === 'string' ? e : e instanceof Error ? e.message : '') : null;
const localTime = (seconds: number) => new Date(seconds * 1000).toLocaleString();
const validPort = (port: string) => /^[0-9]+$/.test(port) && Number(port) >= 1 && Number(port) <= 65535;

export function JoinDetailsDialog({ api, inviteId, name, onClose, sent, notify }: {
    api: LauncherApi; inviteId: string; name: string; onClose: () => void;
    sent: (invite: HostedInvite) => void; notify: Notify;
}) {
    const [kind, setKind] = useState<Join['kind']>('game-link');
    const [link, setLink] = useState('');
    const [port, setPort] = useState('25565');
    const [host, setHost] = useState('');
    const [candidates, setCandidates] = useState<Extract<Join, { kind: 'address' }>[]>([]);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const working = useRef(false);
    const generation = useRef(0);
    useEffect(() => () => { generation.current++; }, []);
    const fail = (e: unknown) => { const message = inviteErrorMessage(e); setError(message); notify(message, 'error'); };
    const fill = async () => {
        if (working.current) return;
        if (!validPort(port)) { fail('INVALID_ADDRESS: port'); return; }
        working.current = true; setBusy(true); setError('');
        const request = ++generation.current;
        try {
            const found = await api.joinCandidates(Number(port));
            if (request === generation.current) setCandidates(found);
        } catch (e) { if (request === generation.current) fail(e); }
        finally { if (request === generation.current) { working.current = false; setBusy(false); } }
    };
    const send = async () => {
        if (working.current) return;
        if (kind === 'game-link' && (!link.trim() || [...link].length > 512 || controls(link))) { fail('SIGNAL_INVALID: game link'); return; }
        if (kind === 'address' && (!validPort(port) || !isIpLiteral(host))) { fail('INVALID_ADDRESS: literal'); return; }
        working.current = true; setBusy(true); setError('');
        const request = ++generation.current;
        try {
            const result = await api.sendJoinDetails(inviteId, kind === 'game-link' ? { kind, value: link } : { kind, host, port: Number(port) });
            notify(`Join details sent to ${name}.`, 'success');
            if (request === generation.current) { sent(result.invite); onClose(); }
        } catch (e) { if (request === generation.current) fail(e); }
        finally { if (request === generation.current) { working.current = false; setBusy(false); } }
    };
    return <Dialog title={`Send join details to ${name}`} onClose={onClose}>
        <p>The game's own networking carries play; nosblox only passes these details to {name}.</p>
        <form className="invite-details" onSubmit={event => { event.preventDefault(); void send(); }}>
            <fieldset disabled={busy}><legend>Join using</legend><div className="actions">
                <label className="check"><input type="radio" name="join-kind" checked={kind === 'game-link'} onChange={() => { setKind('game-link'); setError(''); }}/>Game link</label>
                <label className="check"><input type="radio" name="join-kind" checked={kind === 'address'} onChange={() => { setKind('address'); setError(''); }}/>Address</label>
            </div>
            {kind === 'game-link' ? <label className="field">Game link<input autoComplete="off" spellCheck={false} value={link} onChange={event => setLink(event.target.value)}/><span className="hint">Paste the game's own link. Up to 512 characters, with no control characters.</span></label> : <>
                <label className="field">Port<input inputMode="numeric" value={port} onChange={event => { setPort(event.target.value); setCandidates([]); }}/></label>
                <button type="button" className="small-btn" onClick={() => void fill()}>Find LAN addresses</button>
                <ul className="invite-candidates">{candidates.map(candidate => <li key={candidate.host}><button type="button" className="small-btn mono" onClick={() => setHost(candidate.host)}>{candidate.host}</button></li>)}</ul>
                <label className="field">IP address<input autoComplete="off" spellCheck={false} value={host} onChange={event => setHost(event.target.value)}/><span className="hint">Choose a LAN address above or enter an IPv4 or IPv6 address. No hostnames.</span></label>
            </>}
            <div className="actions"><button className="btn btn-play" type="submit">{busy ? 'Sending…' : 'Send join details'}</button><button type="button" className="btn" onClick={onClose}>Cancel</button></div>
            </fieldset>
        </form>{error && <p className="error-text" role="alert">{error}</p>}
    </Dialog>;
}

/** SD13 (2026-11-30): a join moves the game window; it never closes this PC's own lobby. */
export const portJoinTexts = {
    moves: 'Your BO2Rust game keeps running: its window moves into their lobby. Your own lobby stays open, and Back to my lobby on the BO2Rust page returns you to it.',
    opens: 'BO2Rust opens your game window first (about 1–2 minutes), then moves it into their lobby. You don\'t type an address or code.',
} as const;

/** Joining a friend's BO2Rust lobby: what happens before the window moves (P4.6, SD13). */
export function PortJoinDialog({ name, confirm, cancel, running = false }: { name: string; confirm: () => void; cancel: () => void; running?: boolean }) {
    return <Dialog title={`Join ${name}'s BO2Rust lobby?`} onClose={cancel}>
        <ul className="list">
            <li>nosblox checks your prepared folder and your BO2Rust version against your friend's.</li>
            <li>{running ? portJoinTexts.moves : portJoinTexts.opens}</li>
        </ul>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Join</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}

/**
 * How often the app checks the relays for new invites (the Invites panel while open, the rail
 * otherwise). LX5: at 90 s a fresh invite took up to 90 s to show on the one-PC run of 2026-11-29.
 */
export const INVITE_POLL_MS = 15_000;
/** Faster while an accepted invite waits for its join details (JF7: they took 90 s to show). */
export const DETAILS_POLL_MS = 5_000;
/** A live invite from the host whose BO2Rust lobby this PC's window is already in (inThisLobby). */
export const inLobbyText = "You're in this lobby";
/** SL2 rule 3: a live joined lobby the window is not in; Join takes it back there. */
export const joinedText = 'Joined';

export function Invites({ api, revision, open, notify }: { api: LauncherApi; revision: number; open: (id: string) => void; notify: Notify }) {
    const [lists, setLists] = useState<InviteLists>({ hosted: [], received: [] });
    const [identity, setIdentity] = useState<Identity | null>(null);
    const [snapshot, setSnapshot] = useState<SocialSnapshot | null>(null);
    const [titles, setTitles] = useState<Record<string, string>>({});
    const [loading, setLoading] = useState(true);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [checkedAt, setCheckedAt] = useState<number | null>(null);
    const [partial, setPartial] = useState(false);
    const [arrivalPreferences, setArrivalPreferences] = useState(readArrivalPreferences);
    const arrivalSettings = useRef(arrivalPreferences);
    const arrivalBaseline = useRef<ArrivalBaseline | null>(null);
    const [arrivals, setArrivals] = useState(0);
    const [arrivalStorageFailed, setArrivalStorageFailed] = useState(false);
    const changeArrival = (settings: ArrivalPreferences) => {
        if (settings.enabled !== arrivalSettings.current.enabled) arrivalBaseline.current = null;
        arrivalSettings.current = settings;
        setArrivalPreferences(settings); setArrivals(0);
        setArrivalStorageFailed(!saveArrivalPreferences(settings));
    };
    const [checks, setChecks] = useState<Record<string, string>>({});
    const [details, setDetails] = useState<HostedInvite | null>(null);
    /** The lobby invite whose join dialog is open, and whether BO2Rust was running here when it opened (SD13). */
    const [joining, setJoining] = useState<{ invite: ReceivedInvite; running: boolean } | null>(null);
    /** The last SIGNAL_CLOCK_BEHIND refusal; it offers the confirmed clock reset (S7.2b F3). */
    const [clockError, setClockError] = useState<string | null>(null);
    const [confirmReset, setConfirmReset] = useState(false);
    const [resetError, setResetError] = useState('');
    /** The friend's lobby this PC's BO2Rust window is in, when an invite needs to know (bug 1, 2026-11-30). */
    const [portSession, setPortSession] = useState<{ revision: number; session: PortSession } | null>(null);
    const session = useRef(0);
    const bookRevision = useRef(0);
    const snapshotReads = useRef({ issued: 0, applied: 0 });
    const working = useRef(false);
    /** `manual` is the Sync button or the clock reset. Polls and the sync on opening are background: their errors stay inline and never toast. */
    const syncRef = useRef<(manual?: boolean, diagOp?: string) => Promise<void>>(async () => {});
    const notifyRef = useRef(notify); notifyRef.current = notify;
    const [internetAvailable, setInternetAvailable] = useState<boolean | null>(null);
    const [confirmInternet, setConfirmInternet] = useState<{ id: string; role: 'host' | 'join' } | null>(null);
    const [secondGuest, setSecondGuest] = useState('');
    const [internetStatus, setInternetStatus] = useState<{ id: string; role: 'host' | 'join'; state: 'connecting' | 'started' | 'failed'; message: string } | null>(null);
    const internetPending = useRef(false);
    const clock = useMinuteClock();
    const hasInternetCandidate = identity?.kind === 'local' && (
        (api.hostPortInternet && lists.hosted.some(invite =>
            invite.packageId === PORT_ID && invite.state === 'accepted' && invite.expiresAt > clock))
        || (api.joinPortInternet && lists.received.some(invite =>
            invite.packageId === PORT_ID && invite.state.state === 'accepted' && receivedDeadline(invite) > clock))
    );
    useEffect(() => {
        let live = true;
        setInternetAvailable(null);
        if (hasInternetCandidate && api.internetHostAvailable) {
            void api.internetHostAvailable().then(available => { if (live) setInternetAvailable(available === true); },
                () => { if (live) setInternetAvailable(false); });
        }
        return () => { live = false; };
    }, [api, hasInternetCandidate, revision]);
    useEffect(() => {
        const request = ++session.current;
        let timer: ReturnType<typeof setInterval> | undefined;
        let localIdentity = false;
        const current = () => request === session.current;
        working.current = true; setLoading(true); setError(''); setLists({ hosted: [], received: [] });
        setIdentity(null); setSnapshot(null); setCheckedAt(null); setChecks({}); setPartial(false); setDetails(null);
        setClockError(null); setConfirmReset(false); setResetError('');
        arrivalBaseline.current = null; setArrivals(0);
        setConfirmInternet(null); setInternetStatus(null);
        // A background poll's error is shown inline only: it repeats every few seconds.
        const fail = (e: unknown, manual: boolean) => { if (current()) { arrivalBaseline.current = null; setArrivals(0); const message = inviteErrorMessage(e); setError(message); setClockError(old => clockBehind(e) ?? old); if (manual) notifyRef.current(message, 'error'); } };
        const sync = async (manual = false, diagOp?: string) => {
            if (!current() || working.current) return;
            // A poll keeps the shown error until it succeeds, so the alert does not flicker.
            working.current = true; setBusy(true); if (manual) setError('');
            const version = bookRevision.current;
            const read = ++snapshotReads.current.issued;
            try {
                const report = await (diagOp ? api.syncInvites(manual, diagOp) : api.syncInvites(manual));
                if (current()) {
                    // A dialog can send while a poll is in flight. Its newer state wins.
                    const bookCurrent = version === bookRevision.current && read > snapshotReads.current.applied;
                    if (bookCurrent) {
                        snapshotReads.current.applied = read;
                        setLists(report); setChecks({});
                        setDetails(old => old && report.hosted.some(invite => invite.inviteId === old.inviteId && invite.state === 'accepted') ? old : null);
                    }
                    const missing = syncIncomplete(report.summary);
                    if (missing || report.summary.truncated || !bookCurrent || !report.summary.answered.length) {
                        arrivalBaseline.current = null; setArrivals(0);
                    } else if (!mockMode && localIdentity && arrivalSettings.current.enabled && (report.summary.relays.length || !arrivalBaseline.current)) {
                        const now = new Date();
                        const observation = observeInviteArrivals(arrivalBaseline.current, report.received, Math.floor(now.getTime() / 1000), report.summary.relays.length ? report.summary.flowApplied : 0);
                        arrivalBaseline.current = observation.baseline;
                        if (!manual && observation.count && !inQuietHours(arrivalSettings.current, now)) {
                            setArrivals(count => Math.min(200, count + observation.count));
                        }
                    }
                    setClockError(null); setError('');
                    // Render new invites immediately; contact labels can arrive separately.
                    void api.getSocial().then(social => { if (current()) setSnapshot(social); }, () => undefined);
                    if (report.summary.answered.length) setCheckedAt(Math.floor(Date.now() / 1000));
                    setPartial(missing);
                }
            } catch (e) { fail(e, manual); }
            finally { if (current()) { working.current = false; setBusy(false); } }
        };
        syncRef.current = sync;
        void (async () => {
            try {
                const owner = await api.getIdentity();
                if (!current()) return;
                setIdentity(owner);
                if (!owner) return;
                localIdentity = owner.kind === 'local';
                if (localIdentity) timer = setInterval(() => void sync(), INVITE_POLL_MS);
                // Contact and game labels are optional; do not gate cached invites or first sync on them.
                void api.getSocial().then(social => { if (current()) setSnapshot(social); }, () => undefined);
                void api.listCatalog().then(catalog => {
                    if (current()) setTitles(Object.fromEntries(catalog.map(pkg => [pkg.id, pkg.title])));
                }, () => undefined);
                const read = ++snapshotReads.current.issued;
                const cached = await api.getInvites();
                if (current()) { snapshotReads.current.applied = read; setLists(cached); }
            } catch (e) { fail(e, true); } // Once per opening, about the saved invites on this PC.
            finally { if (current()) { setLoading(false); working.current = false; setBusy(false); } }
            if (current() && localIdentity) await sync();
        })();
        return () => { session.current++; clearInterval(timer); };
    }, [api, revision]);
    // LX5: join details the backend fetched by itself, or sent as host, show at once.
    useEffect(() => api.onInvitesChanged?.(() => {
        const request = session.current; const version = bookRevision.current;
        const read = ++snapshotReads.current.issued;
        void api.getInvites().then(next => {
            // A slow older read must not rewind join details after another event or a sync.
            if (request === session.current && version === bookRevision.current && read > snapshotReads.current.applied && !working.current) {
                snapshotReads.current.applied = read;
                setLists(next);
            }
        }, () => undefined);
    }), [api]);
    // SL4: match the current session view against the current invite book at render time.
    const lobbyCheck = mayBeInLobby(lists.received);
    const [sessionChanges, setSessionChanges] = useState(0);
    useEffect(() => api.onSessionChanged?.(() => setSessionChanges(n => n + 1)), [api]);
    useEffect(() => {
        if (!lobbyCheck) { setPortSession(null); return; }
        let live = true;
        void api.getPortStatus(PORT_ID).then(status => {
            if (live) setPortSession({ revision: sessionChanges, session: status.session });
        }, () => { if (live) setPortSession(null); });
        return () => { live = false; };
    }, [api, lists.received, lobbyCheck, sessionChanges]);
    // A session-change event invalidates the older location before its replacement arrives.
    const lobby = lobbyCheck && portSession?.revision === sessionChanges ? joinedLobby(lists.received, portSession.session) : null;
    // Every error this panel shows inline (background checks never toast) is a diagnostics record.
    useEffect(() => { inlineError('invites', error); }, [error]);
    const awaitingDetails = identity?.kind === 'local' && lists.received.some(invite => invite.state.state === 'accepted' && invite.expiresAt > Math.floor(Date.now() / 1000));
    useEffect(() => {
        if (!awaitingDetails) return;
        const timer = setInterval(() => void syncRef.current(), DETAILS_POLL_MS);
        return () => clearInterval(timer);
    }, [awaitingDetails]);
    const person = (pubkey: string, npub: string) => { const contact = snapshot?.contacts.find(contact => contact.pubkey === pubkey); return contact ? contactName(contact) : shortNpub(npub); };
    // Ids come from other people; never let one name an Object.prototype member.
    const title = (id: string) => Object.hasOwn(titles, id) ? titles[id]! : boundedText(id, MAX_PACKAGE_TEXT);
    const view = session.current;
    const hosted = (invite: HostedInvite) => { if (view === session.current) { bookRevision.current++; setLists(old => ({ ...old, hosted: old.hosted.map(entry => entry.inviteId === invite.inviteId ? invite : entry) })); } };
    const received = (invite: ReceivedInvite) => { if (view === session.current) { bookRevision.current++; setLists(old => ({ ...old, received: old.received.map(entry => entry.inviteId === invite.inviteId ? invite : entry) })); } };
    const act = async (operation: () => Promise<void>, message?: string) => {
        if (working.current || identity?.kind !== 'local') return;
        const request = session.current;
        working.current = true; setBusy(true); setError('');
        try { await operation(); if (message) notifyRef.current(message, 'success'); }
        catch (e) { if (request === session.current) { const text = inviteErrorMessage(e); setError(text); setClockError(old => clockBehind(e) ?? old); notifyRef.current(text, 'error'); } }
        finally { if (request === session.current) { working.current = false; setBusy(false); } }
    };
    /** S7.2b F3: the confirmed reset, under the same guard as every other signaling call, then a sync. */
    const resetClock = async () => {
        setConfirmReset(false);
        if (working.current) { setResetError(clockResetTexts.busy); return; }
        const request = session.current;
        working.current = true; setBusy(true); setResetError('');
        let reset = false;
        try { await api.resetSignalClockFloor(true); reset = true; }
        catch (e) { if (request === session.current) setResetError(socialErrorCode(e) === 'SIGNAL_FLOW' ? clockResetTexts.busy : inviteErrorMessage(e)); }
        finally { if (request === session.current) { working.current = false; setBusy(false); } }
        if (!reset || request !== session.current) return;
        setClockError(null); setError(''); notifyRef.current(clockResetTexts.done, 'success');
        await syncRef.current(true);
    };
    /** SD13: the join dialog says whether BO2Rust already runs here (its window then moves). */
    const askJoin = async (invite: ReceivedInvite) => {
        const request = session.current;
        const running = await portRunningHere(api);
        if (request === session.current) setJoining({ invite, running });
    };
    const clockTimes = clockError === null ? null : clockBehindTimes(clockError);
    const canAct = identity?.kind === 'local';
    const note = inviteIdentityNote(identity);
    // The minute tick re-renders relative times; the render itself reads the current time.
    const nowSec = Math.max(clock, Math.floor(Date.now() / 1000));
    const incoming = arrangeReceived(lists.received, nowSec); const outgoing = arrangeHosted(lists.hosted, nowSec);
    // A completed command does not make its invite current after it expires or is revoked.
    const visibleInternetStatus = internetStatus && (internetStatus.state === 'failed'
        || (internetStatus.role === 'join' ? incoming.current : outgoing.current)
            .some(invite => invite.inviteId === internetStatus.id)) ? internetStatus : null;
    const canHostInternet = (invite: HostedInvite) => canAct && internetAvailable && Boolean(api.hostPortInternet)
        && invite.packageId === PORT_ID && invite.state === 'accepted' && invite.expiresAt > nowSec;
    const canJoinInternet = (invite: ReceivedInvite) => canAct && internetAvailable && Boolean(api.joinPortInternet)
        && invite.packageId === PORT_ID && invite.state.state === 'accepted' && receivedDeadline(invite) > nowSec;
    const hostInvite = confirmInternet?.role === 'host' ? outgoing.current.find(invite => invite.inviteId === confirmInternet.id && canHostInternet(invite)) : undefined;
    const additionalGuests = hostInvite ? outgoing.current.filter(invite => invite.inviteeNpub !== hostInvite.inviteeNpub && canHostInternet(invite)) : [];
    const secondInvite = additionalGuests.find(invite => invite.inviteId === secondGuest);
    const joinInvite = confirmInternet?.role === 'join' ? incoming.current.find(invite => invite.inviteId === confirmInternet.id && canJoinInternet(invite)) : undefined;
    const internetActionDisabled = (id: string, role: 'host' | 'join') => busy || internetPending.current
        || (internetStatus?.id === id && internetStatus.role === role && internetStatus.state === 'started');
    const startInternet = async () => {
        setConfirmInternet(null);
        if (!confirmInternet || internetPending.current || working.current) return;
        const role = confirmInternet.role;
        const deadline = role === 'host' ? hostInvite?.expiresAt : joinInvite && receivedDeadline(joinInvite);
        const now = Math.floor(Date.now() / 1000);
        if (!deadline || deadline <= now || (role === 'host' && secondGuest && (!secondInvite || secondInvite.expiresAt <= now))) return;
        const id = confirmInternet.id;
        const request = session.current;
        internetPending.current = true;
        setInternetStatus({ id, role, state: 'connecting', message: role === 'host' ? (secondInvite ? 'Waiting for both friends to connect…' : 'Waiting for your friend to connect…') : 'Connecting to your friend’s Internet session…' });
        try {
            let message = 'Joined your friend’s Internet session.';
            if (role === 'host' && api.hostPortInternet) {
                if (secondInvite) {
                    const seats = await api.hostPortInternet(id, true, secondInvite.inviteId);
                    message = seats === 2 ? 'Internet host started. Waiting for both friends to join in-game.' : 'Internet host started, but only one friend received a connection response.';
                } else {
                    await api.hostPortInternet(id, true);
                    message = 'Internet host started. Waiting for your friend to join in-game.';
                }
            } else if (role === 'join' && api.joinPortInternet) await api.joinPortInternet(id, true);
            else throw new Error('INTERNET_PLATFORM:');
            if (request === session.current) setInternetStatus({ id, role, state: 'started', message });
        } catch (error) {
            if (request === session.current) setInternetStatus({ id, role, state: 'failed', message: internetError(error, role) });
        } finally {
            internetPending.current = false;
        }
    };
    const stamp = (sentAt: number) => <time className="invite-time" dateTime={isoTime(sentAt)} title={exactTime(sentAt)}>{relativeTime(sentAt, nowSec)}</time>;
    const meta = (sentAt: number, deadline: number, status?: 'Pending' | 'Accepted') => {
        const soon = expiresSoon(deadline, nowSec);
        return <p className="hint invite-meta">{status && `${status} · `}{stamp(sentAt)}{soon && ` · ${soon}`}</p>;
    };
    /** History stays closed by default, but its summary still shows whether anything expired. */
    const earlier = <T extends { inviteId: string },>(entries: EarlierInvite<T>[], who: (invite: T) => string, pkgOf: (invite: T) => string, deadlineOf: (invite: T) => number | undefined) => {
        if (!entries.length) return null;
        const expired = entries.filter(entry => entry.label === 'Expired').length;
        return <details className="invite-earlier"><summary>Earlier ({entries.length}){expired > 0 && ` · ${expired} expired`}</summary><ul className="invite-list">{entries.map(({ invite, label, sentAt }) => {
            const deadline = label === 'Expired' ? deadlineOf(invite) : undefined;
            const validDeadline = deadline !== undefined && Number.isSafeInteger(deadline) && deadline > 0 && deadline <= nowSec && isoTime(deadline) !== undefined;
            const time = label === 'Expired' ? validDeadline && <> {stamp(deadline)}</> : <> · {stamp(sentAt)}</>;
            return <li className={label === supersededText ? 'hint invite-ended invite-superseded' : 'hint invite-ended'} key={invite.inviteId}><bdi>{pkgOf(invite)}</bdi> · <bdi>{who(invite)}</bdi> · {label}{time}</li>;
        })}</ul></details>;
    };
    return <section className="panel invites-panel" aria-label="Invites">
        <div className="social-friends-head"><h2>Invites</h2>{canAct && <button className="small-btn" disabled={busy || loading || Boolean(details)} onClick={() => { const op = diagAction('invites-sync', { page: 'together' }); void syncRef.current(true, op); }}>{busy ? 'Checking…' : 'Sync'}</button>}</div>
        {!mockMode && canAct && !loading && <>
            <details className="disclosure"><summary>Arrival notices</summary>
                <p className="hint">Only while this Invites view is open on this device. Quiet hours mute notices, not your inbox.</p>
                <label className="check"><input type="checkbox" checked={arrivalPreferences.enabled} onChange={event => changeArrival({ ...arrivalPreferences, enabled: event.currentTarget.checked })}/>Show in-app notices for new invites</label>
                {arrivalPreferences.enabled && <>
                    <label className="field">Quiet hours start (local time)<input type="time" value={arrivalPreferences.start} onChange={event => changeArrival({ ...arrivalPreferences, start: event.currentTarget.value })}/></label>
                    <label className="field">Quiet hours end (local time)<input type="time" value={arrivalPreferences.end} onChange={event => changeArrival({ ...arrivalPreferences, end: event.currentTarget.value })}/></label>
                    <p className="hint">Set two different times to mute notices. Leave either blank for no quiet hours.</p>
                </>}
                {arrivalStorageFailed && <p className="hint">This device couldn’t save your changes. They apply until you leave this view.</p>}
            </details>
            <p role="status">{arrivals === 1 ? 'One new invite.' : arrivals > 1 ? `${arrivals} new invites.` : ''}</p>
            {arrivals > 0 && <button type="button" className="small-btn" onClick={() => setArrivals(0)}>Dismiss invite notice</button>}
        </>}
        {loading ? <p role="status">Loading invites…</p> : <>
            <p className="hint social-synced">{checkedAt === null ? 'Not checked yet' : lastSynced(checkedAt).replace('Last synced', 'Last checked')}</p>
            {note && <p className="hint">{note}</p>}{snapshot?.privateOnly && <p className="hint">{privateInviteNote}</p>}
            {partial && <p className="hint">Some relays could not be fully checked. Sync again.</p>}
            {!lists.received.length && !lists.hosted.length && <p className="hint">No invites yet.</p>}
            {lists.received.length > 0 && <><h3>Received</h3>{incoming.current.length > 0 && <ul className="invite-list">{incoming.current.map(invite => {
                const name = person(invite.host, invite.hostNpub); const pkg = title(invite.packageId);
                const state = invite.state; const ready = invite.compat?.status === 'ready';
                const status = state.state === 'pending' ? 'Pending' : state.state === 'accepted' ? 'Accepted' : undefined;
                const when = meta(receivedSentAt(invite), receivedDeadline(invite), status);
                if (inThisLobby(invite, lobby)) return <li className="invite-item" key={invite.inviteId}>
                    <p><strong><bdi>{name}</bdi></strong> invited you to <bdi>{pkg}</bdi></p>{when}<p className="invite-ready" role="status">{inLobbyText}</p>
                </li>;
                return <li className="invite-item" key={invite.inviteId}>
                    {state.state === 'pending' && <><p><strong><bdi>{name}</bdi></strong> invited you to <bdi>{pkg}</bdi></p>{when}{canAct && <div className="actions"><button className="small-btn" disabled={busy} aria-label={`Accept ${name}'s invite to ${pkg}`} onClick={() => { const op = diagAction('accept', { page: 'together', corr: invite.inviteId, package: invite.packageId }); void act(async () => { const result = await api.respondInvite(invite.inviteId, true, op); received(result.invite); if (view === session.current) open(result.invite.packageId); }, `Invite from ${name} accepted.`); }}>Accept</button><button className="small-btn" disabled={busy} aria-label={`Not now: ${name}'s invite to ${pkg}`} onClick={() => { const op = diagAction('not-now', { page: 'together', corr: invite.inviteId, package: invite.packageId }); void act(async () => received((await api.respondInvite(invite.inviteId, false, op)).invite), `Invite from ${name} declined.`); }}>Not now</button></div>}</>}
                    {state.state === 'accepted' && <><p>{canJoinInternet(invite) ? <>Accepted <bdi>{name}</bdi>’s invite</> : <>Waiting for <bdi>{name}</bdi> to send join details</>}</p>{when}
                        {canJoinInternet(invite) && <div className="actions"><button className="small-btn" disabled={internetActionDisabled(invite.inviteId, 'join')} onClick={() => setConfirmInternet({ id: invite.inviteId, role: 'join' })}>Join over the internet</button></div>}
                    </>}
                    {(state.state === 'joinable' || state.state === 'joined') && state.descriptor.join.kind === 'port-lobby' && <><p><bdi>{pkg}</bdi> · <bdi>{name}</bdi> is hosting a lobby</p>{when}{state.state === 'joined' && <p className="hint">{joinedText}</p>}<p className={ready ? 'invite-ready' : 'warn-text'}>{compatLabel(invite.compat)}</p>
                        <code className="invite-join" tabIndex={0} aria-label="Lobby address">{joinText(state.descriptor.join)}</code>
                        {canAct && <div className="actions">{ready ? <button className="small-btn" disabled={busy} aria-label={`Join ${name}'s lobby in ${pkg}`} onClick={() => { diagAction('join', { page: 'together', corr: invite.inviteId }); void askJoin(invite); }}>Join</button>
                            : <button className="small-btn" disabled={busy} onClick={() => open(invite.packageId)}>Set up {pkg}</button>}</div>}
                    </>}
                    {state.state === 'joinable' && state.descriptor.join.kind !== 'port-lobby' && <><p><bdi>{pkg}</bdi> · <bdi>{name}</bdi></p>{when}<p className={ready ? 'invite-ready' : 'warn-text'}>{compatLabel(invite.compat)}</p>
                        <code className="invite-join" tabIndex={0} aria-label="Join details">{joinText(state.descriptor.join)}</code>
                        {canAct && <div className="actions">{state.descriptor.join.kind === 'address' && <button className="small-btn" disabled={busy} onClick={() => void act(async () => {
                            const join = state.descriptor.join;
                            if (join.kind !== 'address') return;
                            const check = await api.checkJoinAddress(join.host, join.port); const text = connectionText(check);
                            if (view === session.current) { setChecks(old => ({ ...old, [invite.inviteId]: text })); notifyRef.current(text, check.status === 'reachable' ? 'success' : 'error'); }
                        })}>Check connection</button>}{ready && <><button className="small-btn" disabled={busy} onClick={() => open(invite.packageId)}>Open {pkg}</button><button className="small-btn" disabled={busy} onClick={() => void act(async () => received(await api.markJoined(invite.inviteId)), `Marked ${pkg} as joined.`)}>Mark as joined</button></>}</div>}
                        {Object.hasOwn(checks, invite.inviteId) && <p className="hint" role="status">{checks[invite.inviteId]}</p>}
                    </>}
                </li>;
            })}</ul>}{earlier(incoming.earlier, invite => person(invite.host, invite.hostNpub), invite => title(invite.packageId),
                // The terminal received record may have lost its earlier, shorter session deadline.
                invite => invite.state.state === 'expired' ? undefined : receivedDeadline(invite))}</>}
            {lists.hosted.length > 0 && <><h3>Sent</h3>{outgoing.current.length > 0 && <ul className="invite-list">{outgoing.current.map(invite => {
                const name = person(invite.invitee, invite.inviteeNpub); const pkg = title(invite.packageId);
                const automatic = invite.packageId === PORT_ID;
                return <li className="invite-item" key={invite.inviteId}><p><bdi>{pkg}</bdi> · <bdi>{name}</bdi></p>{meta(invite.createdAt, invite.expiresAt)}<p className="hint">{invite.state === 'invited' ? `Waiting for ${name}` : invite.state === 'accepted' ? (automatic ? `${name} accepted. Join details are sent automatically while you host.` : `${name} accepted`) : 'Join details sent'}</p>
                    {canAct && <div className="actions">{canHostInternet(invite) && <button className="small-btn" disabled={internetActionDisabled(invite.inviteId, 'host')} onClick={() => { setSecondGuest(''); setConfirmInternet({ id: invite.inviteId, role: 'host' }); }}>Host over the internet</button>}{invite.state === 'accepted' && !automatic && <button className="small-btn" disabled={busy} aria-label={`Send join details to ${name} for ${pkg}`} onClick={() => { diagAction('send-join-details', { page: 'together', corr: invite.inviteId }); setDetails(invite); }}>Send join details</button>}<button className="small-btn" disabled={busy} aria-label={`Revoke your invite to ${name} for ${pkg}`} onClick={() => { const op = diagAction('revoke', { page: 'together', corr: invite.inviteId }); void act(async () => hosted((await api.revokeInvite(invite.inviteId, op)).invite), `Invite to ${name} revoked.`); }}>Revoke</button></div>}
                </li>;
            })}</ul>}{earlier(outgoing.earlier, invite => person(invite.invitee, invite.inviteeNpub), invite => title(invite.packageId), invite => invite.expiresAt)}</>}
        </>}
        {hasInternetCandidate && internetAvailable === false && <p className="hint" role="status">Internet play isn’t available on this device.</p>}
        {visibleInternetStatus && <p className={visibleInternetStatus.state === 'failed' ? 'error-text' : 'hint'} role={visibleInternetStatus.state === 'failed' ? 'alert' : 'status'}>{visibleInternetStatus.message}</p>}
        {hostInvite && <Dialog title="Host over the internet?" onClose={() => setConfirmInternet(null)}>
            <p>Start a private BO2Rust session for <bdi>{person(hostInvite.invitee, hostInvite.inviteeNpub)}</bdi>. They’ll need to join from their own device.</p>
            {additionalGuests.length > 0 && <label>Second guest (optional)
                <select value={secondGuest} onChange={event => setSecondGuest(event.currentTarget.value)}>
                    <option value="">No second guest</option>
                    {additionalGuests.map(invite => <option key={invite.inviteId} value={invite.inviteId}>{person(invite.invitee, invite.inviteeNpub)}</option>)}
                </select>
            </label>}
            <div className="actions"><button className="btn btn-play" disabled={busy || Boolean(secondGuest && !secondInvite)} onClick={() => void startInternet()}>Host over the internet</button><button className="btn" onClick={() => setConfirmInternet(null)}>Cancel</button></div>
        </Dialog>}
        {joinInvite && <Dialog title="Join over the internet?" onClose={() => setConfirmInternet(null)}>
            <p>Connect to <bdi>{person(joinInvite.host, joinInvite.hostNpub)}</bdi>’s private BO2Rust session. They need to choose “Host over the internet” on their device.</p>
            <div className="actions"><button className="btn btn-play" disabled={busy} onClick={() => void startInternet()}>Join over the internet</button><button className="btn" onClick={() => setConfirmInternet(null)}>Cancel</button></div>
        </Dialog>}
        {error && <><p className="error-text" role="alert">{error}</p><CopyMyKey message={error} npub={identity?.npub}/></>}
        {clockError !== null && canAct && <div className="clock-reset">
            {clockTimes && <p className="hint">{clockResetTexts.times(localTime(clockTimes.wall), localTime(clockTimes.floor))}</p>}
            <button className="small-btn" disabled={busy} onClick={() => { setResetError(''); setConfirmReset(true); }}>{clockResetTexts.action}</button>
            {resetError && <p className="error-text" role="alert">{resetError}</p>}
        </div>}
        {confirmReset && canAct && <Dialog title={clockResetTexts.title} onClose={() => setConfirmReset(false)}>
            <p>{clockResetTexts.body}</p>
            <p className="hint">{clockResetTexts.kept}</p>
            <div className="actions"><button className="btn btn-play" onClick={() => void resetClock()}>{clockResetTexts.confirm}</button><button className="btn" onClick={() => setConfirmReset(false)}>{clockResetTexts.cancel}</button></div>
        </Dialog>}
        {joining && canAct && <PortJoinDialog name={person(joining.invite.host, joining.invite.hostNpub)} running={joining.running} cancel={() => { diagAction('join-cancel', { page: 'together', corr: joining.invite.inviteId }); setJoining(null); }} confirm={() => {
            const { invite } = joining; setJoining(null);
            const op = diagAction('join-confirm', { page: 'together', corr: invite.inviteId, running: joining.running });
            // The join runs on; the BO2Rust page shows its progress and outcome (Emma, 2026-11-29).
            startLobbyJoin(api, invite, notifyRef.current, op);
            open(invite.packageId);
        }}/>}
        {details && canAct && <JoinDetailsDialog api={api} inviteId={details.inviteId} name={person(details.invitee, details.inviteeNpub)} onClose={() => setDetails(null)} sent={hosted} notify={notify}/>}
    </section>;
}
