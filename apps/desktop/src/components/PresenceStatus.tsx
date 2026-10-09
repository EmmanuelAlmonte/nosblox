import type { ContactPresence } from '../api/types';
import './presence.css';

export function PresenceStatus({ presence, now = Math.floor(Date.now() / 1000) }: { presence?: ContactPresence; now?: number }) {
    if (!presence || presence.state === 'unknown' || presence.expiresAt <= now) return null;
    const label = presence.state === 'playing' ? presence.packageTitle ? `Playing ${presence.packageTitle}` : 'Playing'
        : { online: 'Online', away: 'Away', offline: 'Offline' }[presence.state];
    return <span className="presence-status"><span className={`presence-dot presence-${presence.state}`} aria-hidden="true"/>{label}</span>;
}
