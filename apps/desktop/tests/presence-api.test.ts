import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { presenceErrorMessage, presenceSettingsErrorMessage } from '../src/api/socialErrors';
import type { ContactPresence, PresenceSetResult, PresenceView } from '../src/api/types';

afterEach(() => vi.unstubAllGlobals());
const online: PresenceView = { appearOffline: false, contacts: [], live: true, settingsError: null };
describe('presence IPC contract (D6: friends automatically, one Appear offline)', () => {
    it('uses exactly the two typed commands and sends only the one global choice', async () => {
        const changed: PresenceSetResult = { presence: { ...online, appearOffline: true }, offlineUndelivered: [], statusError: null };
        const invoke = vi.fn().mockResolvedValueOnce(online).mockResolvedValueOnce(changed);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi();
        expect(await api.getPresence()).toEqual(online);
        expect(await api.setPresence(true)).toEqual(changed);
        expect(invoke.mock.calls).toEqual([['presence_get', undefined], ['presence_set', { appearOffline: true }]]);
        expect(Object.keys(invoke.mock.calls[1]![1])).toEqual(['appearOffline']);
    });
    it('maps rejected offline deliveries without losing the changed setting', async () => {
        const result: PresenceSetResult = {
            presence: { ...online, appearOffline: true },
            offlineUndelivered: [{ pubkey: 'a'.repeat(64), npub: 'npub1examplealex' }], statusError: null,
        };
        const invoke = vi.fn().mockResolvedValue(result);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        expect(await new TauriApi().setPresence(true)).toEqual(result);
        expect(invoke).toHaveBeenCalledExactlyOnceWith('presence_set', { appearOffline: true });
    });
    it('maps settings, delivery and identity failures to plain explanations', () => {
        expect(presenceErrorMessage('PRESENCE_SETTINGS: corrupt')).toContain('appear offline');
        expect(presenceErrorMessage('PRESENCE_DELIVERY: failed')).toContain('could not reach every friend');
        expect(presenceErrorMessage('IDENTITY_REMOTE: detail')).toContain('cannot encrypt it yet');
        expect(presenceSettingsErrorMessage('IO: x')).toBe('Your online status choice could not be saved. It applies until nosblox restarts.');
    });
    it('returns all real presence fields alongside a settings save error', async () => {
        const contacts: ContactPresence[] = [{ npub: 'npub1friend', state: 'online', packageId: null, packageTitle: null, sentAt: 1000, expiresAt: 1180 }];
        const actual: PresenceView = { appearOffline: true, contacts, live: true, settingsError: 'IO: save failed' };
        const invoke = vi.fn().mockResolvedValue(actual);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        expect(await new TauriApi().getPresence()).toEqual(actual);
        expect(invoke).toHaveBeenCalledExactlyOnceWith('presence_get', undefined);
    });
});

describe('mock friends and presence', () => {
    it('friends are mutual follows; one-way follows and followers are listed apart', async () => {
        const social = (await new MockApi(0).getSocial())!;
        expect(social.contacts.filter(contact => contact.followsMe).map(contact => contact.profile?.displayName)).toEqual(['Alex', 'Casey', 'Sam']);
        expect(social.contacts.filter(contact => !contact.followsMe).map(contact => contact.profile?.displayName)).toEqual(['Riley']);
        expect(social.followers.map(contact => contact.profile?.displayName)).toEqual(['Jordan']);
    });
    it('is online by default: status reaches every friend and nobody else, and friends are received', async () => {
        const api = new MockApi(0, { now: () => 1000 });
        const social = (await api.getSocial())!;
        expect((await api.getPresence()).appearOffline).toBe(false);
        api.refreshPresence();
        const friends = social.contacts.filter(contact => contact.followsMe).map(contact => contact.pubkey).sort();
        expect(api.presenceMessages).toEqual(friends.map(recipient => ({ recipient, state: 'online' })));
        const view = await api.getPresence();
        expect(view.contacts.map(contact => contact.state)).toEqual(['online', 'online', 'online']);
        expect(Object.keys(view)).toEqual(['appearOffline', 'live', 'relays', 'settingsError', 'contacts']);
    });
    it('Appear offline sends Offline once, then nothing, and still receives friends', async () => {
        const api = new MockApi(0, { now: () => 1000 });
        api.refreshPresence(); const sent = api.presenceMessages.length;
        const { presence } = await api.setPresence(true);
        expect(presence.appearOffline).toBe(true);
        expect(api.presenceMessages.slice(sent).map(message => message.state)).toEqual(['offline', 'offline', 'offline']);
        await api.setPresence(true); api.refreshPresence();
        expect(api.presenceMessages).toHaveLength(sent + 3);
        expect((await api.getPresence()).contacts.some(contact => contact.state === 'online')).toBe(true);
        await api.setPresence(false);
        expect(api.presenceMessages.slice(sent + 3).map(message => message.state)).toEqual(['online', 'online', 'online']);
    });
    it('Add back makes a friend at once; unfollowing a friend sends Offline once and returns them to Add back', async () => {
        const api = new MockApi(0);
        const jordan = (await api.getSocial())!.followers[0]!;
        const added = (await api.follow(jordan.pubkey)).snapshot;
        expect(added.followers).toEqual([]);
        expect(added.contacts.find(contact => contact.pubkey === jordan.pubkey)?.followsMe).toBe(true);
        expect(api.presenceMessages.at(-1)).toEqual({ recipient: jordan.pubkey, state: 'online' });
        const removed = (await api.unfollow(jordan.pubkey)).snapshot;
        expect(api.presenceMessages.at(-1)).toEqual({ recipient: jordan.pubkey, state: 'offline' });
        expect(removed.followers.map(contact => contact.pubkey)).toEqual([jordan.pubkey]);
        // A one-way follow never gets a status.
        const riley = removed.contacts.find(contact => !contact.followsMe)!;
        const before = api.presenceMessages.length;
        await api.unfollow(riley.pubkey); api.refreshPresence();
        expect(api.presenceMessages.slice(before).some(message => message.recipient === riley.pubkey)).toBe(false);
    });
    it('removing the identity sends Offline and resets Appear offline for the next identity', async () => {
        const api = new MockApi(0);
        await api.setPresence(true); await api.removeIdentity(true);
        expect(api.presenceMessages.filter(message => message.state === 'offline')).toHaveLength(3);
        await api.createIdentity();
        expect(await api.getPresence()).toEqual({ appearOffline: false, contacts: [], live: true, relays: expect.any(Array), settingsError: null });
    });
    it.each(['remote', 'read-only'] as const)('%s gets an empty view and sends nothing', async kind => {
        const api = new MockApi(0); await api.removeIdentity(true);
        if (kind === 'remote') await api.connectRemoteSigner('bunker://example'); else await api.watchIdentity('a'.repeat(64));
        expect((await api.getPresence()).contacts).toEqual([]);
        const before = api.presenceMessages.length;
        await api.setPresence(true); await api.setPresence(false);
        expect(api.presenceMessages).toHaveLength(before);
    });
    it('expires received status, prefers offline on a tie, and ignores non-friends', async () => {
        let now = 1000; const api = new MockApi(0, { now: () => now });
        const social = (await api.getSocial())!;
        const friend = social.contacts[0]!; const riley = social.contacts.find(contact => !contact.followsMe)!;
        const status: ContactPresence = { npub: friend.npub, state: 'online', packageId: null, packageTitle: null, sentAt: 1001, expiresAt: 1180 };
        api.simulatePresence({ ...status, secret: 'synthetic-forbidden-field' } as ContactPresence);
        let view = await api.getPresence(); expect(view.contacts[0]!.state).toBe('online');
        expect(Object.keys(view.contacts[0]!)).toEqual(['npub', 'state', 'packageId', 'packageTitle', 'sentAt', 'expiresAt']);
        api.simulatePresence({ ...status, state: 'offline' }); api.simulatePresence(status);
        expect((await api.getPresence()).contacts[0]!.state).toBe('offline');
        api.simulatePresence({ ...status, npub: riley.npub });
        expect((await api.getPresence()).contacts.some(contact => contact.npub === riley.npub)).toBe(false);
        now = 1180; view = await api.getPresence();
        expect(view.contacts[0]).toMatchObject({ state: 'unknown', sentAt: status.sentAt, expiresAt: status.expiresAt });
    });
});
