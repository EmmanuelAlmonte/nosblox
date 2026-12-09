import type { ContactPresence } from '../api/types';
import './presence.css';

const updateTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** A friend's status: Online while a fresh Online status is held, otherwise Offline
 * (nothing received, expired, or Offline received). The timestamp says which it is. */
export function presenceOnline(presence: ContactPresence | undefined, now = Math.floor(Date.now() / 1000)): boolean {
    return presence?.state === 'online' && presence.expiresAt > now;
}
export function PresenceStatus({ presence, now = Math.floor(Date.now() / 1000) }: { presence?: ContactPresence; now?: number }) {
    const state = presenceOnline(presence, now) ? 'online' : 'offline';
    // The trusted receive path retains the last sentAt when a status expires, but
    // zero is the no-update sentinel and must never appear as a date.
    const sentAt = presence?.sentAt ?? 0;
    const sent = new Date(sentAt * 1000);
    const hasUpdate = sentAt > 0 && Number.isSafeInteger(sentAt) && Number.isFinite(sent.getTime());
    const expired = presence && (presence.state === 'unknown' || presence.expiresAt <= now);
    return <>
        <span className="presence-status"><span className={`presence-dot presence-${state}`} aria-hidden="true"/>{state === 'online' ? 'Online' : 'Offline'}</span>
        <span className="hint">{hasUpdate
            ? <>Last update <time dateTime={sent.toISOString()}>{updateTime.format(sent)}</time>{expired ? ' (expired)' : ''}</>
            : 'No status update received'}</span>
    </>;
}
