import type { ReceivedInvite } from '../api/types';
import { receivedSentAt } from './inviteTimes';

export interface ArrivalPreferences { enabled: boolean; start: string; end: string }
const key = 'nosblox.invite-arrival-notices';
const defaults: ArrivalPreferences = { enabled: false, start: '', end: '' };
const validTime = (value: unknown): value is string => typeof value === 'string' && /^([01]\d|2[0-3]):[0-5]\d$/.test(value);

export function readArrivalPreferences(): ArrivalPreferences {
    try {
        const saved = JSON.parse(globalThis.localStorage.getItem(key) ?? 'null') as Partial<ArrivalPreferences> | null;
        return { enabled: saved?.enabled === true, start: validTime(saved?.start) ? saved.start : '', end: validTime(saved?.end) ? saved.end : '' };
    } catch { return defaults; }
}
export function saveArrivalPreferences(value: ArrivalPreferences): boolean {
    try { globalThis.localStorage.setItem(key, JSON.stringify(value)); return true; } catch { return false; }
}

export function inQuietHours({ start, end }: ArrivalPreferences, now: Date): boolean {
    if (!validTime(start) || !validTime(end) || start === end) return false;
    const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
    return start < end ? start <= time && time < end : time >= start || time < end;
}

export interface ArrivalBaseline { at: number; seen: ReadonlySet<string> }
/** A full report establishes a baseline; old pending IDs from history cannot qualify. */
export function observeInviteArrivals(before: ArrivalBaseline | null, received: readonly ReceivedInvite[], at: number, applied: number) {
    const baseline: ArrivalBaseline = { at, seen: new Set(received.map(invite => invite.inviteId)) };
    const count = before && at >= before.at && applied > 0 ? new Set(received.filter(invite => {
        // Expiry minus the permitted maximum TTL is a lower bound, not the sender's exact clock.
        const oldest = receivedSentAt(invite);
        return invite.state.state === 'pending' && invite.expiresAt > at && !before.seen.has(invite.inviteId)
            && before.at < oldest && oldest <= at;
    }).map(invite => invite.inviteId)).size : 0;
    return { baseline, count };
}
