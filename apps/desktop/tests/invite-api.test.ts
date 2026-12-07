import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { MockInvites } from '../src/api/mockInvites';
import { catalogFixtures, friendFixtures, inviteFixtures } from '../src/api/fixtures';
import { inviteErrorMessage, socialErrorCode, socialErrorMessage } from '../src/api/socialErrors';
import type { InviteApi, InviteLists, InviteSyncReport, Join, ReceivedInvite, SentInvite, HostedInvite } from '../src/api/types';

const friend = 'a'.repeat(64);
const id = '1'.repeat(32);
const pending = '3'.repeat(32);
const accepted = '2'.repeat(32);
const book = inviteFixtures(1000);
const delivery = { messageId: '4'.repeat(32), recipientNpub: 'npub1examplealex', acceptedBy: ['wss://relay.test'], rejectedBy: [], inboxSource: 'private' };
const hosted: SentInvite<HostedInvite> = { invite: book.hosted[0]!, delivery };
const received: SentInvite<ReceivedInvite> = { invite: book.received[0]!, delivery };
const sync: InviteSyncReport = { ...book, summary: { accepted: 1, rejected: { NotContact: 2 }, flowApplied: 1, flowRefused: {}, answered: ['wss://relay.test'], failed: [{ url: 'wss://failed.test', error: 'Timeout' }],
    relays: [{ url: 'wss://relay.test', answered: true, complete: false, eose: true, pages: 2, events: 1, bytes: 800, stoppedBy: 'byteBudget', error: null }], truncated: true } };
function setup(command: string, result: unknown) {
    const invoke = vi.fn(async (name: string) => name === command ? result : undefined);
    vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
    return { api: new TauriApi(), invoke };
}
afterEach(() => vi.unstubAllGlobals());

describe('typed invite IPC contract', () => {
    const address: Join = { kind: 'address', host: '10.0.0.2', port: 25565 };
    const cases: [keyof InviteApi, unknown[], string, Record<string, unknown> | undefined, unknown][] = [
        ['getInvites', [], 'invites_get', undefined, book],
        // Relay budget (2026-11-30): a poll is a background check; the Sync button asks now.
        ['syncInvites', [], 'invites_sync', { manual: false }, sync],
        ['syncInvites', [true], 'invites_sync', { manual: true }, sync],
        ['sendInvite', [friend, 'skycraft', 'Play?'], 'invite_send', { friend, packageId: 'skycraft', note: 'Play?' }, hosted],
        ['sendInvite', [friend, 'skycraft'], 'invite_send', { friend, packageId: 'skycraft', note: undefined }, hosted],
        ['respondInvite', [id, true], 'invite_respond', { inviteId: id, accept: true }, received],
        ['respondInvite', [id, false], 'invite_respond', { inviteId: id, accept: false }, received],
        ['sendJoinDetails', [id, address], 'invite_send_session', { inviteId: id, join: address }, hosted],
        ['sendJoinDetails', [id, { kind: 'game-link', value: 'game.example/join' }], 'invite_send_session', { inviteId: id, join: { kind: 'game-link', value: 'game.example/join' } }, hosted],
        ['revokeInvite', [id], 'invite_revoke', { inviteId: id }, hosted],
        ['markJoined', [id], 'invite_mark_joined', { inviteId: id }, book.received[0]],
        ['joinCandidates', [25565], 'connect_candidates', { port: 25565 }, [address]],
        ['checkJoinAddress', ['10.0.0.2', 25565], 'connect_probe', { host: '10.0.0.2', port: 25565 }, { status: 'reachable', elapsedMs: 42 }],
    ];
    it.each(cases)('%s preserves result and exact IPC keys', async (method, args, command, expectedArgs, expectedResult) => {
        const { api, invoke } = setup(command, expectedResult);
        expect(await (api[method] as (...args: unknown[]) => Promise<unknown>).apply(api, args)).toEqual(expectedResult);
        expect(invoke.mock.calls).toEqual([[command, expectedArgs]]);
    });
    it('copies only Join fields from a JavaScript object with forged package data', async () => {
        const { api, invoke } = setup('invite_send_session', hosted);
        await api.sendJoinDetails(id, { ...address, packageVersion: 'forged', packageSha256: 'b'.repeat(64), sessionId: 'forged' } as Join);
        expect(invoke).toHaveBeenCalledWith('invite_send_session', { inviteId: id, join: address });
    });
    it.each(['SIGNAL_FLOW', 'SIGNAL_NOT_CONTACT', 'SIGNAL_INVALID', 'SIGNAL_STATE_CORRUPT'])('preserves %s from the backend', async code => {
        const { api, invoke } = setup('invite_send', null);
        invoke.mockRejectedValue(`${code}: exact detail`);
        await expect(api.sendInvite(friend, 'skycraft')).rejects.toThrow(`${code}: exact detail`);
    });
    it.each([
        ['SIGNAL_FLOW', 'This invite cannot take that action now. Refresh your invites.'],
        ['SIGNAL_NOT_CONTACT', 'Only people on your current friends list can exchange invites with you.'],
        ['SIGNAL_INVALID', 'Check the invite text or join details. They contain an invalid value.'],
        ['SIGNAL_STATE_CORRUPT', 'Your saved invites cannot be read safely. They have been left unchanged.'],
    ])('maps %s to a plain explanation', (code, message) => {
        expect(socialErrorCode(`${code}: detail`)).toBe(code);
        expect(socialErrorMessage(`${code}: detail`)).toBe(message);
    });
    it('invite results contain no secret or signer fields', () => {
        const serialized = JSON.stringify({ book, hosted, received, sync });
        expect(serialized).not.toMatch(/\b(secret|nsec|ncryptsec|password|protectedSecret|signer|keys|token)\b/i);
        expect(book.hosted[0]).toHaveProperty('invitee', friend);
        expect(book.received[0]).toHaveProperty('hostNpub', 'npub1examplealex');
    });
});

describe('mock invite consent and compatibility', () => {
    const address: Join = { kind: 'address', host: '127.0.0.1', port: 25565 };
    function joinable(now: number, join: Join = address): InviteLists {
        const fixtures = inviteFixtures(now);
        fixtures.received[0]!.state = { state: 'joinable', sessionExpiresAt: now + 43200,
            descriptor: { sessionId: '5'.repeat(32), packageId: 'skycraft', packageVersion: '0.1.2', packageSha256: catalogFixtures[0]!.sha256!, join } };
        return fixtures;
    }
    it('resolves package facts locally and enforces contacts and note limits', async () => {
        const api = new MockApi(0, { now: () => 1000 });
        const sent = await api.sendInvite(friend, 'skycraft', 'Play?');
        expect(sent.invite).toMatchObject({ packageId: 'skycraft', packageVersion: '0.1.2', packageSha256: catalogFixtures[0]!.sha256, state: 'invited', createdAt: 1000, expiresAt: 87400 });
        await expect(api.sendInvite('e'.repeat(64), 'skycraft')).rejects.toThrow('SIGNAL_NOT_CONTACT:');
        await expect(api.sendInvite(friend, 'skycraft', 'x'.repeat(141))).rejects.toThrow('SIGNAL_INVALID:');
        await expect(api.sendInvite(friend, 'skycraft', 'a\nb')).rejects.toThrow('SIGNAL_INVALID:');
        await api.unfollow(friend);
        await expect(api.sendInvite(friend, 'skycraft')).rejects.toThrow('SIGNAL_NOT_CONTACT:');
    });
    it('requires acceptance before sending details and prevents terminal transitions', async () => {
        const api = new MockApi(0);
        await expect(api.sendJoinDetails(id, address)).rejects.toThrow('SIGNAL_FLOW:');
        expect((await api.sendJoinDetails(accepted, address)).invite.state).toBe('sessionSent');
        await expect(api.sendJoinDetails(accepted, address)).rejects.toThrow('SIGNAL_FLOW:');
        expect((await api.revokeInvite(accepted)).invite.state).toBe('revoked');
        await expect(api.sendJoinDetails(accepted, address)).rejects.toThrow('SIGNAL_FLOW:');
        await expect(api.revokeInvite(accepted)).rejects.toThrow('SIGNAL_FLOW:');
        expect((await api.respondInvite(pending, true)).invite.state).toEqual({ state: 'accepted' });
        await expect(api.markJoined(pending)).rejects.toThrow('SIGNAL_FLOW:');
        await expect(api.respondInvite(pending, false)).rejects.toThrow('SIGNAL_FLOW:');
    });
    it('keeps a declined received invite as history and returns detached lists', async () => {
        const api = new MockApi(0);
        expect((await api.respondInvite(pending, false)).invite.state).toEqual({ state: 'declined' });
        expect(await api.listInvites()).toEqual([]);
        const view = await api.getInvites(); view.received.length = 0;
        expect((await api.getInvites()).received).toHaveLength(1);
        await expect(api.respondInvite(pending, true)).rejects.toThrow('SIGNAL_FLOW:');
    });
    it('serializes duplicate responses and session sends', async () => {
        const api = new MockApi(0);
        const responses = await Promise.allSettled([api.respondInvite(pending, true), api.respondInvite(pending, false)]);
        expect(responses.filter(result => result.status === 'fulfilled')).toHaveLength(1);
        expect((await api.getInvites()).received[0]!.state).toEqual({ state: 'accepted' });
        const sessions = await Promise.allSettled([api.sendJoinDetails(accepted, address), api.sendJoinDetails(accepted, address)]);
        expect(sessions.filter(result => result.status === 'fulfilled')).toHaveLength(1);
        expect(sessions.find(result => result.status === 'rejected')).toMatchObject({ reason: { message: expect.stringContaining('SIGNAL_FLOW:') } });
    });
    it('normalizes IPv6 probe hosts while refusing arbitrary addresses and DNS', async () => {
        const api = new MockApi(0, { now: () => 1000, invites: joinable(1000, { kind: 'address', host: '::1', port: 25565 }) });
        expect(await api.checkJoinAddress('0:0:0:0:0:0:0:1', 25565)).toEqual({ status: 'reachable', elapsedMs: 0 });
        await expect(api.checkJoinAddress('::1', 25566)).rejects.toThrow('SIGNAL_FLOW:');
        await expect(api.checkJoinAddress('localhost', 25565)).rejects.toThrow('INVALID_ADDRESS:');
        await expect(api.sendJoinDetails(accepted, { kind: 'game-link', value: 'x'.repeat(513) })).rejects.toThrow('SIGNAL_INVALID:');
        await expect(api.sendJoinDetails(accepted, { kind: 'game-link', value: 'a\nb' })).rejects.toThrow('SIGNAL_INVALID:');
    });
    it('makes expiry inclusive, including the session deadline', async () => {
        let now = 1000;
        const api = new MockApi(0, { now: () => now, invites: joinable(now) });
        now = 44200;
        expect((await api.getInvites()).received[0]!.state).toEqual({ state: 'expired' });
        await expect(api.checkJoinAddress('127.0.0.1', 25565)).rejects.toThrow('SIGNAL_FLOW:');
        await expect(api.markJoined(pending)).rejects.toThrow('SIGNAL_FLOW:');
        now = 87400;
        expect((await api.getInvites()).hosted[1]!.state).toBe('expired');
        await expect(api.sendJoinDetails(accepted, address)).rejects.toThrow('SIGNAL_FLOW:');
    });
    it('a revoked received invite exposes no session and cannot be joined or probed', async () => {
        const fixtures = joinable(1000); fixtures.received[0]!.state = { state: 'revoked' };
        const api = new MockApi(0, { now: () => 1000, invites: fixtures });
        expect((await api.getInvites()).received[0]!.compat).toBeNull();
        await expect(api.markJoined(pending)).rejects.toThrow('SIGNAL_FLOW:');
        await expect(api.checkJoinAddress('127.0.0.1', 25565)).rejects.toThrow('SIGNAL_FLOW:');
    });
    it('probes only the received joinable address and records joined without launching', async () => {
        const api = new MockApi(0, { now: () => 1000, invites: joinable(1000) });
        expect(await api.checkJoinAddress('127.0.0.1', 25565)).toEqual({ status: 'reachable', elapsedMs: 0 });
        await expect(api.checkJoinAddress('127.0.0.1', 25566)).rejects.toThrow('SIGNAL_FLOW:');
        expect((await api.markJoined(pending)).state.state).toBe('joined');
        await expect(api.checkJoinAddress('127.0.0.1', 25565)).rejects.toThrow('SIGNAL_FLOW:');
        expect((await api.getPackage('skycraft')).state).toBe('fresh');
    });
    it('uses install, version and hash compatibility locks', async () => {
        const api = new MockApi(0, { now: () => 1000, invites: joinable(1000) });
        expect((await api.getInvites()).received[0]!.compat).toEqual({ status: 'installRequired' });
        api.setScenario('installed', 'normal');
        expect((await api.getInvites()).received[0]!.compat).toEqual({ status: 'ready' });
        for (const [patch, expected] of [
            [{ packageVersion: '0.2.0' }, { status: 'updateRequired', installed: '0.1.2', wanted: '0.2.0' }],
            [{ packageSha256: 'b'.repeat(64) }, { status: 'hashMismatch' }],
        ] as const) {
            const fixtures = joinable(1000);
            const state = fixtures.received[0]!.state;
            if (state.state !== 'joinable') throw new Error('fixture must be joinable');
            Object.assign(state.descriptor, patch);
            const preview = new MockApi(0, { now: () => 1000, invites: fixtures }); preview.setScenario('installed', 'normal');
            expect((await preview.getInvites()).received[0]!.compat).toEqual(expected);
        }
    });
    it('treats an unknown installed hash as unproven when the descriptor has a hash', async () => {
        const pkg = structuredClone(catalogFixtures[0]!);
        pkg.state = 'installed';
        pkg.sha256 = null;
        const preview = new MockInvites(new MockApi(0), () => pkg, () => 1000, joinable(1000));
        expect((await preview.getInvites()).received[0]!.compat).toEqual({ status: 'hashMismatch' });
    });
    it('watch identities list and sync, refuse all mutations, and removal clears state', async () => {
        const api = new MockApi(0); await api.removeIdentity(true); await api.watchIdentity(friend);
        expect(await api.getInvites()).toEqual({ hosted: [], received: [] });
        expect((await api.syncInvites()).summary.answered).toEqual([]);
        for (const action of [() => api.sendInvite(friend, 'skycraft'), () => api.respondInvite(pending, true),
            () => api.sendJoinDetails(accepted, address), () => api.revokeInvite(id), () => api.markJoined(pending)]) await expect(action()).rejects.toThrow('IDENTITY_READ_ONLY:');
        await api.removeIdentity(true);
        await expect(api.getInvites()).rejects.toThrow('IDENTITY_MISSING:');
    });
    it.each(['send', 'accept', 'decline', 'session', 'revoke', 'joined', 'sync'] as const)(
        'remote identities refuse %s before lookup and leave preview state unchanged', async command => {
            const api = new MockApi(0, { now: () => 1000, invites: joinable(1000) });
            await api.removeIdentity(true);
            const identity = await api.connectRemoteSigner('bunker://example');
            expect(identity.kind).toBe('remote');
            await api.follow(friend);
            // Seed a cached list after connecting so refusal cannot quietly clear it.
            api.setScenario('installed', 'normal');
            const beforeInvites = await api.getInvites();
            const beforeSocial = await api.getSocial();
            const beforePackage = await api.getPackage('skycraft');
            expect(beforeInvites.hosted).toHaveLength(2);
            expect(beforeInvites.received).toHaveLength(1);
            expect(beforeSocial?.contacts.map(contact => contact.pubkey)).toEqual([friend]);
            const actions = {
                send: () => api.sendInvite(friend, 'skycraft'),
                accept: () => api.respondInvite(pending, true),
                decline: () => api.respondInvite(pending, false),
                session: () => api.sendJoinDetails(accepted, address),
                revoke: () => api.revokeInvite(id),
                joined: () => api.markJoined(pending),
                sync: () => api.syncInvites(),
            };
            await expect(actions[command]()).rejects.toThrow(
                'IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.');
            expect(await api.getInvites()).toEqual(beforeInvites);
            expect(await api.getSocial()).toEqual(beforeSocial);
            expect(await api.getPackage('skycraft')).toEqual(beforePackage);
            expect(await api.getIdentity()).toEqual(identity);
            // A bad package or missing invite must not take precedence over identity.
            const missing = 'f'.repeat(32);
            const invalid = {
                send: () => api.sendInvite(friend, 'missing-package'),
                accept: () => api.respondInvite(missing, true),
                decline: () => api.respondInvite(missing, false),
                session: () => api.sendJoinDetails(missing, address),
                revoke: () => api.revokeInvite(missing),
                joined: () => api.markJoined(missing),
                sync: () => api.syncInvites(),
            };
            await expect(invalid[command]()).rejects.toThrow(
                'IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.');
            expect(await api.getInvites()).toEqual(beforeInvites);
            expect(await api.getSocial()).toEqual(beforeSocial);
        });
    it('reports the private relay list on sync and delivery', async () => {
        const api = new MockApi(0);
        const relay = { url: 'wss://private.test', read: true, write: true, private: true };
        await api.setRelays([relay]);
        expect((await api.syncInvites()).summary.answered).toEqual(['wss://private.test']);
        expect((await api.sendInvite(friend, 'skycraft')).delivery).toMatchObject({ inboxSource: 'private', acceptedBy: ['wss://private.test'] });
    });
    it.each([0, 65536, -1, 1.5])('refuses invalid candidate port %s', async port => {
        await expect(new MockApi(0).joinCandidates(port)).rejects.toThrow('INVALID_ADDRESS:');
    });
    it('candidate addresses contain no metadata, secrets or forwarding endpoint', async () => {
        expect(await new MockApi(0).joinCandidates(25565)).toEqual([{ kind: 'address', host: '192.168.1.10', port: 25565 }]);
        expect(friendFixtures[0]!.id).toBe(friend);
    });
});

describe('invite error messages', () => {
    it('explains a remote identity in invite context and keeps the backup text elsewhere', () => {
        const error = new Error('IDENTITY_REMOTE: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.');
        expect(inviteErrorMessage(error)).toBe('Invites need a key on this PC for now. Your signer app cannot encrypt them yet.');
        expect(socialErrorMessage(error)).toBe('Your key lives in your signer app. Back it up there.');
        expect(inviteErrorMessage(new Error('SIGNAL_FLOW: x'))).toBe(socialErrorMessage(new Error('SIGNAL_FLOW: x')));
    });
});
