import type { ContactPresence } from '../api/types';
import { MAX_PACKAGE_TEXT, boundedText } from '../api/socialMapping';
import './presence.css';

export function PresenceStatus({ presence, now = Math.floor(Date.now() / 1000) }: { presence?: ContactPresence; now?: number }) {
    if (!presence || presence.state === 'unknown' || presence.expiresAt <= now) return null;
    // A friend's package title comes from their message, not the local catalog.
    const label = presence.state === 'playing' ? presence.packageTitle ? <>Playing <bdi>{boundedText(presence.packageTitle, MAX_PACKAGE_TEXT)}</bdi></> : 'Playing'
        : { online: 'Online', away: 'Away', offline: 'Offline' }[presence.state];
    return <span className="presence-status"><span className={`presence-dot presence-${presence.state}`} aria-hidden="true"/>{label}</span>;
}
