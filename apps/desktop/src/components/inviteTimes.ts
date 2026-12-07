import { useEffect, useState } from 'react';
import type { HostedInvite, PortSession, ReceivedInvite } from '../api/types';
import { PORT_ID } from '../api/ports';

/**
 * nosblox sends every invite with the crate's MAX_INVITE_TTL_SECS (24 h, signal.rs `invite`), and a
 * received invite carries only its expiry. Its sent time is that expiry minus 24 h: exact for invites
 * from nosblox, and never later than the real send time (receivers refuse a longer TTL).
 */
export const INVITE_TTL_SECS = 86_400;
/** A live invite shows when it expires once less than this is left. */
export const EXPIRES_SOON_SECS = 3_600;

export const receivedSentAt = (invite: ReceivedInvite): number => Math.max(0, invite.expiresAt - INVITE_TTL_SECS);

const clock = (date: Date) => date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
const dayStart = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

/** "just now", "4 min ago", "today 14:02", "yesterday 21:14", "Mon 09:30" or "28 Nov 21:14". Times are Unix seconds. */
export function relativeTime(seconds: number, now: number): string {
    const age = now - seconds;
    if (age < 60) return 'just now'; // A sender's clock may run ahead: never "in 2 min".
    if (age < 3_600) return `${Math.floor(age / 60)} min ago`;
    const date = new Date(seconds * 1000);
    const days = Math.round((dayStart(new Date(now * 1000)) - dayStart(date)) / 86_400_000);
    if (days <= 0) return `today ${clock(date)}`;
    if (days === 1) return `yesterday ${clock(date)}`;
    if (days < 7) return `${date.toLocaleDateString([], { weekday: 'short' })} ${clock(date)}`;
    return `${date.toLocaleDateString([], { day: 'numeric', month: 'short' })} ${clock(date)}`;
}
/** The exact local date and time, for the tooltip. */
export const exactTime = (seconds: number): string => new Date(seconds * 1000).toLocaleString();
/** "expires in 3 min" when less than an hour is left, else ''. */
export function expiresSoon(expiresAt: number, now: number): string {
    const left = expiresAt - now;
    if (left <= 0 || left >= EXPIRES_SOON_SECS) return '';
    return left < 60 ? 'expires in less than a minute' : `expires in ${Math.ceil(left / 60)} min`;
}

/** Newest first; equal times keep a fixed order by invite ID. */
const newestFirst = <T extends { inviteId: string }>(entries: T[], sentAt: (entry: T) => number): T[] =>
    [...entries].sort((a, b) => sentAt(b) - sentAt(a) || (a.inviteId < b.inviteId ? 1 : a.inviteId > b.inviteId ? -1 : 0));

const capitalized = (state: string) => state[0]!.toUpperCase() + state.slice(1);
export const supersededText = 'Replaced by a newer invite';
/** When a received invite stops being usable: its session's end once joinable or joined, else the invite's. */
export const receivedDeadline = (invite: ReceivedInvite): number =>
    invite.state.state === 'joinable' ? invite.state.sessionExpiresAt
        : invite.state.state === 'joined' ? Math.min(invite.state.sessionExpiresAt, invite.expiresAt) : invite.expiresAt;
/**
 * SL2 rule 1: a joined invite is live while its session's end lies ahead (and the invite has not
 * expired); after that it is history. One stored before SL2 has an end of 0, so it reads as ended.
 * History, not location: where the game window is comes from port-status only (SL4).
 */
export const joinedLive = (invite: ReceivedInvite, now: number): boolean =>
    invite.state.state === 'joined' && now < invite.state.sessionExpiresAt && now < invite.expiresAt;
/**
 * SL2 rule 2, as the backend's `port_join_target` before its build check: a BO2Rust lobby whose
 * join details can be used now, joinable or live joined, not expired. The replaced rule is
 * separate (supersededLobbies); `canJoinLobby` applies both. Times are Unix seconds.
 */
export function lobbyJoinableNow(invite: ReceivedInvite, now: number): boolean {
    if (invite.packageId !== PORT_ID) return false;
    const state = invite.state;
    if (state.state === 'joinable') return state.descriptor.join.kind === 'port-lobby' && now < state.sessionExpiresAt;
    return state.state === 'joined' && state.descriptor.join.kind === 'port-lobby' && joinedLive(invite, now);
}
/** SL4 rule 4: Join allowed for this received invite now (shared table: tests/replaced-invites.cases.mjs). */
export function canJoinLobby(received: readonly ReceivedInvite[], inviteId: string, now: number): boolean {
    const matches = received.filter(invite => invite.inviteId === inviteId);
    return matches.length === 1 && lobbyJoinableNow(matches[0]!, now) && !supersededLobbies(received).has(inviteId);
}
export interface EarlierInvite<T> { invite: T; label: string; sentAt: number; }

/**
 * Lobbies (2026-11-30): a host runs one BO2Rust lobby at a time, so a received BO2Rust invite is
 * replaced once the same host sent a newer BO2Rust invite, in any state: that host restarted or
 * invited again, and the older lobby is gone. Newer is a later expiry (every invite has the same
 * 24 h lifetime); equal expiries replace nothing. The backend applies the same rule
 * (`superseded_port_invites`, signal.rs): no port check and no Join for a replaced lobby, joinable
 * or live joined (SL2 rule 2). Both sides pass one table (tests/replaced-invites.cases.mjs, SL4 rule 4).
 */
export function supersededLobbies(received: readonly ReceivedInvite[]): Set<string> {
    const replaced = new Set<string>();
    for (const invite of received) {
        if (invite.packageId !== PORT_ID) continue;
        if (received.some(other => other.packageId === PORT_ID && other.host === invite.host && other.expiresAt > invite.expiresAt)) replaced.add(invite.inviteId);
    }
    return replaced;
}
/** `host:port` of a BO2Rust lobby invite's join details, as port-status names a window's server; else null. */
export function lobbyAddress(invite: ReceivedInvite): string | null {
    const state = invite.state;
    if (state.state !== 'joinable' && state.state !== 'joined') return null;
    const join = state.descriptor.join;
    return join.kind === 'port-lobby' ? `${join.host}:${join.port}` : null;
}
/** The friend whose BO2Rust lobby this PC's game window is in, and that lobby's address. */
export interface JoinedLobby { invite: ReceivedInvite; server: string; }
/**
 * The received invite whose lobby the running window is in (SD13): a lobby host's window connected
 * `remote`, at the invite's join address. Every received invite counts, replaced ones too: on
 * 2026-11-30 the 8 GB Mac invited again while its lobby ran, so the older invite, replaced by
 * supersededLobbies, still named the lobby the 24 GB Mac had joined. A joined invite wins over a
 * joinable one at the same address. Null when the window is home, on the menu, or none matches.
 */
export function joinedLobby(received: readonly ReceivedInvite[], session: PortSession | null | undefined): JoinedLobby | null {
    const connection = session?.connection;
    if (!session?.running || session.kind !== 'host' || connection?.state !== 'remote' || !connection.server) return null;
    const server = connection.server;
    const matches = received.filter(invite => invite.packageId === PORT_ID && lobbyAddress(invite) === server);
    const invite = matches.find(entry => entry.state.state === 'joined') ?? matches[0];
    return invite ? { invite, server } : null;
}
/**
 * True for a live BO2Rust invite from the host whose lobby this PC is already in (bug 1, 2026-11-30):
 * a pending or accepted one (that host invited again), or join details for that same lobby, joinable
 * or joined. It shows "You're in this lobby" with no Accept or Join. Join details for another lobby of
 * that host are not. `lobby` comes from port-status (joinedLobby), never from an invite's state (SL4).
 */
export function inThisLobby(invite: ReceivedInvite, lobby: JoinedLobby | null): boolean {
    if (!lobby || invite.packageId !== PORT_ID || invite.host !== lobby.invite.host) return false;
    const state = invite.state.state;
    return state === 'pending' || state === 'accepted' || ((state === 'joinable' || state === 'joined') && lobbyAddress(invite) === lobby.server);
}
/**
 * Whether the Invites panel needs port-status to know where the window is: any BO2Rust invite that
 * holds join details (SL2 rule 3: a joinable or live joined lobby shows Join only while the window is
 * elsewhere, and "You're in this lobby" when port-status says it is there), or bug 1's case, a live
 * invite from a host that sent this PC join details in another invite.
 */
export function mayBeInLobby(received: readonly ReceivedInvite[], now = Math.floor(Date.now() / 1000)): boolean {
    return received.some(invite => invite.packageId === PORT_ID && lobbyAddress(invite) !== null
        && (invite.state.state === 'joinable' || joinedLive(invite, now)));
}
export interface ArrangedInvites<T> { current: T[]; earlier: EarlierInvite<T>[]; }

/**
 * Received invites, newest first. Live ones stay current, except that an older pending invite from
 * the same sender for the same game moves to Earlier as replaced: only the newest can be accepted.
 * Accepted, joinable and live joined invites stay, except a BO2Rust lobby its host replaced
 * (supersededLobbies). Ended and expired ones move to Earlier; an ended joined one (and any joined
 * invite that is not a BO2Rust lobby) reads "Joined".
 */
export function arrangeReceived(received: ReceivedInvite[], now: number): ArrangedInvites<ReceivedInvite> {
    const result: ArrangedInvites<ReceivedInvite> = { current: [], earlier: [] };
    const newer = new Set<string>();
    const replaced = supersededLobbies(received);
    for (const invite of newestFirst(received, receivedSentAt)) {
        const sentAt = receivedSentAt(invite);
        const state = invite.state.state;
        if (['declined', 'revoked', 'expired'].includes(state) || (state === 'joined' && !lobbyJoinableNow(invite, now))) { result.earlier.push({ invite, label: capitalized(state), sentAt }); continue; }
        if (now >= receivedDeadline(invite)) { result.earlier.push({ invite, label: 'Expired', sentAt }); continue; }
        const key = `${invite.host}\n${invite.packageId}`;
        if ((state === 'pending' && newer.has(key)) || replaced.has(invite.inviteId)) result.earlier.push({ invite, label: supersededText, sentAt });
        else result.current.push(invite);
        newer.add(key);
    }
    return result;
}
/**
 * Sent invites, newest first. Ended and expired ones move to Earlier. An older invite to the same
 * friend for the same game that is still unanswered moves to Earlier as replaced, like on the
 * friend's side (only the newest can be accepted there). Answered ones always stay current.
 */
export function arrangeHosted(hosted: HostedInvite[], now: number): ArrangedInvites<HostedInvite> {
    const result: ArrangedInvites<HostedInvite> = { current: [], earlier: [] };
    const newer = new Set<string>();
    for (const invite of newestFirst(hosted, entry => entry.createdAt)) {
        const sentAt = invite.createdAt;
        if (['declined', 'revoked', 'expired'].includes(invite.state)) { result.earlier.push({ invite, label: capitalized(invite.state), sentAt }); continue; }
        if (now >= invite.expiresAt) { result.earlier.push({ invite, label: 'Expired', sentAt }); continue; }
        const key = `${invite.invitee}\n${invite.packageId}`;
        if (invite.state === 'invited' && newer.has(key)) result.earlier.push({ invite, label: supersededText, sentAt });
        else result.current.push(invite);
        newer.add(key);
    }
    return result;
}
/** Unix seconds now, renewed every minute while mounted, so relative times and "expires in" stay current. */
export function useMinuteClock(): number {
    const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
    useEffect(() => {
        const timer = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 60_000);
        return () => clearInterval(timer);
    }, []);
    return now;
}
/** The `dateTime` attribute, or undefined for a time no Date can hold. */
export function isoTime(seconds: number): string | undefined {
    const date = new Date(seconds * 1000);
    return Number.isNaN(date.getTime()) ? undefined : date.toISOString();
}
