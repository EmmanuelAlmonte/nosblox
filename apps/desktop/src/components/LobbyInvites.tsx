import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, PortSession, ReceivedInvite, SocialSnapshot } from '../api/types';
import { contactName, shortNpub } from '../api/socialMapping';
import { inviteErrorMessage } from '../api/socialErrors';
import { PORT_ID } from '../api/ports';
import { PortJoinDialog, compatLabel } from './Invites';
import type { Notify } from './shared';
import { exactTime, inThisLobby, isoTime, joinedLobby, lobbyJoinableNow, receivedSentAt, relativeTime, supersededLobbies, useMinuteClock } from './inviteTimes';
import { action as diagAction } from '../diag';

/**
 * A friend's BO2Rust lobby on the BO2Rust page (LX5). Accept opens this page, so the player
 * waits here: the join details arrive by themselves (the backend looks every 5 s) and Join
 * appears here, not only in Play together. The Invites list and this panel share the join.
 */

export const lobbyTexts = {
    title: "Friends' lobbies",
    waiting: (name: string) => `Waiting for ${name}'s lobby details…`,
    waitingHint: (name: string) => `They arrive here by themselves while ${name} hosts. If ${name} has not pressed Play yet, they arrive once ${name} does.`,
    hosting: (name: string) => `${name} is hosting a lobby`,
    /** Bug 1 (2026-11-30): this PC's window is already in that lobby; no Join. */
    inLobby: (name: string) => `You're in ${name}'s lobby`,
    join: 'Join',
    setUp: 'Finish the steps on this page to join.',
};

/** True when BO2Rust runs on this PC, or an action is starting it: a join then moves its window (SD13). */
export async function portRunningHere(api: LauncherApi): Promise<boolean> {
    const task = api.portTask(PORT_ID);
    if (task?.running && ['hosting', 'starting', 'joining', 'switching'].includes(task.kind)) return true;
    return api.getPortStatus(PORT_ID).then(status => status.session.running, () => false);
}

/**
 * Starts the confirmed join. It runs on; the BO2Rust page shows its progress and outcome. A
 * refusal that never became the page's task (PORT_BUSY) is said here, not dropped.
 */
export function startLobbyJoin(api: LauncherApi, invite: ReceivedInvite, notify: Notify, diagOp?: string): void {
    void api.joinPort(invite.inviteId, diagOp ? { confirmed: true, diagOp } : { confirmed: true }).catch((e: unknown) => {
        const message = e instanceof Error ? e.message : String(e);
        if (api.portTask(PORT_ID)?.error !== message) notify(inviteErrorMessage(e), 'error');
    });
}

/** A received BO2Rust invite that waits for details or can be joined now: joinable or live joined (SL2 rule 3). */
export function lobbyInvite(invite: ReceivedInvite, now = Date.now()): boolean {
    if (invite.packageId !== PORT_ID) return false;
    const seconds = now / 1000;
    if (invite.state.state === 'accepted') return seconds < invite.expiresAt;
    return lobbyJoinableNow(invite, seconds);
}

/**
 * The friends' lobbies that can still be live (Lobbies, 2026-11-30; SL2 rule 3): waiting, joinable or
 * live joined, not expired, and not replaced by a newer invite from the same host (supersededLobbies).
 * A replaced lobby is gone, so the panel never asks the player to update for it. Whether the window is
 * in one of them comes from port-status only (`session`, SL4).
 */
export function currentLobbies(received: readonly ReceivedInvite[], now = Date.now()): ReceivedInvite[] {
    const replaced = supersededLobbies(received);
    return received.filter(invite => lobbyInvite(invite, now) && !replaced.has(invite.inviteId));
}

/** How often the panel re-reads the local invite book while one waits (no relay call; the backend fetches). */
export const LOBBY_READ_MS = 5_000;
/** Otherwise it re-reads slowly, so an expired lobby leaves the list; new invites and details arrive by event. */
export const LOBBY_IDLE_READ_MS = 30_000;

/** `session`: the BO2Rust page's port-status session, so a lobby this PC's window is already in shows no Join. */
export function LobbyInvites({ api, notify, session = null }: { api: LauncherApi; notify: Notify; session?: PortSession | null }) {
    const [invites, setInvites] = useState<ReceivedInvite[]>([]);
    /** Every received invite: the one this PC joined is no longer a current lobby but names the lobby it is in. */
    const [received, setReceived] = useState<ReceivedInvite[]>([]);
    const [snapshot, setSnapshot] = useState<SocialSnapshot | null>(null);
    const [local, setLocal] = useState(false);
    const [joining, setJoining] = useState<{ invite: ReceivedInvite; running: boolean } | null>(null);
    const [announcement, setAnnouncement] = useState({ sequence: 0, text: '' });
    const sessionRef = useRef(session); sessionRef.current = session;
    const notifyRef = useRef(notify); notifyRef.current = notify;
    const clock = useMinuteClock();
    const live = useRef(true);
    const read = useRef<() => Promise<void>>(async () => undefined);
    useEffect(() => {
        live.current = true;
        let active = true;
        let request = 0;
        let profile: string | undefined;
        let waitingIds = new Set<string>();
        const announced = new Set<string>();
        read.current = async () => {
            const readId = ++request;
            try {
                const [identity, lists] = await Promise.all([api.getIdentity(), api.getInvites()]);
                if (!active || readId !== request) return;
                const owner = identity?.kind === 'local' ? identity.pubkey : undefined;
                const current = currentLobbies(lists.received);
                if (owner !== profile) {
                    profile = owner;
                    waitingIds.clear();
                    announced.clear();
                    setAnnouncement(old => ({ sequence: old.sequence, text: '' }));
                }
                if (owner) {
                    const here = joinedLobby(lists.received, sessionRef.current);
                    const ready = current.filter(invite => waitingIds.has(invite.inviteId)
                        && !announced.has(invite.inviteId) && !inThisLobby(invite, here)
                        && invite.state.state === 'joinable' && invite.compat?.status === 'ready');
                    if (ready.length) {
                        ready.forEach(invite => announced.add(invite.inviteId));
                        setAnnouncement(old => ({ sequence: old.sequence + 1, text: ready.length === 1
                            ? "A friend's lobby is ready to join."
                            : `${ready.length} friends' lobbies are ready to join.` }));
                    }
                }
                waitingIds = new Set(owner ? current.filter(invite => invite.state.state === 'accepted'
                    || (invite.state.state === 'joinable' && invite.compat?.status !== 'ready')).map(invite => invite.inviteId) : []);
                setLocal(Boolean(owner));
                setInvites(current); setReceived(lists.received);
            }
            catch { /* The Invites list reports errors; this panel shows what it last read. */ }
        };
        void read.current();
        void api.getSocial().then(social => { if (live.current) setSnapshot(social); }, () => undefined);
        const stop = api.onInvitesChanged?.(() => void read.current());
        return () => { active = false; live.current = false; stop?.(); };
    }, [api]);
    // Every 5 s while an accepted invite waits for its details, else every 30 s.
    const waiting = invites.some(invite => invite.state.state === 'accepted');
    useEffect(() => {
        const timer = setInterval(() => void read.current(), waiting ? LOBBY_READ_MS : LOBBY_IDLE_READ_MS);
        return () => clearInterval(timer);
    }, [api, waiting]);
    const nowSec = Math.max(clock, Math.floor(Date.now() / 1000));
    // Newest first, as in Play together; each row says when it was sent (exact time on hover).
    const shown = currentLobbies(invites, Date.now()).sort((a, b) => receivedSentAt(b) - receivedSentAt(a));
    const here = joinedLobby(received, session);
    const sent = (invite: ReceivedInvite) => { const at = receivedSentAt(invite); return <p className="hint invite-meta">Invited <time className="invite-time" dateTime={isoTime(at)} title={exactTime(at)}>{relativeTime(at, nowSec)}</time></p>; };
    const person = (invite: ReceivedInvite) => {
        const contact = snapshot?.contacts.find(entry => entry.pubkey === invite.host);
        return contact ? contactName(contact) : shortNpub(invite.hostNpub);
    };
    const askJoin = async (invite: ReceivedInvite) => {
        const running = await portRunningHere(api);
        if (live.current) setJoining({ invite, running });
    };
    return <><p className="visually-hidden" role="status" aria-label="Lobby readiness" aria-atomic="true">
        <span key={announcement.sequence}>{announcement.text}</span>
    </p>{local && shown.length > 0 && <section className="panel lobby-invites" aria-label={lobbyTexts.title}>
        <h2>{lobbyTexts.title}</h2>
        <ul className="invite-list">{shown.map(invite => {
            const name = person(invite);
            if (inThisLobby(invite, here)) return <li className="invite-item" key={invite.inviteId}>
                <p role="status"><strong><bdi>{lobbyTexts.inLobby(name)}</bdi></strong></p>
                {sent(invite)}
            </li>;
            if (invite.state.state === 'accepted') return <li className="invite-item" key={invite.inviteId}>
                <p role="status"><span className="loading-dot"/><bdi>{lobbyTexts.waiting(name)}</bdi></p>
                {sent(invite)}
                <p className="hint">{lobbyTexts.waitingHint(name)}</p>
            </li>;
            const ready = invite.compat?.status === 'ready';
            return <li className="invite-item" key={invite.inviteId}>
                <p><strong><bdi>{lobbyTexts.hosting(name)}</bdi></strong></p>
                {sent(invite)}
                <p className={ready ? 'invite-ready' : 'warn-text'}>{compatLabel(invite.compat)}</p>
                {ready ? <div className="actions"><button className="btn btn-play" aria-label={`Join ${name}'s lobby`} onClick={() => { diagAction('join', { page: 'bo2rust', corr: invite.inviteId }); void askJoin(invite); }}>{lobbyTexts.join}</button></div>
                    : <p className="hint">{lobbyTexts.setUp}</p>}
            </li>;
        })}</ul>
        {joining && <PortJoinDialog name={person(joining.invite)} running={joining.running} cancel={() => { diagAction('join-cancel', { page: 'bo2rust', corr: joining.invite.inviteId }); setJoining(null); }} confirm={() => {
            const { invite } = joining; setJoining(null);
            const op = diagAction('join-confirm', { page: 'bo2rust', corr: invite.inviteId, running: joining.running });
            startLobbyJoin(api, invite, notifyRef.current, op);
        }}/>}
    </section>}</>;
}
