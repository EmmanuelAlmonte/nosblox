import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { socialErrorCode, socialErrorMessage } from '../src/api/socialErrors';
import type { Contact, SocialApi, SocialSnapshot } from '../src/api/types';

const identity = { kind: 'local', pubkey: 'owner', npub: 'npub1abcdexamplewxyz' } as const;
const emptyProfile = { name: null, displayName: null, about: null, nip05: null };
const snapshot: SocialSnapshot = { owner: 'owner', ownProfile: null, contacts: [], followers: [], relays: [], syncedAt: null, relayListPublished: false, privateOnly: false };
function setup(data: Record<string, unknown> = {}) {
    const invoke = vi.fn(async (command: string) => data[command]);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    return { api: new TauriApi(), invoke };
}
afterEach(() => vi.unstubAllGlobals());
describe('social command contract', () => {
    it('maps rejected offline unfollow deliveries and preserves every publish field', async () => {
        const report = { snapshot, acceptedBy: ['wss://accepted.test'], rejectedBy: [{ url: 'wss://rejected.test', error: 'fixture rejection' }],
            offlineUndelivered: [{ pubkey: 'b'.repeat(64), npub: 'npub1bob' }] };
        const { api, invoke } = setup({ social_unfollow: report });
        expect(await api.unfollow('b'.repeat(64))).toEqual(report);
        expect(invoke).toHaveBeenCalledExactlyOnceWith('social_unfollow', { pubkey: 'b'.repeat(64) });
    });
    it('preserves private and plaintext flags in both directions over IPC', async () => {
        const relays = [{ url: 'ws://192.168.1.1', read: true, write: true, private: true, plaintextConfirmed: true }];
        const report = { snapshot: { ...snapshot, relays }, acceptedBy: [], rejectedBy: [] };
        const { api, invoke } = setup({ social_relays_set: report, social_get: report.snapshot });
        expect(await api.setRelays(relays)).toEqual(report);
        expect(invoke).toHaveBeenCalledWith('social_relays_set', { relays });
        expect((await api.getSocial())?.relays).toEqual(relays);
    });
    const relays = [{ url: 'wss://example.test', read: true, write: false }];
    const cases: [keyof SocialApi, unknown[], string, Record<string, unknown> | undefined][] = [
        ['getIdentity', [], 'identity_get', undefined], ['createIdentity', [], 'identity_create', undefined],
        ['importIdentity', ['nsec1example'], 'identity_import', { secret: 'nsec1example' }],
        ['importEncryptedIdentity', ['ncryptsec1example', 'example-password'], 'identity_import_encrypted', { ncryptsec: 'ncryptsec1example', password: 'example-password' }],
        ['watchIdentity', ['npub1example'], 'identity_watch', { publicKey: 'npub1example' }],
        ['exportIdentityBackup', ['example-password'], 'identity_export_backup', { password: 'example-password' }],
        ['removeIdentity', [true], 'identity_remove', { confirmed: true }],
        ['getSocial', [], 'social_get', undefined], ['syncSocial', [], 'social_sync', undefined],
        ['follow', ['npub1example', 'Friend'], 'social_follow', { target: 'npub1example', petname: 'Friend' }],
        ['follow', ['nprofile1example'], 'social_follow', { target: 'nprofile1example', petname: undefined }],
        ['unfollow', ['pubkey'], 'social_unfollow', { pubkey: 'pubkey' }],
        ['updateProfile', [{ name: '', about: 'Hello' }], 'social_profile_update', { edit: { name: '', about: 'Hello' } }],
        ['setRelays', [relays], 'social_relays_set', { relays }],
    ];
    it.each(cases)('%s invokes %s with exact keys', async (method, args, command, expected) => {
        const { api, invoke } = setup({ [command]: 'result' });
        const result = await (api[method] as (...args: unknown[]) => Promise<unknown>).apply(api, args);
        expect(invoke.mock.calls).toEqual([[command, expected]]);
        expect(result).toBe('result');
    });
    it('passes false removal consent through to the backend', async () => {
        const { api, invoke } = setup(); await api.removeIdentity(false);
        expect(invoke).toHaveBeenCalledWith('identity_remove', { confirmed: false });
    });
    it.each([
        [{ ...emptyProfile, name: 'Name', displayName: 'Display' }, 'Display', 'D'],
        [{ ...emptyProfile, name: 'Name' }, 'Name', 'N'],
        [null, 'npub1abcd…wxyz', 'N'],
    ])('maps own profile with fallback', async (ownProfile, displayName, avatarInitial) => {
        const { api, invoke } = setup({ identity_get: identity, social_get: { ...snapshot, ownProfile } });
        expect(await api.getProfile()).toEqual({ displayName, avatarInitial, npub: identity.npub });
        expect(invoke.mock.calls).toEqual([['identity_get', undefined], ['social_get', undefined]]);
    });
    it('maps friends without inventing presence, with every name fallback', async () => {
        const contacts: Contact[] = [
            { pubkey: 'a', npub: identity.npub, petname: 'Nick', relayHint: null, profile: { ...emptyProfile, displayName: 'Display', name: 'Name' }, followsMe: true },
            { pubkey: 'b', npub: identity.npub, petname: 'Nick', relayHint: null, profile: { ...emptyProfile, name: 'Name' }, followsMe: true },
            { pubkey: 'c', npub: identity.npub, petname: 'Nick', relayHint: null, profile: null, followsMe: true },
            { pubkey: 'd', npub: identity.npub, petname: null, relayHint: null, profile: null, followsMe: true },
        ];
        const { api } = setup({ social_get: { ...snapshot, contacts } });
        expect(await api.listFriends()).toEqual(contacts.map((c, i) => ({ id: c.pubkey, npub: c.npub, name: ['Display', 'Name', 'Nick', 'npub1abcd…wxyz'][i], presence: 'unknown', activity: '' })));
    });
    it('handles no identity and no cached profile', async () => {
        const { api } = setup({ identity_get: null, social_get: null });
        expect(await api.getProfile()).toEqual({ displayName: 'No identity', avatarInitial: '?', npub: '' });
        expect(await api.listFriends()).toEqual([]);
        const other = setup({ identity_get: identity, social_get: null });
        expect((await other.api.getProfile()).displayName).toBe('npub1abcd…wxyz');
    });
});
describe('player-facing errors', () => {
    it.each([
        ['FOLLOWS_UNKNOWN', "Couldn't confirm your current friends list with any relay, so nothing was changed. Try again."],
        ['PUBLISH_FAILED', 'No relay accepted the change, so nothing was changed.'],
        ['PRIVATE_RELAY_MENTIONED', 'This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public.'],
        ['RELAY_UNREACHABLE', "Couldn't reach any relay."], ['INVALID_KEY', "That key isn't valid."],
        ['RELAY_RATE_LIMITED', 'Your relay is busy right now; nosblox will retry.'],
        ['RELAY_RESTRICTED', "Your relay doesn't accept this account yet. Ask the relay's owner to add your key."],
        ['INVALID_PASSWORD', 'Wrong password, or the password is too short (8 characters minimum).'],
        ['IDENTITY_READ_ONLY', "This identity is watch-only, so it can't make changes."],
        ['IDENTITY_CORRUPT', "Your saved identity can't be read. Remove it and import your backup."],
        ['KEYCHAIN_UNAVAILABLE', 'macOS kept your key locked. Your identity is still saved. Allow nosblox when the keychain asks, then try again.'],
        ['SELF_FOLLOW', "That's your own key."],
    ])('%s has plain English text', (code, message) => {
        expect(socialErrorCode(`${code}: detail`)).toBe(code);
        expect(socialErrorMessage(new Error(`${code}: detail`))).toBe(message);
    });
    it('handles unknown codes, plain messages and non-string errors', () => {
        expect(socialErrorCode('FUTURE_CODE: Try later.')).toBeNull();
        expect(socialErrorMessage('FUTURE_CODE: Try later.')).toBe('Try later.');
        expect(socialErrorCode({ message: 'INVALID_KEY: detail' })).toBeNull();
        expect(socialErrorMessage(null)).toBe('The action could not finish. Try again.');
        expect(socialErrorMessage({})).toBe('The action could not finish. Try again.');
        expect(socialErrorMessage('Try later.')).toBe('Try later.');
    });
});
describe('in-memory social preview', () => {
    it('uses private relays for sync and leaves an all-private save unpublished', async () => {
        const api = new MockApi(0);
        const defaults = (await api.getSocial())!.relays;
        expect(defaults.every(r => r.url.startsWith('wss://'))).toBe(true);
        const relay = { url: 'ws://192.168.1.1', read: true, write: true, private: true, plaintextConfirmed: true };
        for (const flags of [{ private: false, plaintextConfirmed: false }, { private: true, plaintextConfirmed: false }, { private: false, plaintextConfirmed: true }]) {
            await expect(api.setRelays([{ ...relay, ...flags }])).rejects.toThrow('INVALID_RELAY_URL:');
        }
        const report = await api.setRelays([relay]);
        expect(report.acceptedBy).toEqual([]); expect(report.rejectedBy).toEqual([]);
        expect(report.snapshot.relayListPublished).toBe(false);
        expect(report.snapshot.privateOnly).toBe(true);
        expect(report.snapshot.relays).toEqual([relay]);
        expect(report.snapshot.relays.at(-1)).toEqual(relay);
        expect((await api.syncSocial()).answered).toEqual([relay.url]);
        const publicRelay = { url: 'wss://public.test', read: true, write: true };
        const mixed = await api.setRelays([relay, publicRelay]);
        expect(mixed.snapshot.relays).toEqual([publicRelay, relay]);
        expect(mixed.snapshot.relayListPublished).toBe(true);
        expect(mixed.snapshot.privateOnly).toBe(false);
        expect((await api.setRelays([relay])).acceptedBy).toEqual([]);
        expect((await api.getSocial())?.relays).toEqual([relay]);
        await expect(api.setRelays([{ ...publicRelay, write: false }, relay])).rejects.toThrow('INVALID_RELAY_LIST:');
        await expect(api.setRelays([{ ...publicRelay, read: false }, relay])).rejects.toThrow('INVALID_RELAY_LIST:');
    });
    it('merges duplicate flags and keeps private secure relays local for watch identities', async () => {
        const api = new MockApi(0); await api.removeIdentity(true); await api.watchIdentity('npub1example');
        const report = await api.setRelays([
            { url: 'wss://EXAMPLE.test/', read: true, write: false },
            { url: 'wss://example.test', read: false, write: true, private: true },
        ]);
        expect(report.acceptedBy).toEqual([]);
        expect(report.snapshot.relayListPublished).toBe(false);
        expect(report.snapshot.relays.at(-1)).toMatchObject({ url: 'wss://example.test', read: true, write: true, private: true });
    });
    it('starts with local identity and friend fixtures as contacts', async () => {
        const api = new MockApi(0);
        expect(await api.getIdentity()).toMatchObject({ kind: 'local', npub: expect.stringMatching(/^npub1/) });
        expect((await api.getSocial())?.contacts.map(c => c.profile?.displayName)).toEqual(['Alex', 'Casey', 'Sam', 'Riley']);
        const read = await api.getSocial(); read!.contacts.length = 0;
        expect((await api.getSocial())?.contacts).toHaveLength(4);
    });
    it('creates, imports, restores, watches and removes only with confirmation', async () => {
        const api = new MockApi(0);
        await expect(api.createIdentity()).rejects.toThrow('IDENTITY_EXISTS:');
        await expect(api.removeIdentity(false)).rejects.toThrow('Confirm removal');
        await api.removeIdentity(true);
        expect(await api.getIdentity()).toBeNull(); expect(await api.getSocial()).toBeNull();
        const created = await api.createIdentity();
        const backup = await api.exportIdentityBackup('example-password');
        expect(backup).toBe('ncryptsec1examplebackuponlynotarealkey');
        await api.removeIdentity(true); expect(await api.importIdentity('nsec1example')).toEqual(created);
        await api.removeIdentity(true); expect(await api.importIdentity('a'.repeat(64))).toEqual(created);
        await api.removeIdentity(true); expect(await api.importEncryptedIdentity(backup, 'example-password')).toEqual(created);
        await api.removeIdentity(true); expect(await api.watchIdentity('npub1example')).toMatchObject({ kind: 'read-only', npub: 'npub1example' });
        await expect(api.follow('npub1friend')).rejects.toThrow('IDENTITY_READ_ONLY:');
        await expect(api.exportIdentityBackup('example-password')).rejects.toThrow('IDENTITY_READ_ONLY:');
    });
    it('validates passwords and keys without reflecting secrets in errors', async () => {
        const api = new MockApi(0);
        await expect(api.exportIdentityBackup('short')).rejects.toThrow('INVALID_PASSWORD:');
        await expect(api.exportIdentityBackup('abcdefgh')).resolves.toMatch(/^ncryptsec1/);
        await api.removeIdentity(true);
        await expect(api.importIdentity('invalid-example-secret')).rejects.toThrow('INVALID_KEY: That key is invalid.');
        await expect(api.watchIdentity('bad')).rejects.toThrow('INVALID_KEY:');
        await expect(api.importEncryptedIdentity('ncryptsec1example', 'short')).rejects.toThrow('INVALID_PASSWORD:');
        await expect(api.importEncryptedIdentity('bad', 'abcdefgh')).rejects.toThrow('INVALID_KEY:');
    });
    it('follows and unfollows, preserves nicknames, syncs and edits profiles', async () => {
        const api = new MockApi(0); const own = await api.getIdentity();
        await expect(api.follow(own!.npub)).rejects.toThrow('SELF_FOLLOW:');
        await expect(api.follow('bad')).rejects.toThrow('INVALID_KEY:');
        const report = await api.follow('npub1examplefriend', 'Buddy');
        expect(report.snapshot.contacts.at(-1)).toMatchObject({ npub: 'npub1examplefriend', petname: 'Buddy' });
        expect((await api.follow('npub1examplefriend')).acceptedBy).toEqual([]);
        expect((await api.unfollow('npub1examplefriend')).snapshot.contacts).toHaveLength(4);
        expect((await api.syncSocial()).snapshot.syncedAt).toEqual(expect.any(Number));
        await api.updateProfile({ name: 'New', displayName: '' });
        expect(await api.getProfile()).toMatchObject({ displayName: 'New' });
        const relays = [{ url: 'wss://example.test', read: true, write: true }];
        expect((await api.setRelays(relays)).acceptedBy).toEqual(['wss://example.test']);
        await expect(api.setRelays([{ ...relays[0]!, url: 'https://example.test' }])).rejects.toThrow('INVALID_RELAY_URL:');
    });
});
