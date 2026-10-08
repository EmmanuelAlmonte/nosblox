import type { Contact, Friend, Identity, Profile, SocialSnapshot } from './types';

export const shortNpub = (npub: string): string => `${npub.slice(0, 9)}…${npub.slice(-4)}`;
export const contactName = (contact: Contact): string => contact.profile?.displayName || contact.profile?.name || contact.petname || shortNpub(contact.npub);
export function identityProfile(identity: Identity | null, snapshot: SocialSnapshot | null): Profile {
    if (!identity) return { displayName: 'No identity', avatarInitial: '?', npub: '' };
    const displayName = snapshot?.ownProfile?.displayName || snapshot?.ownProfile?.name || shortNpub(identity.npub);
    return { displayName, avatarInitial: displayName.slice(0, 1).toUpperCase(), npub: identity.npub };
}
export const contactFriend = (contact: Contact): Friend => ({ id: contact.pubkey, name: contactName(contact), npub: contact.npub, presence: 'unknown', activity: '' });
