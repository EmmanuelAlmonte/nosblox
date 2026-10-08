import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { socialErrorCode, socialErrorMessage } from '../src/api/socialErrors';

afterEach(() => vi.unstubAllGlobals());
describe('remote signer Tauri contract', () => {
    it('connects and opens with the exact command names and arguments', async () => {
        const identity = { kind: 'remote', pubkey: 'example-owner', npub: 'npub1example' };
        const invoke = vi.fn(async (command: string) => command === 'identity_connect_remote' ? identity : null);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi();
        expect(await api.connectRemoteSigner('bunker://example')).toEqual(identity);
        expect(await api.openSignerAuthUrl('https://signer.example.test/approve')).toBeUndefined();
        expect(invoke.mock.calls).toEqual([
            ['identity_connect_remote', { uri: 'bunker://example' }],
            ['signer_open_auth_url', { url: 'https://signer.example.test/approve' }],
        ]);
    });
    it('ignores malformed and insecure events, forwards valid payloads, and unlistens', async () => {
        let receive: (event: { payload: unknown }) => void = () => {};
        const unlisten = vi.fn();
        const listen = vi.fn(async (_event: string, handler: typeof receive) => { receive = handler; return unlisten; });
        vi.stubGlobal('window', { __TAURI__: { event: { listen } } });
        const handler = vi.fn();
        const stop = await new TauriApi().onSignerAuthUrl(handler);
        expect(listen).toHaveBeenCalledWith('social://auth-url', expect.any(Function));
        for (const payload of [null, undefined, 'https://example.test', [], {}, { host: 'example.test' }, { url: 'https://example.test' },
            { host: 1, url: 'https://example.test' }, { host: 'example.test', url: 1 },
            { host: 'example.test', url: 'http://example.test' }, { host: 'example.test', url: 'javascript:example' },
            { host: 'example.test', url: 'file:///example' }, { host: 'example.test', url: 'https://' },
            { host: 'example.test', url: 'https://?approve' }, { host: 'example.test', url: 'https://[invalid]' }]) receive({ payload });
        expect(handler).not.toHaveBeenCalled();
        const request = { host: 'example.test', url: 'https://example.test/approve' };
        receive({ payload: request });
        expect(handler).toHaveBeenCalledExactlyOnceWith(request);
        stop(); stop(); expect(unlisten).toHaveBeenCalledOnce();
    });
    it('supports missing event APIs without a listener', async () => {
        vi.stubGlobal('window', {});
        const stop = await new TauriApi().onSignerAuthUrl(vi.fn());
        expect(stop()).toBeUndefined();
    });
});
describe('remote signer preview', () => {
    it('connects in memory, emits fixed approval text, signs changes and refuses backup', async () => {
        const api = new MockApi(0); await api.removeIdentity(true);
        const handler = vi.fn(); const stop = await api.onSignerAuthUrl(handler);
        const identity = await api.connectRemoteSigner('bunker://example');
        expect(identity.kind).toBe('remote'); expect(await api.getIdentity()).toEqual(identity);
        expect(handler).toHaveBeenCalledExactlyOnceWith({ host: 'signer.example.test', url: 'https://signer.example.test/approve' });
        await expect(api.openSignerAuthUrl('https://signer.example.test/approve')).resolves.toBeUndefined();
        await expect(api.openSignerAuthUrl('https://other.example.test')).rejects.toThrow('INTERNAL:');
        await expect(api.exportIdentityBackup('example-password')).rejects.toThrow('IDENTITY_REMOTE:');
        expect((await api.follow('npub1examplefriend')).snapshot.contacts).toHaveLength(1);
        expect((await api.unfollow('npub1examplefriend')).snapshot.contacts).toHaveLength(0);
        expect((await api.updateProfile({ name: 'Example' })).snapshot.ownProfile?.name).toBe('Example');
        const relays = [{ url: 'wss://example.test', read: true, write: true }];
        expect(await api.setRelays(relays)).toMatchObject({ acceptedBy: ['wss://example.test'], snapshot: { relayListPublished: true } });
        stop(); await api.removeIdentity(true);
        await expect(api.openSignerAuthUrl('https://signer.example.test/approve')).rejects.toThrow('INTERNAL:');
        await api.connectRemoteSigner('bunker://another-example'); expect(handler).toHaveBeenCalledOnce();
    });
    it('refuses invalid connection strings and an existing identity', async () => {
        const api = new MockApi(0);
        await expect(api.connectRemoteSigner('bunker://example')).rejects.toThrow('IDENTITY_EXISTS:');
        await api.removeIdentity(true);
        await expect(api.connectRemoteSigner('invalid-example')).rejects.toThrow('INVALID_SIGNER_URI:');
        expect(await api.getIdentity()).toBeNull();
    });
});
describe('remote signer error messages', () => {
    it.each([
        ['INVALID_SIGNER_URI', 'Paste the bunker:// connection string from your signer app.'],
        ['REMOTE_SIGNER_UNREACHABLE', "Your signer app didn't answer in time. Check it is open and online, then try again."],
        ['REMOTE_SIGNER_REJECTED', 'Your signer app refused the request, so nothing was changed.'],
        ['REMOTE_SIGNER_MISMATCH', 'Your signer app answered with a different key. Remove this identity and connect again.'],
        ['IDENTITY_REMOTE', 'Your key lives in your signer app. Back it up there.'],
    ])('%s has the fixed player-facing message', (code, message) => {
        expect(socialErrorCode(`${code}: detail`)).toBe(code);
        expect(socialErrorMessage(new Error(`${code}: detail`))).toBe(message);
    });
});
