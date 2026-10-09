import type { Contact, Friend, Identity, Invite, Joinability, LauncherPackage, Profile, ReceivedInvite, SocialSnapshot } from './types';

export const shortNpub = (npub: string): string => `${npub.slice(0, 9)}…${npub.slice(-4)}`;
export const contactName = (contact: Contact): string => contact.profile?.displayName || contact.profile?.name || contact.petname || shortNpub(contact.npub);
export function identityProfile(identity: Identity | null, snapshot: SocialSnapshot | null): Profile {
    if (!identity) return { displayName: 'No identity', avatarInitial: '?', npub: '' };
    const displayName = snapshot?.ownProfile?.displayName || snapshot?.ownProfile?.name || shortNpub(identity.npub);
    return { displayName, avatarInitial: displayName.slice(0, 1).toUpperCase(), npub: identity.npub };
}
export const contactFriend = (contact: Contact): Friend => ({ id: contact.pubkey, name: contactName(contact), npub: contact.npub, presence: 'unknown', activity: '' });

/** Temporary adapter for the existing pending-invite card; S4b reads the full state. */
export function inviteCard(invite: ReceivedInvite, pkg: LauncherPackage, availability: Joinability, contact?: Contact): Invite {
    return { id: invite.inviteId, packageId: invite.packageId, packageTitle: pkg.title, joinability: availability,
        friend: contact ? contactFriend(contact) : { id: invite.host, npub: invite.hostNpub,
            name: shortNpub(invite.hostNpub), presence: 'unknown', activity: '' } };
}
