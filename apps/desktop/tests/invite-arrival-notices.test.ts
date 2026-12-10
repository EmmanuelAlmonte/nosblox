import { afterEach, expect, it, vi } from 'vitest';
import type { ReceivedInvite } from '../src/api/types';
import { INVITE_TTL_SECS } from '../src/components/inviteTimes';
import { inQuietHours, observeInviteArrivals, readArrivalPreferences, saveArrivalPreferences } from '../src/components/inviteArrivalNotices';

const invite = (id: string, at: number, state: 'pending' | 'accepted' = 'pending'): ReceivedInvite => ({
    inviteId: id, host: '', hostNpub: '', packageId: '', packageVersion: '', packageSha256: null,
    expiresAt: at + INVITE_TTL_SECS, note: null, state: { state }, compat: null,
});

afterEach(() => vi.unstubAllGlobals());

it('baselines the first view and counts only newly observed live pending IDs from a positive sync', () => {
    const original = invite('opened', 90);
    const first = observeInviteArrivals(null, [original], 100, 1);
    expect(first.count).toBe(0);
    const next = invite('new', 107);
    const book = [original, next, next, invite('old history', 97), invite('accepted', 108, 'accepted'), invite('future', 130)];
    expect(observeInviteArrivals(first.baseline, book, 110, 0).count).toBe(0);
    const seen = observeInviteArrivals(first.baseline, book, 110, 5);
    expect(seen.count).toBe(1);
    expect(observeInviteArrivals(seen.baseline, book, 115, 2).count).toBe(0);
    expect(observeInviteArrivals(null, book, 115, 2).count).toBe(0);
});

it('defaults off and uses a local quiet interval with no wrap or midnight mistakes', () => {
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (key: string) => storage.get(key) ?? null, setItem: (key: string, value: string) => storage.set(key, value) });
    expect(readArrivalPreferences()).toEqual({ enabled: false, start: '', end: '' });
    const overnight = { enabled: true, start: '22:00', end: '07:00' };
    expect(saveArrivalPreferences(overnight)).toBe(true);
    expect(readArrivalPreferences()).toEqual(overnight);
    const local = (h: number, m = 0) => new Date(2026, 11, 10, h, m);
    expect(inQuietHours(overnight, local(22))).toBe(true);
    expect(inQuietHours(overnight, local(0))).toBe(true);
    expect(inQuietHours(overnight, local(7))).toBe(false);
    expect(inQuietHours({ ...overnight, start: '05:00' }, local(6, 59))).toBe(true);
    expect(inQuietHours({ ...overnight, start: overnight.end }, local(7))).toBe(false);
    expect(inQuietHours({ ...overnight, end: '' }, local(0))).toBe(false);
});
