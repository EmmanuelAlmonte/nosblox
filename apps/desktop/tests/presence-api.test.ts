import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { presenceErrorMessage } from '../src/api/socialErrors';
import type { ContactPresence, PresenceSetResult, PresenceView } from '../src/api/types';

afterEach(() => vi.unstubAllGlobals());
describe('presence IPC contract', () => {
    it('uses exactly the two typed commands and accepts no activity from the webview', async () => {
        const result: PresenceView = { enabled: true, shared: [{ pubkey: 'a'.repeat(64), npub: 'npub1example' }], contacts: [], live: true, settingsError: null };
        const changed: PresenceSetResult = { presence: result, offlineUndelivered: [], statusError: null };
        const invoke = vi.fn().mockResolvedValueOnce(result).mockResolvedValueOnce(changed);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi();
        expect(await api.getPresence()).toEqual(result);
        expect(await api.setPresence(true, ['a'.repeat(64)])).toEqual(changed);
        expect(invoke.mock.calls).toEqual([['presence_get', undefined], ['presence_set', { enabled: true, shared: ['a'.repeat(64)] }]]);
        expect(Object.keys(invoke.mock.calls[1]![1])).toEqual(['enabled', 'shared']);
    });
    it('maps rejected offline deliveries without losing the changed settings', async () => {
        const result: PresenceSetResult = {
            presence: { enabled: false, shared: [], contacts: [], live: false, settingsError: null },
            offlineUndelivered: [{ pubkey: 'a'.repeat(64), npub: 'npub1examplealex' }], statusError: null,
        };
        const invoke = vi.fn().mockResolvedValue(result);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        expect(await new TauriApi().setPresence(false, [])).toEqual({
            presence: { enabled: false, shared: [], contacts: [], live: false, settingsError: null },
            offlineUndelivered: [{ pubkey: 'a'.repeat(64), npub: 'npub1examplealex' }], statusError: null,
        });
        expect(invoke).toHaveBeenCalledExactlyOnceWith('presence_set', { enabled: false, shared: [] });
    });
    it('maps settings, delivery and identity failures to plain explanations', () => {
        expect(presenceErrorMessage('PRESENCE_SETTINGS: corrupt')).toContain('Online status is off');
        expect(presenceErrorMessage('PRESENCE_DELIVERY: failed')).toContain('could not reach every chosen friend');
        expect(presenceErrorMessage('IDENTITY_REMOTE: detail')).toContain('cannot encrypt it yet');
        expect(presenceErrorMessage('SIGNAL_NOT_CONTACT: detail')).toBe('Choose people on your current friends list.');
        expect(presenceErrorMessage('SIGNAL_INVALID: detail')).toBe('Choose at most 64 friends.');
    });
    it('returns all real presence fields alongside a settings save error', async () => {
        const contacts: ContactPresence[] = [{ npub: 'npub1friend', state: 'playing', packageId: 'skycraft', packageTitle: 'SkyCraft', sentAt: 1000, expiresAt: 1600 }];
        const actual: PresenceView = { enabled: true, shared: [{ pubkey: 'c'.repeat(64), npub: 'npub1charlie' }], contacts, live: true, settingsError: 'IO: save failed' };
        const invoke = vi.fn().mockResolvedValue(actual);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        expect(await new TauriApi().getPresence()).toEqual(actual);
        expect(invoke).toHaveBeenCalledExactlyOnceWith('presence_get', undefined);
    });
});

describe('mock presence consent and memory', () => {
    it('defaults off with nobody picked, allows receive-only and simulates fresh contacts', async () => {
        const api = new MockApi(0, { now: () => 1000 });
        expect(await api.getPresence()).toEqual({ enabled: false, shared: [], contacts: [], live: false, relays: [], settingsError: null });
        const { presence: receiveOnly } = await api.setPresence(true, []);
        expect(receiveOnly.enabled).toBe(true); expect(receiveOnly.live).toBe(true);
        expect(receiveOnly.shared).toEqual([]); expect(api.presenceMessages).toEqual([]);
        expect(receiveOnly.contacts.map(contact => contact.state)).toEqual(['playing', 'playing', 'online', 'offline']);
    });
    it('sends only to picked friends; unpick and disable each send offline once', async () => {
        const api = new MockApi(0);
        const [a, b] = (await api.getSocial())!.contacts;
        await api.setPresence(true, [a!.pubkey, b!.pubkey]);
        expect(api.presenceMessages.map(message => [message.recipient, message.state])).toEqual([[a!.pubkey, 'online'], [b!.pubkey, 'online']]);
        await api.setPresence(true, [b!.pubkey]);
        expect(api.presenceMessages.slice(2).map(message => [message.recipient, message.state])).toEqual([[a!.pubkey, 'offline'], [b!.pubkey, 'online']]);
        await api.setPresence(false, [b!.pubkey]);
        await api.setPresence(false, [b!.pubkey]);
        expect(api.presenceMessages.filter(message => message.state === 'offline').map(message => message.recipient)).toEqual([a!.pubkey, b!.pubkey]);
        api.refreshPresence();
        expect(api.presenceMessages).toHaveLength(5);
        expect((await api.getPresence()).contacts).toEqual([]);
    });
    it('unfollow unpicks and sends offline once; removal clears consent for the next identity', async () => {
        const api = new MockApi(0); const friend = (await api.getSocial())!.contacts[0]!;
        await api.setPresence(true, [friend.pubkey]);
        await api.unfollow(friend.pubkey); await api.unfollow(friend.pubkey);
        expect((await api.getPresence()).shared).toEqual([]);
        expect(api.presenceMessages.filter(message => message.state === 'offline')).toHaveLength(1);
        const other = (await api.getSocial())!.contacts[0]!;
        await api.setPresence(true, [other.pubkey]); await api.removeIdentity(true);
        expect(api.presenceMessages.filter(message => message.state === 'offline')).toHaveLength(2);
        await api.createIdentity(); expect(await api.getPresence()).toEqual({ enabled: false, shared: [], contacts: [], live: false, relays: [], settingsError: null });
    });
    it('validates the whole selection before changing settings or sending anything', async () => {
        const api = new MockApi(0);
        const keys = Array.from({ length: 65 }, (_, i) => (i + 100).toString(16).padStart(64, '0'));
        for (const key of keys) await api.follow(key);
        await expect(api.setPresence(true, keys)).rejects.toThrow('SIGNAL_INVALID:');
        await expect(api.setPresence(true, [keys[0]!, 'f'.repeat(64)])).rejects.toThrow('SIGNAL_NOT_CONTACT:');
        await expect(api.setPresence(true, ['npub1example'])).rejects.toThrow('INVALID_KEY:');
        expect(api.presenceMessages).toEqual([]); expect((await api.getPresence()).enabled).toBe(false);
        expect((await api.setPresence(true, keys.slice(0, 64))).presence.shared).toHaveLength(64);
    });
    it.each(['remote', 'read-only'] as const)('%s can get empty presence but cannot enable', async kind => {
        const api = new MockApi(0); await api.removeIdentity(true);
        if (kind === 'remote') await api.connectRemoteSigner('bunker://example'); else await api.watchIdentity('a'.repeat(64));
        expect((await api.getPresence()).contacts).toEqual([]);
        await expect(api.setPresence(true, [])).rejects.toThrow(kind === 'remote' ? 'IDENTITY_REMOTE:' : 'IDENTITY_READ_ONLY:');
        expect((await api.getPresence()).enabled).toBe(false); expect(api.presenceMessages).toEqual([]);
    });
    it('expires received status, prefers offline on a tie, and exposes only public fields', async () => {
        let now = 1000; const api = new MockApi(0, { now: () => now });
        await api.setPresence(true, []); const friend = (await api.getSocial())!.contacts[0]!;
        const status: ContactPresence = { npub: friend.npub, state: 'away', packageId: null, packageTitle: null, sentAt: 1001, expiresAt: 1200 };
        api.simulatePresence({ ...status, secret: 'synthetic-forbidden-field' } as ContactPresence);
        let view = await api.getPresence(); expect(view.contacts[0]!.state).toBe('away');
        expect(Object.keys(view)).toEqual(['enabled', 'live', 'relays', 'settingsError', 'shared', 'contacts']);
        expect(Object.keys(view.contacts[0]!)).toEqual(['npub', 'state', 'packageId', 'packageTitle', 'sentAt', 'expiresAt']);
        api.simulatePresence({ ...status, state: 'offline' }); api.simulatePresence(status);
        expect((await api.getPresence()).contacts[0]!.state).toBe('offline');
        now = 1200; view = await api.getPresence(); expect(view.contacts[0]!.state).toBe('unknown');
        expect(view.contacts[0]!.packageTitle).toBeNull();
    });
    it('refreshes only while enabled and uses simulated supervised package state for playing', async () => {
        const api = new MockApi(0); const friend = (await api.getSocial())!.contacts[0]!;
        await api.setPresence(true, [friend.pubkey]);
        api.setScenario('playing', 'normal'); api.refreshPresence();
        expect(api.presenceMessages.at(-1)).toEqual({ recipient: friend.pubkey, state: 'playing', packageId: 'skycraft', packageTitle: 'SkyCraft' });
        await api.setPresence(false, []); const count = api.presenceMessages.length;
        api.refreshPresence(); expect(api.presenceMessages).toHaveLength(count);
    });
    it('keeps unexpired incoming presence across off/on and ignores traffic while off', async () => {
        let now = 1000; const api = new MockApi(0, { now: () => now });
        await api.setPresence(true, []); const friend = (await api.getSocial())!.contacts[0]!;
        const retained: ContactPresence = { npub: friend.npub, state: 'away', packageId: null, packageTitle: null, sentAt: 1001, expiresAt: 1300 };
        api.simulatePresence(retained);
        await api.setPresence(false, []); expect((await api.getPresence()).contacts).toEqual([]);
        now = 1100;
        api.simulatePresence({ ...retained, state: 'playing', sentAt: 1100 });
        expect((await api.setPresence(true, [])).presence.contacts[0]).toEqual(retained);
        await api.setPresence(false, []); now = 1300;
        const expired = (await api.setPresence(true, [])).presence.contacts.find(contact => contact.npub === friend.npub)!;
        expect(expired).toEqual({ npub: friend.npub, state: 'unknown', packageId: null, packageTitle: null, sentAt: 0, expiresAt: 0 });
    });
});
