import type { ContactPresence } from '../api/types';
import './presence.css';

const updateTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const maxDateSeconds = 8_640_000_000_000; // JavaScript Date's upper bound, converted from milliseconds.

function hasPresenceTiming(presence: ContactPresence | undefined): presence is ContactPresence {
    return !!presence && Number.isSafeInteger(presence.sentAt) && Number.isSafeInteger(presence.expiresAt)
        && presence.sentAt > 0 && presence.expiresAt > presence.sentAt && presence.expiresAt <= maxDateSeconds;
}

/** A friend's status: Online while a fresh Online status is held, otherwise Offline
 * (nothing received, expired, or Offline received). The timestamp says which it is. */
export function presenceOnline(presence: ContactPresence | undefined, now = Math.floor(Date.now() / 1000)): boolean {
    return hasPresenceTiming(presence) && presence.state === 'online' && presence.expiresAt > now;
}
export function PresenceStatus({ presence, now = Math.floor(Date.now() / 1000) }: { presence?: ContactPresence; now?: number }) {
    const state = presenceOnline(presence, now) ? 'online' : 'offline';
    // The trusted receive path retains the last sentAt when a status expires, but
    // zero is the no-update sentinel and must never appear as a date.
    const sent = hasPresenceTiming(presence) ? new Date(presence.sentAt * 1000) : null;
    const expired = presence && (presence.state === 'unknown' || presence.expiresAt <= now);
    const noUpdate = !presence || (presence.sentAt === 0 && presence.expiresAt === 0);
    return <>
        <span className="presence-status"><span className={`presence-dot presence-${state}`} aria-hidden="true"/>{state === 'online' ? 'Online' : 'Offline'}</span>
        <span className="hint">{sent
            ? <>Last update <time dateTime={sent.toISOString()}>{updateTime.format(sent)}</time>{expired ? ' (expired)' : ''}</>
            : noUpdate ? 'No status update received' : 'Status update unavailable'}</span>
    </>;
}
