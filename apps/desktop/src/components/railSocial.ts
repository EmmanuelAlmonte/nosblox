import { useEffect, useState } from 'react';
import type { Friend, InviteLists, LauncherApi, PresenceView } from '../api/types';
import { mockMode } from '../features';
import { INVITE_POLL_MS } from './Invites';
// The small friends summary in the rail (hub redesign HX4): how many friends are online and how
// many invites wait for an answer. One light read; the full lists live on Play together.

/** Friends whose received presence is online or playing and has not expired. */
export function onlineCount(view: Pick<PresenceView, 'contacts'>, now = Date.now()): number {
    const seconds = Math.floor(now / 1000);
    return view.contacts.filter(entry => (entry.state === 'online' || entry.state === 'playing') && entry.expiresAt > seconds).length;
}
/** The mock friends list carries presence on each friend. */
export function mockOnlineCount(friends: readonly Pick<Friend, 'presence'>[]): number {
    return friends.filter(friend => friend.presence === 'online' || friend.presence === 'playing').length;
}
/** Received invites still waiting for an answer. */
export function pendingInvites(lists: Pick<InviteLists, 'received'>, now = Date.now()): number {
    const seconds = Math.floor(now / 1000);
    return lists.received.filter(invite => invite.state.state === 'pending' && invite.expiresAt > seconds).length;
}
export function onlineLabel(count: number): string {
    return count === 0 ? 'No friends online' : `${count} ${count === 1 ? 'friend' : 'friends'} online`;
}
export interface SocialSummary { online: number | null; invites: number; }

const SUMMARY_POLL_MS = 30_000;
/**
 * Reads the summary on start, on every revision and every 30 s. Invites used to be fetched on
 * every page by the rail; to keep new invites arriving while Play together is closed, the summary
 * syncs them on the same period (INVITE_POLL_MS, 15 s), and leaves that to the Invites list while it is on screen.
 * A failed read shows nothing rather than a count nobody measured.
 */
export function useSocialSummary(api: LauncherApi, revision: number, invitesOnScreen: boolean): SocialSummary {
    const [summary, setSummary] = useState<SocialSummary>({ online: null, invites: 0 });
    useEffect(() => {
        let live = true;
        const readOnline = async () => {
            try {
                const online = mockMode ? mockOnlineCount(await api.listFriends()) : onlineCount(await api.getPresence());
                if (live) setSummary(old => ({ ...old, online }));
            }
            catch { if (live) setSummary(old => ({ ...old, online: null })); }
        };
        const readInvites = async (sync: boolean) => {
            try {
                const identity = await api.getIdentity();
                if (!identity) { if (live) setSummary(old => ({ ...old, invites: 0 })); return; }
                const lists = sync && identity.kind === 'local' ? await api.syncInvites() : await api.getInvites();
                if (live) setSummary(old => ({ ...old, invites: pendingInvites(lists) }));
            }
            catch { /* keep the last count; the Invites list reports errors */ }
        };
        void readOnline();
        void readInvites(!invitesOnScreen);
        const online = setInterval(() => void readOnline(), SUMMARY_POLL_MS);
        const invites = setInterval(() => void readInvites(!invitesOnScreen), invitesOnScreen ? SUMMARY_POLL_MS : INVITE_POLL_MS);
        return () => { live = false; clearInterval(online); clearInterval(invites); };
    }, [api, revision, invitesOnScreen]);
    return summary;
}
