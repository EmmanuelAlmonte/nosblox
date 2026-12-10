import { useEffect, useState } from 'react';
import type { PortSession } from '../api/types';

type Occupancy = { seat: number; kind: 'occupied' | 'vacated' };
type Activity = { seats: readonly number[]; events: readonly Occupancy[] };
const limit = 12;

export function observeSeats(before: Activity | null, seats: readonly number[]): Activity {
    if (!before) return { seats, events: [] };
    const events: Occupancy[] = [];
    for (const seat of before.seats) if (!seats.includes(seat)) events.push({ seat, kind: 'vacated' });
    for (const seat of seats) if (!before.seats.includes(seat)) events.push({ seat, kind: 'occupied' });
    return events.length ? { seats, events: [...before.events, ...events].slice(-limit) } : before;
}

export function LobbyActivity({ session, identity }: { session: PortSession | null; identity: string | null }) {
    if (!identity || !session?.id || !session.running || session.kind !== 'host' || session.lobby?.phase !== 'lobby') return null;
    // An unknown view, a page revisit or a different session/identity starts a fresh baseline.
    return <ObservedSeats key={`${identity}:${session.id}`} players={session.lobby.players}/>;
}

function ObservedSeats({ players }: { players: { seat: number }[] }) {
    const [activity, setActivity] = useState<Activity | null>(null);
    useEffect(() => { setActivity(previous => observeSeats(previous, players.map(player => player.seat))); }, [players]);
    return <details className="disclosure">
        <summary>Recent lobby seat activity</summary>
        <p className="hint">Changes observed in this host lobby while this page is open. Seat numbers don’t identify players or confirm a return.</p>
        {activity?.events.length ? <ol>{activity.events.map(({ seat, kind }, index) =>
            <li key={`${index}:${seat}:${kind}`}>Seat {seat} {kind === 'occupied' ? 'became occupied' : 'became empty'}</li>)}</ol>
            : <p>No seat changes observed yet.</p>}
    </details>;
}
