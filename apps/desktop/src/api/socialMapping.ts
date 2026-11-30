import type { Contact, Friend, Identity, Invite, Joinability, LauncherPackage, Profile, ReceivedInvite, SocialSnapshot } from './types';

// Direction overrides and invisible or blank format characters could make
// text from other people display differently from what it contains, so they
// are shown as escapes.
// Combining marks sit in their own classes so none can attach to a neighbour.
const HIDDEN_FORMAT = /[\u00AD\u061C\u115F\u1160\u180E\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u2069\u3164\uFEFF\uFFA0\uFFF9-\uFFFB\u{E0000}-\u{E007F}]|\u034F|[\u17B4\u17B5]|[\u180B-\u180D\u180F]|[\uFE00-\uFE0F]/gu;
export const visibleText = (text: string): string =>
    text.replace(HIDDEN_FORMAT, c => `\\u{${c.codePointAt(0)!.toString(16).toUpperCase()}}`);
/** `visibleText`, cut to `max` characters for strings with no other length limit. */
export const boundedText = (text: string, max: number): string => {
    const chars = Array.from(text);
    return visibleText(chars.length > max ? `${chars.slice(0, max).join('')}…` : text);
};
// Control characters (C0, DEL, C1) and the line and paragraph separators: a file or a provider
// can put them in a name, where they would break a line or hide what follows.
const CONTROL = /[\p{Cc}\p{Zl}\p{Zp}]/gu;
/**
 * `boundedText`, with control characters shown as escapes too. For strings that come from a
 * file (DLL, class and member names) or from a Lightning provider, which have no other limit.
 */
export const untrustedText = (text: string, max: number): string =>
    boundedText(text, max).replace(CONTROL, c => `\\u{${c.codePointAt(0)!.toString(16).toUpperCase()}}`);
/** Remote package ids and versions are limited only by the message size cap. */
export const MAX_PACKAGE_TEXT = 64;
export const shortNpub = (npub: string): string => `${npub.slice(0, 9)}…${npub.slice(-4)}`;
export const contactName = (contact: Contact): string => visibleText(contact.profile?.displayName || contact.profile?.name || contact.petname || shortNpub(contact.npub));
export function identityProfile(identity: Identity | null, snapshot: SocialSnapshot | null): Profile {
    if (!identity) return { displayName: 'No identity', avatarInitial: '?', npub: '' };
    const displayName = visibleText(snapshot?.ownProfile?.displayName || snapshot?.ownProfile?.name || shortNpub(identity.npub));
    return { displayName, avatarInitial: displayName.slice(0, 1).toUpperCase(), npub: identity.npub };
}
export const contactFriend = (contact: Contact): Friend => ({ id: contact.pubkey, name: contactName(contact), npub: contact.npub, presence: 'unknown', activity: '' });
/** Friends are mutual follows: you follow them and they follow you back. */
export const mutualFriends = (contacts: readonly Contact[]): Contact[] => contacts.filter(contact => contact.followsMe);

/** Temporary adapter for the existing pending-invite card; S4b reads the full state. */
export function inviteCard(invite: ReceivedInvite, pkg: LauncherPackage, availability: Joinability, contact?: Contact): Invite {
    return { id: invite.inviteId, packageId: invite.packageId, packageTitle: pkg.title, joinability: availability,
        friend: contact ? contactFriend(contact) : { id: invite.host, npub: invite.hostNpub,
            name: shortNpub(invite.hostNpub), presence: 'unknown', activity: '' } };
}
