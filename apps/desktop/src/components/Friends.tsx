import { useState } from 'react';
import type { LauncherApi } from '../api/types';
import { Dialog, messageOf, Status, useLoad } from './shared';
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
    return <aside className="rail" aria-label="Friends"><div className="panel"><h2>Friends <span className="hint">{load.status === 'ready' ? `${load.data.settings.friendsVisibility} list` : ''}</span></h2><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.friends.length === 0 && load.data.invites.length === 0}/>{load.status === 'ready' && <>
    {load.data.invites.map(invite => <div className="invite-card" key={invite.id}><p><b>{invite.friend.name}</b> invited you to {invite.packageTitle}</p><div className="row"><button className="small-btn accept" disabled={busy} onClick={() => void respond(invite.id, true)}>Accept</button><button className="small-btn" disabled={busy} onClick={() => void respond(invite.id, false)}>Not now</button></div></div>)}
    {load.data.friends.map(friend => <div className="friend" key={friend.id}><span className={`avatar presence-${friend.presence}`} aria-hidden="true">{friend.name.slice(0, 2).toUpperCase()}</span><div className="who"><div className="name">{friend.name}</div><div className="what">{friend.activity} · {friend.presence}</div></div>{friend.packageId && <button className="small-btn" onClick={() => open(friend.packageId!)}>Join</button>}</div>)}
  </>}{error && <p className="error-text" role="alert">{error}</p>}<p className="rail-note">Game traffic uses the game’s own networking.</p></div></aside>;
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
    return <Dialog title={`Invite friends${load.status === 'ready' ? ` to ${load.data.pkg.title}` : ''}`} onClose={onClose}><p>Choose who to invite.</p><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.friends.length === 0}/>{load.status === 'ready' && <>{load.data.friends.map(friend => <label className="friend check" key={friend.id}><input type="checkbox" checked={selected.includes(friend.id)} disabled={busy} onChange={e => setSelected(e.target.checked ? [...selected, friend.id] : selected.filter(id => id !== friend.id))}/><span className="avatar" aria-hidden="true">{friend.name.slice(0, 2).toUpperCase()}</span><span>{friend.name}<span className="hint">{friend.presence} · {friend.npub.slice(0, 12)}…</span></span></label>)}<div className="confirm-box"><span>Invite link: nosblox://example/invite/{id}</span></div><div className="actions"><button className="btn btn-play" disabled={busy || selected.length === 0} onClick={() => void send()}>{busy ? 'Sending…' : 'Send invite'}</button><button className="btn" onClick={onClose}>Cancel</button></div></>}{error && <p className="error-text" role="alert">{error}</p>}</Dialog>;
}
