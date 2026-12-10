import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { Contact, Identity, PublishReport, SocialApi, SocialSnapshot, SyncReport } from '../api/types';
import { contactName, shortNpub, visibleText } from '../api/socialMapping';
import { socialErrorMessage } from '../api/socialErrors';
import { Dialog } from './shared';
import { CopyMyKey } from './CopyMyKey';
import './social.css';
import './social-friends.css';
import './zap.css';
import { PresenceStatus } from './PresenceStatus';
import { presenceErrorMessage } from '../api/socialErrors';
import type { ContactPresence } from '../api/types';
import { action as diagAction, inlineError } from '../diag';
import { appearOfflineSwitch, presenceTexts, useAppearOffline } from './PresenceSettings';
import { favoritesFirst, isFriendKey, readFriendFavorites, writeFriendFavorites } from './friendFavorites';

/** Friends are mutual follows. A one-way follow stays a follow (multiplayer-m3.md D6). */
export const friendTexts = {
    requestSent: 'Request sent',
    followingTitle: 'Following',
    followingHint: "They haven't followed you back yet.",
    followersTitle: 'Want to be friends',
    followersHint: 'They follow you. Follow back to become friends.',
    addBack: 'Add back',
    youOnline: 'You appear online to friends.',
    youOffline: 'You appear offline to friends.',
    noFriends: 'No friends yet.',
    addHint: 'Add one with their npub. You become friends once they follow you back.',
} as const;

export function lastSynced(syncedAt: number | null, now = Date.now()): string {
    if (syncedAt === null) return 'Not synced yet';
    const minutes = Math.max(0, Math.floor((now / 1000 - syncedAt) / 60));
    return `Last synced ${minutes === 0 ? 'just now' : minutes < 60 ? `${minutes} minute${minutes === 1 ? '' : 's'} ago` : minutes < 1440 ? `${Math.floor(minutes / 60)} hour${Math.floor(minutes / 60) === 1 ? '' : 's'} ago` : `${Math.floor(minutes / 1440)} day${Math.floor(minutes / 1440) === 1 ? '' : 's'} ago`}`;
}
/** Contacts shown by short npub have no displayName, name or petname. */
const named = (contact: Contact): boolean => Boolean(contact.profile?.displayName || contact.profile?.name || contact.petname);
/** Named contacts alphabetically (case-insensitive), npub-only contacts last; never mutates the input. */
export function sortContacts(contacts: readonly Contact[]): Contact[] {
    return [...contacts].sort((a, b) => named(a) !== named(b) ? (named(a) ? -1 : 1)
        : named(a) ? contactName(a).localeCompare(contactName(b), undefined, { sensitivity: 'base' }) : 0);
}
export function matchesContact(contact: Contact, query: string): boolean {
    const needle = query.toLowerCase();
    return [contactName(contact), contact.profile?.nip05, contact.petname, contact.npub]
        .some(value => value?.toLowerCase().includes(needle));
}
export const AVATAR_TINTS = 6;
/** Deterministic tint index derived from the pubkey. */
export function avatarTint(pubkey: string): number {
    let hash = 0;
    for (const char of pubkey) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
    return hash % AVATAR_TINTS;
}
export const avatarInitial = (contact: Contact): string => named(contact) ? (Array.from(contactName(contact))[0] ?? '?').toUpperCase() : '?';
const SEARCH_THRESHOLD = 8;
/** The profile's display-name limit (nosblox-social MAX_NAME_CHARS). Games show at most 24 plain characters of it (ports-m4.md SD12). */
const MAX_OWN_NAME = 64;

type FavoriteView = { scope: { owner: string }; keys: ReadonlySet<string>; error: boolean };

export function SocialFriends({ api, revision, settings, changed, tip }: {
    api: SocialApi; revision: number; settings: () => void; changed: () => void;
    /** Opens the tip dialog for one friend. A watch-only identity can still tip: the private tip needs no signature. */
    tip?: (contact: Contact) => void;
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
    const [adding, setAdding] = useState(false);
    const [query, setQuery] = useState('');
    const targetInput = useRef<HTMLInputElement | null>(null);
    const favoritesOwner = snapshot?.owner === identity?.pubkey && isFriendKey(identity?.pubkey) ? identity.pubkey : null;
    const [favoriteState, setFavoriteState] = useState<FavoriteView | null>(null);
    const currentFavorites = useRef<FavoriteView | null>(null);
    useEffect(() => {
        const next = favoritesOwner ? {
            scope: { owner: favoritesOwner }, keys: readFriendFavorites(favoritesOwner), error: false,
        } : null;
        currentFavorites.current = next;
        setFavoriteState(next);
        return () => { currentFavorites.current = null; };
    }, [favoritesOwner]);
    const loadedFavorites = favoriteState?.scope.owner === favoritesOwner ? favoriteState : null;
    const toggleFavorite = (friend: Contact) => {
        const current = currentFavorites.current;
        // Discard callbacks from an earlier identity view, even on return to
        // that same identity. Queued clicks within this view use the latest save.
        if (!current || current.scope !== loadedFavorites?.scope || !friend.followsMe || !isFriendKey(friend.pubkey)) return;
        const keys = new Set(current.keys);
        if (!keys.delete(friend.pubkey)) keys.add(friend.pubkey);
        const saved = writeFriendFavorites(current.scope.owner, keys);
        const next = { scope: current.scope, keys: saved ? keys : current.keys, error: !saved };
        currentFavorites.current = next;
        setFavoriteState(next);
    };
    const [presence, setPresence] = useState<ContactPresence[]>([]);
    const [presenceError, setPresenceError] = useState('');
    const [offlineWarnings, setOfflineWarnings] = useState<{ pubkey: string; name: string }[]>([]);
    const [ownName, setOwnName] = useState('');
    const status = useAppearOffline(api, identity, revision);
    const [, setClock] = useState(0);
    useEffect(() => { const timer = setInterval(() => setClock(n => n + 1), 60_000); return () => clearInterval(timer); }, []);
    useEffect(() => {
        let current = true;
        let pending = false;
        setPresence([]); setPresenceError('');
        const refresh = async () => {
            if (pending) return;
            pending = true;
            try { const value = await api.getPresence(); if (current) { setPresence(value.contacts); setPresenceError(''); } }
            catch (e) { if (current) { setPresence([]); setPresenceError(presenceErrorMessage(e)); } }
            finally { pending = false; }
        };
        void refresh();
        const timer = setInterval(() => void refresh(), 5_000);
        return () => { current = false; clearInterval(timer); };
    }, [api, revision]);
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
    // The test harness renders without a DOM, so the ref can stay empty.
    useEffect(() => { if (adding) targetInput.current?.focus?.(); }, [adding]);
    useEffect(() => { inlineError('friends', error); }, [error]);
    const act = async (action: 'sync' | 'follow' | 'unfollow' | 'name', addBack?: Contact) => {
        diagAction(action === 'follow' ? 'add-friend' : action === 'sync' ? 'friends-sync' : action === 'name' ? 'set-name' : 'unfollow', { page: 'together' });
        setBusy(true); setSigning(action !== 'sync'); setError('');
        try {
            let report: PublishReport | SyncReport;
            if (action === 'name') {
                report = await api.updateProfile({ displayName: ownName.trim() });
                setOwnName('');
            } else if (action === 'unfollow') {
                const result = await api.unfollow(removing!.pubkey);
                setOfflineWarnings(result.offlineUndelivered.map(friend => {
                    const contact = snapshot?.contacts.find(contact => contact.pubkey === friend.pubkey);
                    return { pubkey: friend.pubkey, name: contact ? contactName(contact) : friend.npub };
                }));
                report = result;
            } else report = action === 'sync' ? await api.syncSocial() : await api.follow(addBack ? addBack.pubkey : target, addBack ? undefined : petname || undefined);
            setSnapshot(report.snapshot); changed();
            if (action === 'follow' && !addBack) { setTarget(''); setPetname(''); setAdding(false); }
            if (action === 'unfollow') setRemoving(null);
        }
        catch (e) { setError(socialErrorMessage(e)); }
        finally { setBusy(false); setSigning(false); }
    };
    const cancelAdd = () => { setAdding(false); setTarget(''); setPetname(''); };
    const canSign = Boolean(identity && identity.kind !== 'read-only');
    const syncing = busy && !signing;
    const contacts = snapshot?.contacts ?? [];
    const followers = snapshot?.followers ?? [];
    const total = contacts.filter(contact => contact.followsMe).length;
    const searchable = contacts.length + followers.length > SEARCH_THRESHOLD;
    const needle = searchable ? query.trim() : '';
    const matching = (list: readonly Contact[]) => sortContacts(list).filter(contact => !needle || matchesContact(contact, needle));
    const friends = matching(contacts.filter(contact => contact.followsMe));
    const shown = loadedFavorites ? favoritesFirst(friends, loadedFavorites.keys) : friends;
    const following = matching(contacts.filter(contact => !contact.followsMe));
    const wanting = matching(followers);
    const person = (contact: Contact, extra?: ReactNode) => {
        const name = contactName(contact); const nip05 = contact.profile?.nip05 && visibleText(contact.profile.nip05);
        return <><span className={`social-avatar tint-${avatarTint(contact.pubkey)}`} aria-hidden="true">{avatarInitial(contact)}</span>
            <div className="who"><strong className="social-line" title={name}>{name}</strong>
                {nip05 ? <span className="hint social-line" title={`claims ${nip05}`}>{`claims ${nip05}`}</span>
                    : <span className="hint social-line mono" title={contact.npub}>{shortNpub(contact.npub)}</span>}
                {extra}</div></>;
    };
    return <section className="panel social-friends" aria-label="Friends">
        <div className="social-friends-head">
            <h2>Friends{snapshot && <span className="count" aria-label={`${total} friend${total === 1 ? '' : 's'}`}>{total}</span>}</h2>
            {!loading && snapshot && <button className="small-btn" disabled={busy} onClick={() => void act('sync')}>{syncing ? 'Syncing…' : 'Sync'}</button>}
        </div>
        {loading ? <p role="status">Loading friends…</p> : snapshot ? <>
            <p className="hint social-synced">{lastSynced(snapshot.syncedAt)}</p>
            {identity?.kind === 'read-only' && <p className="hint">Watch-only: you can't change this list from nosblox.</p>}
            {canSign && !adding && <button className="small-btn social-add-toggle" onClick={() => setAdding(true)}>Add friend</button>}
            {canSign && adding && <form className="social-add" onSubmit={e => { e.preventDefault(); if (!busy) void act('follow'); }}><fieldset disabled={busy}>
                <label className="field">Add friend (npub/nprofile)<input ref={targetInput} autoComplete="off" spellCheck={false} value={target} onChange={e => setTarget(e.target.value)}/></label>
                <label className="field">Nickname (optional)<input value={petname} onChange={e => setPetname(e.target.value)}/></label>
                <div className="actions"><button className="btn" type="submit" disabled={!target.trim()}>{busy && signing && !removing && identity?.kind === 'remote' ? 'Approve in your signer app...' : 'Add'}</button>
                    <button className="btn" type="button" onClick={cancelAdd}>Cancel</button></div></fieldset></form>}
            {canSign && !snapshot.ownProfile?.displayName && !snapshot.ownProfile?.name && <form className="social-add social-your-name" onSubmit={e => { e.preventDefault(); if (!busy && ownName.trim()) void act('name'); }}><fieldset disabled={busy}>
                <p className="hint">You have no name yet, so each friend sees the nickname they gave you, or your key. Set one so every friend and the game show the same name.</p>
                <label className="field">Your name<input autoComplete="off" maxLength={MAX_OWN_NAME} value={ownName} onChange={e => setOwnName(e.target.value)}/></label>
                <div className="actions"><button className="btn" type="submit" disabled={!ownName.trim()}>{busy && signing && identity?.kind === 'remote' ? 'Approve in your signer app...' : 'Save name'}</button></div></fieldset></form>}
            {identity?.kind === 'local' && <div className="social-self-status">
                <span className="hint">{status.presence.appearOffline ? friendTexts.youOffline : friendTexts.youOnline}</span>
                {appearOfflineSwitch({ checked: status.presence.appearOffline, disabled: status.loading || status.busy, save: appearOffline => void status.save(appearOffline) })}
            </div>}
            {status.error && <p className="error-text" role="alert">{status.error}</p>}
            {status.offlineUndelivered.map(friend => {
                const contact = contacts.find(contact => contact.pubkey === friend.pubkey);
                return <p className="error-text" role="alert" key={friend.pubkey}>{presenceTexts.offlineNotSent(contact ? contactName(contact) : friend.npub)}</p>;
            })}
            {total === 0 && <><p>{friendTexts.noFriends}</p>{canSign && <p className="hint">{friendTexts.addHint}</p>}</>}
            {searchable && <label className="social-search"><span className="social-visually-hidden">Search friends</span>
                <input type="search" autoComplete="off" spellCheck={false} placeholder="Search friends" value={query} onChange={e => setQuery(e.target.value)}/></label>}
            {needle && shown.length + following.length + wanting.length === 0 && <p className="hint">{`No friends match "${needle}".`}</p>}
            {loadedFavorites?.error && <p className="error-text" role="alert">Could not save favorites on this device.</p>}
            {shown.length > 0 && <ul className="social-contacts" aria-label="Friends list">{shown.map(contact => {
                const name = contactName(contact);
                const pinned = loadedFavorites?.keys.has(contact.pubkey) ?? false;
                return <li className="social-contact" key={contact.pubkey}>
                    {favoritesOwner && loadedFavorites && isFriendKey(contact.pubkey) && <button type="button" className="small-btn social-favorite"
                        aria-label={`Pin ${name} as a favorite`} aria-pressed={pinned}
                        title={pinned ? 'Unpin favorite on this device' : 'Pin favorite on this device'} onClick={() => toggleFavorite(contact)}>
                        <span aria-hidden="true">{pinned ? '★' : '☆'}</span>
                    </button>}
                    {person(contact, <PresenceStatus presence={presence.find(entry => entry.npub === contact.npub)}/>)}
                    {tip && <button className={`social-tip${canSign ? '' : ' social-tip-only'}`} aria-label={`Tip ${name}`} onClick={() => tip(contact)}>Tip</button>}
                    {canSign && <button className="social-unfollow" disabled={busy} aria-label={`Unfollow ${name}`} onClick={() => { setError(''); setRemoving(contact); }}>Unfollow</button>}
                </li>;
            })}</ul>}
            {wanting.length > 0 && <><h3 className="social-subhead">{friendTexts.followersTitle}</h3><p className="hint">{friendTexts.followersHint}</p>
                <ul className="social-contacts" aria-label={friendTexts.followersTitle}>{wanting.map(contact => {
                    const name = contactName(contact);
                    return <li className="social-contact" key={contact.pubkey}>
                        {person(contact)}
                        {canSign && <button className="small-btn" disabled={busy} aria-label={`Add back ${name}`} onClick={() => void act('follow', contact)}>{friendTexts.addBack}</button>}
                    </li>;
                })}</ul></>}
            {following.length > 0 && <><h3 className="social-subhead">{friendTexts.followingTitle}</h3><p className="hint">{friendTexts.followingHint}</p>
                <ul className="social-contacts" aria-label={friendTexts.followingTitle}>{following.map(contact => {
                    const name = contactName(contact);
                    return <li className="social-contact" key={contact.pubkey}>
                        {person(contact, <span className="hint social-line">{friendTexts.requestSent}</span>)}
                        {tip && <button className={`social-tip${canSign ? '' : ' social-tip-only'}`} aria-label={`Tip ${name}`} onClick={() => tip(contact)}>Tip</button>}
                        {canSign && <button className="social-unfollow" disabled={busy} aria-label={`Unfollow ${name}`} onClick={() => { setError(''); setRemoving(contact); }}>Unfollow</button>}
                    </li>;
                })}</ul></>}
        </> : !error && <><p>Add a Nostr identity to see your friends.</p><button className="btn" onClick={settings}>Open Settings</button></>}
        {error && !removing && <><p className="error-text" role="alert">{error}</p><CopyMyKey message={error} npub={identity?.npub}/></>}
        {presenceError && <p className="error-text" role="alert">{presenceError}</p>}
        {offlineWarnings.map(friend => <p className="error-text" role="alert" key={friend.pubkey}>{presenceTexts.offlineNotSent(friend.name)}</p>)}
        {removing && <Dialog title="Unfollow friend" onClose={() => { setRemoving(null); setError(''); }}><p>Unfollow {contactName(removing)}?</p>
            <button className="btn btn-danger" disabled={busy} onClick={() => void act('unfollow')}>{busy && signing && identity?.kind === 'remote' ? 'Approve in your signer app...' : 'Confirm unfollow'}</button>
            <button className="btn" disabled={busy} onClick={() => { setRemoving(null); setError(''); }}>Cancel</button>
            {error && <p className="error-text" role="alert">{error}</p>}</Dialog>}
    </section>;
}
