import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import type { Friend, Joinability, LauncherApi, Settings } from '../api/types';
import { Dialog, Status, useLoad, type Notify } from './shared';
import { mockMode } from '../features';
import { contactFriend, mutualFriends, shortNpub } from '../api/socialMapping';
import { action as diagAction } from '../diag';
import { inviteErrorMessage } from '../api/socialErrors';
import { avatarTint, sortContacts } from './SocialFriends';
import { inviteIdentityNote, privateInviteNote } from './Invites';
import './friends.css';

function FriendTooltip({ label, text, children, info = false }: {
    label: string; text: string; children: ReactNode; info?: boolean;
}) {
    const id = useId();
    const [hovered, setHovered] = useState(false);
    const [focused, setFocused] = useState(false);
    const [dismissed, setDismissed] = useState(false);
    const visible = (hovered || focused) && !dismissed;
    const anchor = useRef<HTMLSpanElement>(null);
    useEffect(() => {
        if (!visible)
            return;
        const dismiss = (event: KeyboardEvent) => {
            if (event.key !== 'Escape')
                return;
            event.preventDefault();
            event.stopPropagation();
            anchor.current?.querySelector<HTMLElement>('.friend-info,.friend-visibility')?.focus();
            setDismissed(true);
        };
        document.addEventListener('keydown', dismiss, true);
        return () => document.removeEventListener('keydown', dismiss, true);
    }, [visible]);
    const events = {
        onFocus: () => { setFocused(true); setDismissed(false); },
        onBlur: () => setFocused(false),
    };
    return <span ref={anchor} className="friend-tooltip-anchor" onMouseEnter={() => { setHovered(true); setDismissed(false); }} onMouseLeave={() => setHovered(false)}>
        {info ? <button type="button" className="friend-info" aria-label={label} aria-describedby={id} {...events}>{children}</button>
            : <span className="friend-visibility" tabIndex={0} aria-label={label} aria-describedby={id} {...events}>{children}</span>}
        <span id={id} role="tooltip" className="friend-tooltip" hidden={!visible}>{text}</span>
    </span>;
}

export function FriendsHeading({ visibility }: { visibility?: Settings['friendsVisibility'] }) {
    const published = visibility === 'published';
    return <h2><span className="friends-heading">Friends <FriendTooltip info label="About game networking" text="Game traffic uses the game’s own networking.">i</FriendTooltip></span>
        {visibility && <FriendTooltip label={published ? 'Published friends list' : 'Private friends list'} text={published ? 'Published: your friends list is public on Nostr.' : 'Private: only you see your friends list.'}>
            <svg className="friend-visibility-icon" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.7">
                {published ? <><circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/></> : <><rect x="5" y="10" width="14" height="11" rx="2"/><path d="M8 10V7a4 4 0 0 1 8 0v3M12 14v3"/></>}
            </svg>
        </FriendTooltip>}
    </h2>;
}

export function FriendAvatar({ friend }: { friend: Friend }) {
    return <span className={`friend-avatar${friend.presence === 'unknown' ? '' : ` presence-${friend.presence}`}`} aria-hidden="true"><span>{friend.name.slice(0, 1).toUpperCase()}</span></span>;
}

function JoinabilityLabel({ value }: { value: Joinability }) {
    return <span className="friend-joinability"><span aria-hidden="true">{value.canJoin ? '✓' : '!'}</span> {value.label}</span>;
}

export function FriendsContent({ friends, open, tip }: {
    friends: Friend[]; open: (id: string) => void;
    /** Opens the tip dialog for one friend. */
    tip?: (friend: Friend) => void;
}) {
    return <>{friends.map(friend => <div className="friend friend-row" key={friend.id}><FriendAvatar friend={friend}/><div className="who"><div className="name">{friend.name}</div>{friend.presence !== 'unknown' && <div className="what">{friend.activity} · {friend.presence}</div>}</div>{tip && <button className="small-btn" aria-label={`Tip ${friend.name}`} onClick={() => tip(friend)}>Tip</button>}{friend.packageId && <>
            <button className="small-btn" aria-label={`${friend.joinability?.canJoin ? 'Join' : 'View'} ${friend.name}’s package: ${friend.joinability?.label ?? 'Availability unknown'}`} onClick={() => open(friend.packageId!)}>{friend.joinability?.canJoin ? 'Join' : 'View'}</button>
            <div className="friend-join-support"><JoinabilityLabel value={friend.joinability ?? { canJoin: false, label: 'Availability unknown' }}/></div>
        </>}</div>)}
    </>;
}

export function InviteFriendRow({ friend, checked, busy, select }: {
    friend: Friend; checked: boolean; busy: boolean; select: (checked: boolean) => void;
}) {
    return <label className="friend check friend-invite-row"><input type="checkbox" checked={checked} disabled={busy} onChange={e => select(e.target.checked)}/>{mockMode ? <FriendAvatar friend={friend}/> : <span className={`social-avatar tint-${avatarTint(friend.id)}`} aria-hidden="true">{friend.name === shortNpub(friend.npub) ? '?' : (Array.from(friend.name)[0] ?? '?').toUpperCase()}</span>}<span>{friend.name}<span className="friend-invite-presence">{friend.presence !== 'unknown' && `${friend.presence} · `}{friend.npub.slice(0, 12)}…</span></span></label>;
}

export function Friends({ api, revision, open, tip }: {
    api: LauncherApi;
    revision: number;
    open: (id: string) => void;
    tip?: (friend: Friend) => void;
}) {
    const [load, retry] = useLoad(async () => ({ friends: await api.listFriends(), settings: await api.getSettings() }), revision);
    return <section aria-label="Friends"><div className="panel"><FriendsHeading visibility={load.status === 'ready' ? load.data.settings.friendsVisibility : undefined}/><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.friends.length === 0}/>{load.status === 'ready' && <FriendsContent friends={load.data.friends} open={open} tip={tip}/>}</div></section>;
}
export function InviteDialog({ api, id, revision, onClose, notify, changed = () => {} }: {
    api: LauncherApi;
    id: string;
    revision: number;
    onClose: () => void;
    notify: Notify;
    changed?: () => void;
}) {
    const [load, retry] = useLoad(async () => {
        try {
            const [identity, social, pkg] = await Promise.all([api.getIdentity(), api.getSocial(), api.getPackage(id)]);
            // Invites go to friends (mutual follows) only; the friend still accepts before joining.
            const friends = mockMode ? await api.listFriends() : sortContacts(mutualFriends(social?.contacts ?? [])).map(contactFriend);
            return { identity, social, pkg, friends };
        } catch (e) { throw new Error(inviteErrorMessage(e)); }
    }, `${id}-${revision}`);
    const [selected, setSelected] = useState<string[]>([]);
    const [busy, setBusy] = useState(false);
    const [results, setResults] = useState<Record<string, { message: string; ok: boolean }>>({});
    const working = useRef(false);
    const canSign = load.status === 'ready' && load.data.identity?.kind === 'local';
    const notifyRef = useRef(notify); notifyRef.current = notify;
    useEffect(() => { if (load.status === 'error') notifyRef.current(load.message, 'error'); }, [load]);
    const send = async () => {
        if (working.current || !canSign || load.status !== 'ready') return;
        working.current = true;
        setBusy(true);
        let sent = false;
        const op = diagAction('send-invite', { page: 'invite-dialog', package: id, count: selected.length });
        for (const pubkey of selected) {
            const friend = load.data.friends.find(friend => friend.id === pubkey);
            if (!friend) continue;
            try {
                await api.sendInvite(pubkey, id, undefined, op);
                const message = `Invite sent to ${friend.name}.`;
                setResults(old => ({ ...old, [pubkey]: { message, ok: true } }));
                setSelected(old => old.filter(key => key !== pubkey));
                notify(message, 'success'); sent = true;
            } catch (e) {
                const message = `${friend.name}: ${inviteErrorMessage(e)}`;
                setResults(old => ({ ...old, [pubkey]: { message, ok: false } })); notify(message, 'error');
            }
        }
        working.current = false; setBusy(false);
        if (sent) changed();
    };
    return <Dialog title={`Invite friends${load.status === 'ready' ? ` to ${load.data.pkg.title}` : ''}`} onClose={onClose}>
        <Status state={load} retry={retry}/>{load.status === 'ready' && <>
            {canSign ? <><p>Choose who to invite.</p>{load.data.friends.length === 0 && <p className="hint">No friends yet. A friend is someone you follow who follows you back.</p>}
                {load.data.friends.map(friend => <InviteFriendRow key={friend.id} friend={friend} checked={selected.includes(friend.id)} busy={busy || results[friend.id]?.ok === true} select={checked => setSelected(checked ? [...selected, friend.id] : selected.filter(id => id !== friend.id))}/>)}
                <div className="actions"><button className="btn btn-play" disabled={busy || selected.length === 0} onClick={() => void send()}>{busy ? 'Sending…' : 'Send invite'}</button><button className="btn" disabled={busy} onClick={onClose}>{Object.keys(results).length ? 'Done' : 'Cancel'}</button></div>
            </> : <p className="hint">{inviteIdentityNote(load.data.identity)}</p>}
            {load.data.social?.privateOnly && <p className="hint">{privateInviteNote}</p>}
        </>}
        {Object.keys(results).length > 0 && <ul className="invite-results" aria-label="Invite results">{Object.entries(results).map(([key, result]) => <li key={key} className={result.ok ? 'invite-ready' : 'error-text'} role={result.ok ? 'status' : 'alert'}>{result.message}</li>)}</ul>}
    </Dialog>;
}
