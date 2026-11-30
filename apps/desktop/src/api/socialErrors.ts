import type { SocialErrorCode } from './types';

const messages: Record<SocialErrorCode, string> = {
    PRESENCE_SETTINGS: 'Online status is off because its saved settings cannot be read safely. Choose your friends and save again.',
    PRESENCE_DELIVERY: 'Your online status could not reach every chosen friend.',
    FOLLOWS_UNKNOWN: "Couldn't confirm your current friends list with any relay, so nothing was changed. Try again.",
    PUBLISH_FAILED: 'No relay accepted the change, so nothing was changed.',
    RELAY_UNREACHABLE: "Couldn't reach any relay.",
    INVALID_KEY: "That key isn't valid.",
    INVALID_PASSWORD: 'Wrong password, or the password is too short (8 characters minimum).',
    IDENTITY_READ_ONLY: "This identity is watch-only, so it can't make changes.",
    IDENTITY_CORRUPT: "Your saved identity can't be read. Remove it and import your backup.",
    SELF_FOLLOW: "That's your own key.",
    IDENTITY_EXISTS: 'Remove your current identity before adding another.',
    IDENTITY_MISSING: 'Create or import an identity in Settings first.',
    PROTECT_FAILED: "Your key couldn't be protected on this PC.",
    KEYCHAIN_UNAVAILABLE: "macOS kept your key locked. Your identity is still saved. Allow nosblox when the keychain asks, then try again.",
    INVALID_RELAY_URL: 'Use a valid secure relay address starting with wss://.',
    INVALID_RELAY_LIST: 'Check your relay list for duplicates and read or write permissions.',
    PRIVATE_RELAY_MENTIONED: 'This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public.',
    TOO_MANY_FOLLOWS: 'Your friends list has reached its limit.',
    PROFILE_INVALID: 'Check your profile: names can have 64 characters and about can have 500.',
    IO: "Your saved social data couldn't be read or written.",
    INTERNAL: 'The action could not finish. Try again.',
    SIGNAL_FLOW: 'This invite cannot take that action now. Refresh your invites.',
    SIGNAL_CLOCK_BEHIND: 'Your PC clock is behind the time nosblox last saw, so nothing was sent or synced. Fix the clock, then reset the signaling clock in Play together.',
    RELAY_AUTH_REQUIRED: 'This relay requires sign-in, which nosblox does not give it.',
    RELAY_AUTH_REFUSED: 'nosblox signed in to this relay with your identity, and the relay refused it.',
    RELAY_RESTRICTED: "Your relay doesn't accept this account yet. Ask the relay's owner to add your key.",
    RELAY_RATE_LIMITED: 'Your relay is busy right now; nosblox will retry.',
    INSTALL_REQUIRED: 'Install or update this game on this PC to the invited version first.',
    SIGNAL_NOT_CONTACT: 'Only people on your current friends list can exchange invites with you.',
    SIGNAL_INVALID: 'Check the invite text or join details. They contain an invalid value.',
    SIGNAL_STATE_CORRUPT: 'Your saved invites cannot be read safely. They have been left unchanged.',
    INVALID_ADDRESS: 'Enter an IP address and a port between 1 and 65535.',
    UNUSABLE_ADDRESS: 'This IP address cannot be used to join a game.',
    INVALID_SIGNER_URI: 'Paste the bunker:// connection string from your signer app.',
    REMOTE_SIGNER_UNREACHABLE: "Your signer app didn't answer in time. Check it is open and online, then try again.",
    REMOTE_SIGNER_REJECTED: 'Your signer app refused the request, so nothing was changed.',
    REMOTE_SIGNER_MISMATCH: 'Your signer app answered with a different key. Remove this identity and connect again.',
    IDENTITY_REMOTE: 'Your key lives in your signer app. Back it up there.',
    LAB_ENV_REQUIRED: 'This lab build was started without its own data folder and local relays. Close it and start it with the lab script.',
};
/** A relay answered but refuses this account (a whitelist, NIP-01 restricted/blocked). Shown with Copy my key. */
export const relayRestrictedText = messages.RELAY_RESTRICTED;
function errorText(e: unknown): string { return typeof e === 'string' ? e : e instanceof Error ? e.message : ''; }
export function socialErrorCode(e: unknown): SocialErrorCode | null {
    const code = errorText(e).match(/^([A-Z_]+):/)?.[1];
    return code && Object.hasOwn(messages, code) ? code as SocialErrorCode : null;
}
export function presenceErrorMessage(e: unknown): string {
    const code = socialErrorCode(e);
    if (code === 'IDENTITY_REMOTE') return 'Online status needs a key on this PC for now. Your signer app cannot encrypt it yet.';
    if (code === 'SIGNAL_NOT_CONTACT') return 'Choose people on your current friends list.';
    if (code === 'SIGNAL_INVALID') return 'Choose at most 64 friends.';
    if (code === 'PUBLISH_FAILED') return 'Your choices are saved, but your status could not reach a relay.';
    return socialErrorMessage(e);
}
export function presenceSettingsErrorMessage(error: string): string {
    return socialErrorCode(error) === 'PRESENCE_SETTINGS' ? presenceErrorMessage(error)
        : 'Your sharing choice could not be saved. It applies until nosblox restarts.';
}
export function socialErrorMessage(e: unknown): string {
    const code = socialErrorCode(e);
    return code ? messages[code] : errorText(e).replace(/^[A-Z_]+:\s*/, '') || 'The action could not finish. Try again.';
}
/** Invite commands: a remote (signer app) identity cannot encrypt invites yet (multiplayer-m3.md). */
export function inviteErrorMessage(e: unknown): string {
    return socialErrorCode(e) === 'IDENTITY_REMOTE'
        ? 'Invites need a key on this PC for now. Your signer app cannot encrypt them yet.'
        : socialErrorMessage(e);
}

/** S7.2b F3: the "Reset signaling clock" action and its confirmation (Play together, Invites). */
export const clockResetTexts = {
    action: 'Reset signaling clock',
    title: 'Reset the signaling clock?',
    body: 'Use this only after you fixed your PC clock. Messages you already received stay received.',
    kept: 'Invites that already ended stay ended. nosblox then checks your invites again.',
    confirm: 'Reset',
    cancel: 'Cancel',
    done: 'Signaling clock reset. Checking invites again.',
    busy: 'Signaling is busy. Try the reset again in a moment.',
    times: (wall: string, floor: string) => `Your PC clock: ${wall}. Saved signaling time: ${floor}.`,
} as const;
/** The two times a SIGNAL_CLOCK_BEHIND error names (Unix seconds), or null when it names none. */
export function clockBehindTimes(e: unknown): { wall: number; floor: number } | null {
    if (socialErrorCode(e) !== 'SIGNAL_CLOCK_BEHIND') return null;
    const [wall, floor] = [...errorText(e).matchAll(/\((\d{1,12}) seconds since Unix epoch\)/g)].map(match => Number(match[1]));
    return wall !== undefined && floor !== undefined ? { wall, floor } : null;
}
