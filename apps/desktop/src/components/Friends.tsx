import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import type { Friend, Invite, Joinability, LauncherApi, Settings } from '../api/types';
import { Dialog, messageOf, Status, useLoad } from './shared';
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

export function FriendsContent({ friends, invites, busy, respond, open }: {
    friends: Friend[]; invites: Invite[]; busy: boolean;
    respond: (id: string, accept: boolean) => void; open: (id: string) => void;
}) {
    return <>{invites.map(invite => <div className="invite-card" key={invite.id}><p><b>{invite.friend.name}</b> invited you to {invite.packageTitle}</p><div className="row"><button className="small-btn accept" disabled={busy} aria-label={`Accept ${invite.packageTitle} invite: ${invite.joinability.label}`} onClick={() => respond(invite.id, true)}>Accept</button><button className="small-btn" disabled={busy} onClick={() => respond(invite.id, false)}>Not now</button></div><JoinabilityLabel value={invite.joinability}/></div>)}
        {friends.map(friend => <div className="friend friend-row" key={friend.id}><FriendAvatar friend={friend}/><div className="who"><div className="name">{friend.name}</div>{friend.presence !== 'unknown' && <div className="what">{friend.activity} · {friend.presence}</div>}</div>{friend.packageId && <>
            <button className="small-btn" aria-label={`${friend.joinability?.canJoin ? 'Join' : 'View'} ${friend.name}’s package: ${friend.joinability?.label ?? 'Availability unknown'}`} onClick={() => open(friend.packageId!)}>{friend.joinability?.canJoin ? 'Join' : 'View'}</button>
            <div className="friend-join-support"><JoinabilityLabel value={friend.joinability ?? { canJoin: false, label: 'Availability unknown' }}/></div>
        </>}</div>)}
    </>;
}

export function InviteFriendRow({ friend, checked, busy, select }: {
    friend: Friend; checked: boolean; busy: boolean; select: (checked: boolean) => void;
}) {
    return <label className="friend check friend-invite-row"><input type="checkbox" checked={checked} disabled={busy} onChange={e => select(e.target.checked)}/><FriendAvatar friend={friend}/><span>{friend.name}<span className="friend-invite-presence">{friend.presence !== 'unknown' && `${friend.presence} · `}{friend.npub.slice(0, 12)}…</span></span></label>;
}

export function Friends({ api, revision, open, notify }: {
    api: LauncherApi;
    revision: number;
    open: (id: string) => void;
    notify: (message: string) => void;
}) {
    const [load, retry] = useLoad(async () => ({ friends: await api.listFriends(), invites: await api.listInvites(), settings: await api.getSettings() }), revision);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const respond = async (id: string, accept: boolean) => { setBusy(true); setError(''); try {
        const packageId = await api.respondInvite(id, accept);
        if (packageId)
            open(packageId);
        else
            notify('Invite dismissed.');
        retry();
    }
    catch (e) {
        setError(messageOf(e));
    }
    finally {
        setBusy(false);
    } };
    return <section aria-label="Friends"><div className="panel"><FriendsHeading visibility={load.status === 'ready' ? load.data.settings.friendsVisibility : undefined}/><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.friends.length === 0 && load.data.invites.length === 0}/>{load.status === 'ready' && <FriendsContent friends={load.data.friends} invites={load.data.invites} busy={busy} respond={(id, accept) => void respond(id, accept)} open={open}/>}{error && <p className="error-text" role="alert">{error}</p>}</div></section>;
}
export function InviteDialog({ api, id, revision, onClose, notify }: {
    api: LauncherApi;
    id: string;
    revision: number;
    onClose: () => void;
    notify: (message: string) => void;
}) {
    const [load, retry] = useLoad(async () => ({ friends: await api.listFriends(), pkg: await api.getPackage(id) }), revision);
    const [selected, setSelected] = useState<string[]>([]);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const send = async () => {
        setBusy(true);
        setError('');
        try {
            for (const friend of selected)
                await api.sendInvite(friend, id);
            notify(`Invite sent to ${selected.length} friend${selected.length === 1 ? '' : 's'}.`);
            onClose();
        }
        catch (e) {
            setError(messageOf(e));
        }
        finally {
            setBusy(false);
        }
    };
    return <Dialog title={`Invite friends${load.status === 'ready' ? ` to ${load.data.pkg.title}` : ''}`} onClose={onClose}><p>Choose who to invite.</p><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.friends.length === 0}/>{load.status === 'ready' && <>{load.data.friends.map(friend => <InviteFriendRow key={friend.id} friend={friend} checked={selected.includes(friend.id)} busy={busy} select={checked => setSelected(checked ? [...selected, friend.id] : selected.filter(id => id !== friend.id))}/>)}<div className="confirm-box"><span>Invite link: nosblox://example/invite/{id}</span></div><div className="actions"><button className="btn btn-play" disabled={busy || selected.length === 0} onClick={() => void send()}>{busy ? 'Sending…' : 'Send invite'}</button><button className="btn" onClick={onClose}>Cancel</button></div></>}{error && <p className="error-text" role="alert">{error}</p>}</Dialog>;
}
