import type { ContactPresence } from '../api/types';
import './presence.css';

/** A friend's status: Online while a fresh Online status is held, otherwise Offline
 *  (nothing received, expired, or Offline received). */
export function presenceOnline(presence: ContactPresence | undefined, now = Math.floor(Date.now() / 1000)): boolean {
    return presence?.state === 'online' && presence.expiresAt > now;
}
export function PresenceStatus({ presence, now = Math.floor(Date.now() / 1000) }: { presence?: ContactPresence; now?: number }) {
    const state = presenceOnline(presence, now) ? 'online' : 'offline';
    return <span className="presence-status"><span className={`presence-dot presence-${state}`} aria-hidden="true"/>{state === 'online' ? 'Online' : 'Offline'}</span>;
}
