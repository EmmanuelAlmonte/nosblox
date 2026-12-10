import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DETAILS_POLL_MS, INVITE_POLL_MS, Invites, JoinDetailsDialog, PortJoinDialog, joinText, syncIncomplete, visibleText } from '../src/components/Invites';
import { InviteDialog } from '../src/components/Friends';
import { PlayTogether } from '../src/screens/PlayTogetherScreen';
import { PackageScreen } from '../src/screens/PackageScreen';
import { PortPlayControls, PortSection, sessionText, usePortSetup, type PortPhase, type PortView } from '../src/components/PortSetup';
import { LOBBY_IDLE_READ_MS, LOBBY_READ_MS, LobbyInvites, currentLobbies, lobbyInvite } from '../src/components/LobbyInvites';
import type { LauncherApi } from '../src/api/types';
/** BO2Rust's item-page port state with its setup section. */
function PortSetup({ api, id, notify }: { api: LauncherApi; id: string; notify: () => void }) { return React.createElement(PortSection, { port: usePortSetup(api, id, notify, true) }); }
import { PORT_ID } from '../src/api/ports';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { clockResetTexts, relayRestrictedText, socialErrorMessage } from '../src/api/socialErrors';
import { CopyMyKey } from '../src/components/CopyMyKey';
import { saveArrivalPreferences } from '../src/components/inviteArrivalNotices';
const clockResetMessage = socialErrorMessage('SIGNAL_CLOCK_BEHIND: x');
import { catalogFixtures, inviteFixtures } from '../src/api/fixtures';
import type { Compat, Identity, InviteLists, InviteSyncReport, Join, JoinAddressCheck, ReceivedInvite } from '../src/api/types';

// Same DOM-free hook harness used by the friends tests; handlers and cleanup are real.
const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
const mode = vi.hoisted(() => ({ mock: false }));
vi.mock('../src/features', () => ({ get mockMode() { return mode.mock; }, features: { invites: true, social: false, tips: false, zapTips: true, create: false, friends: true, identity: true, settings: true, exampleCatalog: false } }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.states[index], (value: T | ((old: T) => T)) => { hooks.states[index] = typeof value === 'function' ? (value as (old: T) => T)(hooks.states[index] as T) : value; }];
        },
        useEffect: (effect: () => void | (() => void), dependencies?: readonly unknown[]) => {
            if (!hooks.enabled) return;
            const index = hooks.effectCursor++;
            const previous = hooks.dependencies[index];
            if (previous && dependencies && previous.length === dependencies.length && dependencies.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.dependencies[index] = dependencies;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
        useRef: <T,>(value: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = { current: value };
            return hooks.states[index];
        },
        useId: () => 'invite-test-id',
    };
});
type Element = ReactElement<Record<string, unknown>>;
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return text(node.props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const settle = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
function mount(component: () => React.ReactElement) {
    const render = () => {
        hooks.cursor = 0; hooks.effectCursor = 0; hooks.enabled = true;
        const root = component(); const tree = (root.type as (props: unknown) => React.ReactElement)(root.props);
        hooks.enabled = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
    };
    let tree = render();
    const button = (name: string) => elements(tree).find(el => el.type === 'button' && text(el) === name);
    const input = (name: string) => {
        const label = elements(tree).find(el => el.type === 'label' && el.props.className === 'field' && text(el).startsWith(name));
        return elements(label).find(el => el.type === 'input');
    };
    return {
        render: () => { tree = render(); return tree; }, tree: () => tree,
        html: () => renderToStaticMarkup(tree), button, input,
        click: (name: string) => { expect(button(name), name).toBeDefined(); expect(button(name)!.props.disabled).not.toBe(true); (button(name)!.props.onClick as () => void)(); },
        change: (name: string, value: string) => { expect(input(name), name).toBeDefined(); (input(name)!.props.onChange as (event: unknown) => void)({ target: { value } }); },
        choose: (name: string) => {
            const label = elements(tree).find(el => el.type === 'label' && text(el) === name)!;
            (elements(label).find(el => el.type === 'input')!.props.onChange as (event: unknown) => void)({ target: { checked: true } });
        },
        checkFriend: (name: string) => {
            const row = elements(tree).find(el => typeof el.type === 'function' && (el.props.friend as { name?: string } | undefined)?.name === name)!;
            expect(row, name).toBeDefined(); (row.props.select as (checked: boolean) => void)(true);
        },
        submit: () => { (elements(tree).find(el => el.type === 'form')!.props.onSubmit as (event: unknown) => void)({ preventDefault: () => {} }); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
function reset() { mounted?.unmount(); mounted = undefined; hooks.states = []; hooks.dependencies = []; hooks.cleanups = []; hooks.effects = []; hooks.enabled = false; }
beforeEach(() => { reset(); mode.mock = false; });
afterEach(() => { reset(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const now = () => Math.floor(Date.now() / 1000);
const local: Identity = { kind: 'local', pubkey: 'f'.repeat(64), npub: 'npub1exampleowner' };
const join: Join = { kind: 'address', host: '192.168.1.20', port: 25565 };
function descriptor(value: Join = join) { return { sessionId: '9'.repeat(32), packageId: 'skycraft', packageVersion: '0.1.2', packageSha256: catalogFixtures[0]!.sha256!, join: value }; }
const report = (book: InviteLists): InviteSyncReport => ({ ...book, summary: { accepted: 0, rejected: {}, flowApplied: 0, flowRefused: {}, answered: ['wss://relay.test'], failed: [], relays: [], truncated: false } });
function receivedBook(state: ReceivedInvite['state'], compat: Compat | null = null): InviteLists {
    const book = inviteFixtures(now()); book.hosted = []; book.received[0]!.state = state; book.received[0]!.compat = compat; return book;
}
async function panel(book: InviteLists, identity: Identity | null = local, privateOnly = false, internet?: Pick<LauncherApi, 'internetHostAvailable' | 'hostPortInternet' | 'joinPortInternet'>) {
    const api = Object.assign(new MockApi(0), internet);
    vi.spyOn(api, 'getIdentity').mockResolvedValue(identity);
    const social = (await api.getSocial())!; social.privateOnly = privateOnly;
    social.contacts[0]!.profile!.displayName = 'Alex Display';
    vi.spyOn(api, 'getSocial').mockResolvedValue(identity ? social : null);
    const cached = vi.spyOn(api, 'getInvites').mockResolvedValue(book);
    const sync = vi.spyOn(api, 'syncInvites').mockResolvedValue(report(book));
    const notify = vi.fn(); const open = vi.fn();
    mounted = mount(() => React.createElement(Invites, { api, revision: 0, open, notify })); await settle(); mounted.render();
    return { api, cached, sync, notify, open };
}

it.each([false, true])('uses only the existing invite poll for opted-in arrival notices (quiet=%s)', async quiet => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 10, 10, 0));
    const storage = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (key: string) => storage.get(key) ?? null, setItem: (key: string, value: string) => storage.set(key, value) });
    saveArrivalPreferences({ enabled: true, start: quiet ? '09:00' : '', end: quiet ? '11:00' : '' });
    const empty: InviteLists = { hosted: [], received: [] };
    const { sync, notify } = await panel(empty);
    expect(mounted!.html()).not.toContain('One new invite.');
    const fresh = receivedBook({ state: 'pending' });
    fresh.received[0]!.expiresAt = now() + 86_400 + 1;
    const next = report(fresh);
    next.summary.flowApplied = 1;
    next.summary.relays = [{ url: 'wss://relay.test', answered: true, complete: true, eose: true, pages: 1, events: 1, bytes: 1, stoppedBy: null, error: null }];
    sync.mockResolvedValue(next);
    await vi.advanceTimersByTimeAsync(INVITE_POLL_MS);
    mounted!.render();
    expect(mounted!.html()).toContain('Pending');
    expect(mounted!.html().includes('One new invite.')).toBe(!quiet);
    expect(sync).toHaveBeenCalledTimes(2);
    expect(notify).not.toHaveBeenCalled();
});

describe('explicit Internet hosting on an accepted outbound invite', () => {
    function book() {
        const invited = { ...inviteFixtures(now()).hosted[0]!, packageId: PORT_ID, expiresAt: now() + 300 };
        return { hosted: [
            { ...invited, inviteId: '1'.repeat(32), state: 'invited' as const },
            { ...invited, inviteId: '2'.repeat(32), state: 'accepted' as const },
            { ...invited, inviteId: '3'.repeat(32), state: 'accepted' as const, packageId: 'skycraft' },
            { ...invited, inviteId: '4'.repeat(32), state: 'accepted' as const, expiresAt: now() - 1 },
        ], received: [] };
    }
    const label = 'Host over the internet';
    const actions = () => elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === label);
    it('shows only the eligible accepted invite and requires independent confirmation before invoking', async () => {
        let finish!: () => void;
        const hostPortInternet = vi.fn(() => new Promise<void>(resolve => { finish = resolve; }));
        const internetHostAvailable = vi.fn(async () => true);
        await panel(book(), local, false, { hostPortInternet, internetHostAvailable });
        await settle(); mounted!.render();
        expect(actions()).toHaveLength(1);
        expect(internetHostAvailable).toHaveBeenCalledTimes(1);
        expect(mounted!.html()).not.toContain('Internet play isn’t available on this device.');
        mounted!.click(label); mounted!.render(); mounted!.click('Cancel'); mounted!.render();
        expect(hostPortInternet).not.toHaveBeenCalled();
        mounted!.click(label); mounted!.render();
        (actions()[1]!.props.onClick as () => void)();
        await settle(); mounted!.render();
        expect(hostPortInternet).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), true);
        expect(mounted!.html()).toContain('Waiting for your friend to connect');
        expect(mounted!.html()).not.toContain('Internet host started');
        expect(actions()[0]!.props.disabled).toBe(true);
        finish(); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('Internet host started. Waiting for your friend to join in-game.');
    });
    it('hides the action if native deployment support is absent', async () => {
        const hostPortInternet = vi.fn();
        await panel(book(), local, false, { hostPortInternet, internetHostAvailable: async () => false });
        await settle(); mounted!.render();
        expect(actions()).toHaveLength(0);
        expect(mounted!.html()).toContain('Internet play isn’t available on this device.');
        expect(hostPortInternet).not.toHaveBeenCalled();
    });
    it('shows a safe failure instead of displaying the native error payload', async () => {
        const hostPortInternet = vi.fn(async () => { throw new Error('INTERNET_SIGNAL: fixture-sensitive-details'); });
        await panel(book(), local, false, { hostPortInternet, internetHostAvailable: async () => true });
        await settle(); mounted!.render(); mounted!.click(label); mounted!.render();
        (actions()[1]!.props.onClick as () => void)();
        await settle(); mounted!.render();
        expect(mounted!.html()).toContain('private Internet seat');
        expect(mounted!.html()).not.toContain('fixture-sensitive-details');
    });
});

describe('explicit Internet joining on an accepted received invite', () => {
    const label = 'Join over the internet';
    const actions = () => elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === label);
    const book = () => {
        const received = { ...inviteFixtures(now()).received[0]!, expiresAt: now() + 300, packageId: PORT_ID };
        return { hosted: [], received: [
            { ...received, inviteId: '1'.repeat(32), state: { state: 'pending' as const } },
            { ...received, inviteId: '2'.repeat(32), state: { state: 'accepted' as const } },
            { ...received, inviteId: '3'.repeat(32), state: { state: 'accepted' as const }, packageId: 'skycraft' },
            { ...received, inviteId: '4'.repeat(32), state: { state: 'accepted' as const }, expiresAt: now() - 1 },
        ] };
    };
    it('requires a current accepted BO2 invite and explicit consent, and reports joined only after native admission', async () => {
        let admitted!: () => void;
        const joinPortInternet = vi.fn(() => new Promise<void>(resolve => { admitted = resolve; }));
        const { api } = await panel(book(), local, false, { joinPortInternet, internetHostAvailable: async () => true });
        const ordinary = vi.spyOn(api, 'joinPort');
        await settle(); mounted!.render();
        expect(actions()).toHaveLength(1);
        mounted!.click(label); mounted!.render(); mounted!.click('Cancel'); mounted!.render();
        expect(joinPortInternet).not.toHaveBeenCalled();
        mounted!.click(label); mounted!.render();
        (actions()[1]!.props.onClick as () => void)();
        await settle(); mounted!.render();
        expect(joinPortInternet).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), true);
        expect(ordinary).not.toHaveBeenCalled();
        expect(mounted!.html()).toContain('Connecting to your friend');
        expect(mounted!.html()).not.toContain('Joined your friend');
        admitted(); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('Joined your friend');
    });
    it('fails closed when unavailable and never falls back when native joining fails', async () => {
        const joinPortInternet = vi.fn(async () => { throw new Error('INTERNET_SIGNAL: private-fixture'); });
        await panel(book(), local, false, { joinPortInternet, internetHostAvailable: async () => false });
        await settle(); mounted!.render();
        expect(actions()).toHaveLength(0);
        reset();
        const { api } = await panel(book(), local, false, { joinPortInternet, internetHostAvailable: async () => true });
        const ordinary = vi.spyOn(api, 'joinPort');
        await settle(); mounted!.render(); mounted!.click(label); mounted!.render();
        (actions()[1]!.props.onClick as () => void)();
        await settle(); mounted!.render();
        expect(ordinary).not.toHaveBeenCalled();
        expect(mounted!.html()).toContain('Couldn’t connect to the private Internet session');
        expect(mounted!.html()).not.toContain('private-fixture');
        expect(mounted!.html()).not.toContain('Joined your friend');
    });
    it('does not show a late Internet admission as current after its invite expires', async () => {
        let admit!: () => void;
        const joinPortInternet = vi.fn(() => new Promise<void>(resolve => { admit = resolve; }));
        const at = Date.now();
        const clock = vi.spyOn(Date, 'now').mockReturnValue(at);
        try {
            await panel(book(), local, false, { joinPortInternet, internetHostAvailable: async () => true });
            await settle(); mounted!.render();
            mounted!.click(label); mounted!.render(); (actions()[1]!.props.onClick as () => void)();
            await settle(); mounted!.render();
            expect(mounted!.html()).toContain('Connecting to your friend');
            clock.mockReturnValue(at + 301_000);
            mounted!.render();
            expect(mounted!.html()).not.toContain('Connecting to your friend');
            admit(); await settle(); mounted!.render();
            expect(actions()).toHaveLength(0);
            expect(mounted!.html()).not.toContain('Joined your friend');
        } finally { clock.mockRestore(); }
    });
});

describe('received invite states', () => {
    it('checks every 5 s while an accepted invite waits for join details, and every 15 s otherwise', async () => {
        vi.useFakeTimers();
        const { sync } = await panel(receivedBook({ state: 'accepted' }));
        const first = sync.mock.calls.length;
        expect(first).toBe(1);
        await vi.advanceTimersByTimeAsync(DETAILS_POLL_MS * 2); await settle();
        expect(sync.mock.calls.length).toBe(first + 2);
        mounted!.unmount(); reset();
        const pending = await panel(receivedBook({ state: 'pending' }));
        await vi.advanceTimersByTimeAsync(INVITE_POLL_MS - 1); await settle();
        expect(pending.sync).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(1); await settle();
        expect(pending.sync).toHaveBeenCalledTimes(2);
    });
    it('shows pending consent actions, uses contact names, accepts and only navigates', async () => {
        const { api, notify, open } = await panel(receivedBook({ state: 'pending' }));
        const response = vi.spyOn(api, 'respondInvite'); const launch = vi.spyOn(api, 'launch'); const install = vi.spyOn(api, 'install');
        expect(text(mounted!.tree())).toContain('Alex Display invited you to SkyCraft');
        expect(mounted!.button('Not now')).toBeDefined(); mounted!.click('Accept'); await settle(); mounted!.render();
        // The third argument is the Accept's diagnostics op (src/diag.ts).
        expect(response).toHaveBeenCalledExactlyOnceWith('3'.repeat(32), true, expect.stringMatching(/^ui-/));
        expect(text(mounted!.tree())).toContain('Waiting for Alex Display to send join details');
        expect(open).toHaveBeenCalledExactlyOnceWith('skycraft'); expect(launch).not.toHaveBeenCalled(); expect(install).not.toHaveBeenCalled();
        expect(notify).toHaveBeenCalledWith('Invite from Alex Display accepted.', 'success');
    });
    it('Not now declines and leaves only a muted history line', async () => {
        const { api, notify } = await panel(receivedBook({ state: 'pending' }));
        const response = vi.spyOn(api, 'respondInvite'); mounted!.click('Not now'); await settle(); mounted!.render();
        expect(response).toHaveBeenCalledExactlyOnceWith('3'.repeat(32), false, expect.stringMatching(/^ui-/));
        expect(mounted!.html()).toContain('hint invite-ended'); expect(text(mounted!.tree())).toContain('Declined');
        expect(mounted!.button('Accept')).toBeUndefined(); expect(notify).toHaveBeenCalledWith('Invite from Alex Display declined.', 'success');
    });
    it('accepted waits without join controls', async () => {
        await panel(receivedBook({ state: 'accepted' }));
        expect(text(mounted!.tree())).toContain('Waiting for Alex Display to send join details');
        expect(elements(mounted!.tree()).filter(el => el.type === 'button').map(text)).toEqual(['Sync']);
    });
    it('joinable ready shows details, opens the package and marks joined without launch', async () => {
        const book = receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() + 3600 }, { status: 'ready' });
        const { api, open, notify } = await panel(book); const launch = vi.spyOn(api, 'launch'); const install = vi.spyOn(api, 'install');
        const mark = vi.spyOn(api, 'markJoined').mockResolvedValue({ ...book.received[0]!, state: { state: 'joined', descriptor: descriptor(), sessionExpiresAt: now() + 3600 } });
        expect(text(mounted!.tree())).toContain('Ready to join'); expect(mounted!.html()).toContain('192.168.1.20:25565');
        mounted!.click('Open SkyCraft'); expect(open).toHaveBeenCalledExactlyOnceWith('skycraft');
        mounted!.click('Mark as joined'); await settle(); mounted!.render();
        expect(mark).toHaveBeenCalledExactlyOnceWith('3'.repeat(32)); expect(mounted!.button('Open SkyCraft')).toBeUndefined();
        expect(text(mounted!.tree())).toContain('Joined'); expect(notify).toHaveBeenCalledWith('Marked SkyCraft as joined.', 'success');
        expect(launch).not.toHaveBeenCalled(); expect(install).not.toHaveBeenCalled();
    });
    it.each(['joined', 'declined', 'revoked', 'expired'] as const)('%s has one muted line and no actions', async state => {
        await panel(receivedBook(state === 'joined' ? { state, descriptor: descriptor(), sessionExpiresAt: 0 } : { state }));
        expect(elements(mounted!.tree()).filter(el => el.type === 'li')).toHaveLength(1);
        expect(mounted!.html()).toContain('class="hint invite-ended"');
        expect(elements(mounted!.tree()).filter(el => el.type === 'button').map(text)).toEqual(['Sync']);
    });
    it.each([
        [{ status: 'installRequired' }, 'Install required'],
        [{ status: 'updateRequired', installed: '0.1.1', wanted: '0.1.2' }, 'Update required: installed 0.1.1, wanted 0.1.2'],
        [{ status: 'hashMismatch' }, 'Hash mismatch'], [null, 'Compatibility unknown'],
    ] as [Compat | null, string][])('gates joining for %j', async (compat, label) => {
        await panel(receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() + 3600 }, compat));
        expect(text(mounted!.tree())).toContain(label); expect(mounted!.button('Open SkyCraft')).toBeUndefined(); expect(mounted!.button('Mark as joined')).toBeUndefined();
    });
    it('renders a game link as selectable text with no clickable link or connection button', async () => {
        await panel(receivedBook({ state: 'joinable', descriptor: descriptor({ kind: 'game-link', value: 'game.example/join/<world>' }), sessionExpiresAt: now() + 3600 }, { status: 'ready' }));
        expect(mounted!.html()).toContain('game.example/join/&lt;world&gt;'); expect(mounted!.html()).toContain('tabindex="0" aria-label="Join details"');
        expect(elements(mounted!.tree()).find(el => el.type === 'a')).toBeUndefined(); expect(mounted!.button('Check connection')).toBeUndefined();
    });
    it('brackets an IPv6 host and falls back to short npub for an unknown contact', async () => {
        const book = receivedBook({ state: 'joinable', descriptor: descriptor({ kind: 'address', host: 'fd00::12', port: 25565 }), sessionExpiresAt: now() + 3600 }, { status: 'ready' });
        book.received[0]!.host = 'e'.repeat(64); book.received[0]!.hostNpub = 'npub1unknownpersonabcd';
        await panel(book); expect(text(mounted!.tree())).toContain('[fd00::12]:25565'); expect(text(mounted!.tree())).toContain('npub1unkn…abcd');
    });
    it('hides controls for an expired descriptor before the next sync', async () => {
        await panel(receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() - 1 }, { status: 'ready' }));
        expect(text(mounted!.tree())).toContain('Expired'); expect(mounted!.button('Open SkyCraft')).toBeUndefined(); expect(mounted!.button('Check connection')).toBeUndefined();
    });
});

describe('hosted invite states', () => {
    it.each(['invited', 'accepted', 'sessionSent', 'declined', 'revoked', 'expired'] as const)('renders %s and only legal actions', async state => {
        const book = inviteFixtures(now()); book.received = []; book.hosted = [{ ...book.hosted[0]!, state }];
        await panel(book);
        const active = ['invited', 'accepted', 'sessionSent'].includes(state);
        expect(Boolean(mounted!.button('Revoke'))).toBe(active); expect(Boolean(mounted!.button('Send join details'))).toBe(state === 'accepted');
        if (state === 'invited') expect(text(mounted!.tree())).toContain('Waiting for Alex Display');
        if (state === 'sessionSent') expect(text(mounted!.tree())).toContain('Join details sent');
        if (!active) expect(mounted!.html()).toContain('hint invite-ended');
    });
    it('opens the details dialog only after acceptance and revokes through the API', async () => {
        const book = inviteFixtures(now()); book.received = []; book.hosted = [book.hosted[1]!];
        const { api, notify } = await panel(book); const revoke = vi.spyOn(api, 'revokeInvite');
        mounted!.click('Send join details'); mounted!.render();
        const dialog = elements(mounted!.tree()).find(el => el.type === JoinDetailsDialog)!;
        expect(dialog.props).toMatchObject({ inviteId: '2'.repeat(32), name: 'Alex Display' });
        (dialog.props.onClose as () => void)(); mounted!.render(); mounted!.click('Revoke'); await settle(); mounted!.render();
        expect(revoke).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), expect.stringMatching(/^ui-/)); expect(mounted!.button('Revoke')).toBeUndefined();
        expect(notify).toHaveBeenCalledWith('Invite to Alex Display revoked.', 'success');
    });
});

describe('sync, identity and failures', () => {
    it('loads cached data before syncing, starts the 15 s timer and clears it on unmount', async () => {
        vi.useFakeTimers(); const { cached, sync } = await panel(receivedBook({ state: 'pending' }));
        expect(cached.mock.invocationCallOrder[0]).toBeLessThan(sync.mock.invocationCallOrder[0]!);
        // Two timers: the 15 s check and the minute clock of the shown send times.
        expect(text(mounted!.tree())).toContain('Last checked just now'); expect(vi.getTimerCount()).toBe(2);
        await vi.advanceTimersByTimeAsync(INVITE_POLL_MS - 1); expect(sync).toHaveBeenCalledOnce();
        await vi.advanceTimersByTimeAsync(1); mounted!.render(); expect(sync).toHaveBeenCalledTimes(2);
        mounted!.click('Sync'); await settle(); mounted!.render(); expect(sync).toHaveBeenCalledTimes(3);
        // Relay budget (2026-11-30): the opening sync and the poll are background checks; only Sync asks the relays now.
        expect(sync.mock.calls.map(call => (call as unknown[])[0])).toEqual([false, false, true]);
        mounted!.unmount(); mounted = undefined; expect(vi.getTimerCount()).toBe(0);
        await vi.advanceTimersByTimeAsync(180_000); expect(sync).toHaveBeenCalledTimes(3);
    });
    it('never starts a timer after a late mount result arrives following unmount', async () => {
        vi.useFakeTimers(); const api = new MockApi(0); const book = receivedBook({ state: 'pending' });
        let resolve: (book: InviteLists) => void = () => {};
        vi.spyOn(api, 'getInvites').mockImplementation(() => new Promise(done => { resolve = done; })); const sync = vi.spyOn(api, 'syncInvites');
        mounted = mount(() => React.createElement(Invites, { api, revision: 0, open: vi.fn(), notify: vi.fn() })); await settle();
        mounted.unmount(); mounted = undefined; resolve(book); await settle();
        expect(vi.getTimerCount()).toBe(0); expect(sync).not.toHaveBeenCalled();
    });
    it('recovers from a cache refusal by syncing and keeps the periodic timer', async () => {
        vi.useFakeTimers(); const api = new MockApi(0); const book = receivedBook({ state: 'accepted' }); const notify = vi.fn();
        vi.spyOn(api, 'getInvites').mockRejectedValue('SIGNAL_STATE_CORRUPT: detail'); const sync = vi.spyOn(api, 'syncInvites').mockResolvedValue(report(book));
        mounted = mount(() => React.createElement(Invites, { api, revision: 0, open: vi.fn(), notify })); await settle(); mounted.render();
        expect(notify).toHaveBeenCalledWith('Your saved invites cannot be read safely. They have been left unchanged.', 'error');
        expect(text(mounted.tree())).toContain('Waiting for Alex to send join details'); expect(sync).toHaveBeenCalledOnce();
        // The accepted invite waits for join details, so the faster check runs.
        await vi.advanceTimersByTimeAsync(DETAILS_POLL_MS); expect(sync).toHaveBeenCalledTimes(2);
    });
    it('restarts one timer on revision and ignores an old acceptance response', async () => {
        vi.useFakeTimers(); const api = new MockApi(0); let revision = 0; const open = vi.fn(); const book = receivedBook({ state: 'pending' });
        vi.spyOn(api, 'getInvites').mockResolvedValue(book); vi.spyOn(api, 'syncInvites').mockResolvedValue(report(book));
        let resolve: (value: Awaited<ReturnType<MockApi['respondInvite']>>) => void = () => {};
        vi.spyOn(api, 'respondInvite').mockImplementation(() => new Promise(done => { resolve = done; }));
        mounted = mount(() => React.createElement(Invites, { api, revision, open, notify: vi.fn() })); await settle(); mounted.render();
        mounted.click('Accept'); revision++; mounted.render(); await settle(); mounted.render();
        resolve({ invite: { ...book.received[0]!, state: { state: 'accepted' } }, delivery: { messageId: '4'.repeat(32), recipientNpub: 'npub1examplealex', acceptedBy: ['wss://relay.test'], rejectedBy: [], inboxSource: 'fallback' } });
        await settle(); mounted.render(); expect(open).not.toHaveBeenCalled(); expect(mounted.button('Accept')).toBeDefined(); expect(vi.getTimerCount()).toBe(2); // check + minute clock
    });
    it('polls while details are open and never overwrites a newer send result', async () => {
        vi.useFakeTimers(); const book = inviteFixtures(now()); book.received = []; book.hosted = [book.hosted[1]!];
        const { sync } = await panel(book); mounted!.click('Send join details'); mounted!.render();
        const dialog = elements(mounted!.tree()).find(el => el.type === JoinDetailsDialog)!;
        let resolve: (value: InviteSyncReport) => void = () => {};
        sync.mockImplementation(() => new Promise(done => { resolve = done; }));
        await vi.advanceTimersByTimeAsync(INVITE_POLL_MS); expect(sync).toHaveBeenCalledTimes(2);
        (dialog.props.sent as (invite: InviteLists['hosted'][number]) => void)({ ...book.hosted[0]!, state: 'sessionSent' });
        (dialog.props.onClose as () => void)(); resolve(report(book)); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain('Join details sent'); expect(mounted!.button('Send join details')).toBeUndefined();
    });
    it.each(['remote', 'read-only'] as const)('explains %s and offers no actions or sync timer', async kind => {
        vi.useFakeTimers(); const { sync } = await panel(inviteFixtures(now()), { ...local, kind }, true);
        expect(text(mounted!.tree())).toContain(kind === 'remote' ? 'Invites need a key on this PC for now.' : 'Watch-only:');
        expect(text(mounted!.tree())).toContain('Friends receive invites only through a private relay you both use.');
        // No check timer: the one timer left is the minute clock of the shown send times.
        expect(elements(mounted!.tree()).filter(el => el.type === 'button')).toHaveLength(0); expect(sync).not.toHaveBeenCalled(); expect(vi.getTimerCount()).toBe(1);
    });
    it('explains missing identity without invoking invite commands', async () => {
        const { cached, sync } = await panel({ hosted: [], received: [] }, null);
        expect(text(mounted!.tree())).toContain('Add a Nostr identity in Settings to use invites.'); expect(cached).not.toHaveBeenCalled(); expect(sync).not.toHaveBeenCalled();
    });
    it('shows the private-only delivery note for a local identity', async () => {
        await panel(inviteFixtures(now()), local, true); expect(text(mounted!.tree())).toContain('Friends receive invites only through a private relay you both use.');
    });
    it('keeps cached invites when sync fails and maps errors to an error toast', async () => {
        const { sync, notify } = await panel(receivedBook({ state: 'pending' }));
        sync.mockRejectedValue('RELAY_UNREACHABLE: backend detail'); mounted!.click('Sync'); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain("Couldn't reach any relay."); expect(mounted!.button('Accept')).toBeDefined();
        expect(notify).toHaveBeenCalledWith("Couldn't reach any relay.", 'error');
    });
    // Emma's Mac, 2026-11-30: every 5 s and 15 s poll added another "Couldn't reach any relay." toast.
    it('a background poll that fails shows the error inline only; the Sync button still toasts', async () => {
        vi.useFakeTimers(); const { sync, notify } = await panel(receivedBook({ state: 'pending' }));
        sync.mockRejectedValue('RELAY_UNREACHABLE: backend detail');
        for (let poll = 0; poll < 3; poll++) { await vi.advanceTimersByTimeAsync(INVITE_POLL_MS); await settle(); }
        mounted!.render(); expect(sync).toHaveBeenCalledTimes(4);
        expect(text(mounted!.tree())).toContain("Couldn't reach any relay.");
        expect(notify).not.toHaveBeenCalledWith(expect.anything(), 'error');
        mounted!.click('Sync'); await settle(); mounted!.render();
        expect(notify).toHaveBeenCalledTimes(1); expect(notify).toHaveBeenCalledWith("Couldn't reach any relay.", 'error');
        sync.mockResolvedValue(report(receivedBook({ state: 'pending' })));
        await vi.advanceTimersByTimeAsync(INVITE_POLL_MS); await settle(); mounted!.render();
        expect(text(mounted!.tree())).not.toContain("Couldn't reach any relay.");
    });
    it('a relay that refuses this account says so and offers Copy my key', async () => {
        const { sync } = await panel(receivedBook({ state: 'pending' }));
        sync.mockRejectedValue('RELAY_RESTRICTED: A relay answered but does not accept this account.'); mounted!.click('Sync'); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain("Your relay doesn't accept this account yet. Ask the relay's owner to add your key.");
        expect(text(mounted!.tree())).not.toContain("Couldn't reach any relay.");
        const copy = elements(mounted!.tree()).find(el => el.type === CopyMyKey);
        expect(copy?.props).toEqual({ message: relayRestrictedText, npub: local.npub });
    });
    it('does not call a partial scan complete', async () => {
        const book = receivedBook({ state: 'pending' }); const { sync } = await panel(book);
        const partial = report(book); partial.summary.truncated = true; sync.mockResolvedValue(partial);
        mounted!.click('Sync'); await settle(); mounted!.render(); expect(text(mounted!.tree())).toContain('Some relays could not be fully checked. Sync again.');
    });
    // S8.1 desktop finding 4 with signal F2 fixed: only real stops warn.
    type Scan = InviteSyncReport['summary']['relays'][number];
    const scan = (fields: Partial<Scan> = {}): Scan => ({ url: 'wss://relay.test', answered: true, complete: true, eose: true, pages: 2, events: 1, bytes: 800, stoppedBy: null, error: null, ...fields });
    const stalled = scan({ complete: false, stoppedBy: 'stalledPage', error: 'A full relay page brought no new event ids.' });
    const summary = (relays: Scan[], fields: Partial<InviteSyncReport['summary']> = {}): InviteSyncReport['summary'] =>
        ({ ...report({ hosted: [], received: [] }).summary, relays, truncated: relays.some(relay => relay.stoppedBy !== null), ...fields });
    it.each([
        ['a complete scan', [scan()]],
        ['a full page at the window start', [scan({ stoppedBy: 'windowBoundary' })]],
    ] as const)('does not warn for %s', (_, relays) => {
        expect(syncIncomplete(summary([...relays]))).toBe(false);
    });
    it.each([
        ['a full stalled page', summary([stalled])],
        ['a later page that failed (pageFailed)', summary([scan({ complete: false, stoppedBy: 'pageFailed', error: 'The relay closed the inbox request.' })])],
        ['a failed relay', summary([scan()], { failed: [{ url: 'wss://down.test', error: 'The relay did not answer.' }] })],
        ['the byte budget', summary([scan({ stoppedBy: 'byteBudget' })])],
        ['the event cap', summary([stalled, scan({ url: 'wss://b.test', stoppedBy: 'eventCap', error: 'The shared inbox fetch budget was exhausted.' })])],
        ['a later page that failed', summary([scan({ error: 'The relay closed the inbox request.' })])],
        ['truncation with no relay detail', summary([], { truncated: true })],
    ] as const)('warns for %s', (_, value) => {
        expect(syncIncomplete(value)).toBe(true);
    });
    it('shows no warning after a normal complete sync', async () => {
        const book = receivedBook({ state: 'pending' }); const { sync } = await panel(book);
        const normal = report(book); normal.summary.relays = [scan()]; normal.summary.truncated = false; sync.mockResolvedValue(normal);
        mounted!.click('Sync'); await settle(); mounted!.render();
        expect(text(mounted!.tree())).not.toContain('could not be fully checked');
        const capped = report(book); capped.summary.relays = [scan({ stoppedBy: 'eventCap' })]; capped.summary.truncated = true; sync.mockResolvedValue(capped);
        mounted!.click('Sync'); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain('Some relays could not be fully checked. Sync again.');
    });
    it('maps an action refusal through inviteErrorMessage and never navigates', async () => {
        const { api, notify, open } = await panel(receivedBook({ state: 'pending' }));
        vi.spyOn(api, 'respondInvite').mockRejectedValue('IDENTITY_REMOTE: raw detail'); mounted!.click('Accept'); await settle(); mounted!.render();
        const message = 'Invites need a key on this PC for now. Your signer app cannot encrypt them yet.';
        expect(text(mounted!.tree())).toContain(message); expect(notify).toHaveBeenCalledWith(message, 'error'); expect(open).not.toHaveBeenCalled();
    });
});

describe('connection checks', () => {
    it.each([
        [{ status: 'reachable', elapsedMs: 23 }, 'Reachable (23 ms)', 'success'],
        [{ status: 'refused' }, 'Connection refused', 'error'],
        [{ status: 'timedOut' }, 'Connection timed out', 'error'],
        [{ status: 'failed', error: 'INVALID_ADDRESS: detail' }, 'Connection failed: Enter an IP address and a port between 1 and 65535.', 'error'],
    ] as [JoinAddressCheck, string, string][])('shows %j', async (result, message, tone) => {
        const { api, notify } = await panel(receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() + 3600 }, { status: 'ready' }));
        const check = vi.spyOn(api, 'checkJoinAddress').mockResolvedValue(result);
        mounted!.click('Check connection'); await settle(); mounted!.render();
        expect(check).toHaveBeenCalledExactlyOnceWith('192.168.1.20', 25565); expect(text(mounted!.tree())).toContain(message); expect(notify).toHaveBeenCalledWith(message, tone);
    });
});

async function detailsDialog() {
    const api = new MockApi(0); const sent = vi.fn(); const close = vi.fn(); const notify = vi.fn(); const send = vi.spyOn(api, 'sendJoinDetails');
    mounted = mount(() => React.createElement(JoinDetailsDialog, { api, inviteId: '2'.repeat(32), name: 'Alex', sent, onClose: close, notify }));
    return { api, sent, close, notify, send };
}
describe('join-details dialog', () => {
    it('sends the game-owned link only after confirmation and explains the networking boundary', async () => {
        const { send, sent, close, notify } = await detailsDialog();
        expect(mounted!.html()).toContain("The game&#x27;s own networking carries play; nosblox only passes these details to Alex.");
        expect(send).not.toHaveBeenCalled(); mounted!.change('Game link', 'game.example/world'); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(send).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), { kind: 'game-link', value: 'game.example/world' });
        expect(sent).toHaveBeenCalledWith(expect.objectContaining({ state: 'sessionSent' })); expect(close).toHaveBeenCalledOnce(); expect(notify).toHaveBeenCalledWith('Join details sent to Alex.', 'success');
    });
    it('fills selectable candidates using the chosen port, then sends an address', async () => {
        const { api, send } = await detailsDialog(); const candidates = vi.spyOn(api, 'joinCandidates');
        mounted!.choose('Address'); mounted!.render(); mounted!.change('Port', '25566'); mounted!.render();
        mounted!.click('Find LAN addresses'); await settle(); mounted!.render();
        expect(candidates).toHaveBeenCalledExactlyOnceWith(25566); mounted!.click('192.168.1.10'); mounted!.render();
        expect(mounted!.input('IP address')!.props.value).toBe('192.168.1.10'); mounted!.submit(); await settle();
        expect(send).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), { kind: 'address', host: '192.168.1.10', port: 25566 });
    });
    it.each(['10.0.0.8', 'fd00::8', '::ffff:10.0.0.8'])('allows manual literal %s', async host => {
        const { send } = await detailsDialog(); mounted!.choose('Address'); mounted!.render(); mounted!.change('IP address', host); mounted!.render(); mounted!.submit(); await settle();
        expect(send).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), { kind: 'address', host, port: 25565 });
    });
    it.each(['', '  ', 'x'.repeat(513), 'a\nb', 'a\u007fb', 'a\u0085b'])('refuses invalid game link %# before API', async value => {
        const { send, notify } = await detailsDialog(); mounted!.change('Game link', value); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(send).not.toHaveBeenCalled(); expect(notify).toHaveBeenCalledWith('Check the invite text or join details. They contain an invalid value.', 'error');
    });
    it('counts link characters rather than UTF-16 code units', async () => {
        const { send } = await detailsDialog(); mounted!.change('Game link', '🎮'.repeat(512)); mounted!.render(); mounted!.submit(); await settle(); expect(send).toHaveBeenCalledOnce();
    });
    it.each(['game.example', '192.168.1.999', '127.1', '010.0.0.1', '[::1]', 'fe80::1%en0', ':::', '10.0.0.2/path'])('refuses nonliteral or invalid address %s before API', async host => {
        const { send } = await detailsDialog(); mounted!.choose('Address'); mounted!.render(); mounted!.change('IP address', host); mounted!.render(); mounted!.submit(); await settle();
        expect(send).not.toHaveBeenCalled();
    });
    it.each(['0', '65536', '1.5', '-1', '', '25565x'])('refuses invalid port %s for candidates and sending', async port => {
        const { api, send } = await detailsDialog(); const candidates = vi.spyOn(api, 'joinCandidates');
        mounted!.choose('Address'); mounted!.render(); mounted!.change('Port', port); mounted!.change('IP address', '10.0.0.2'); mounted!.render();
        mounted!.click('Find LAN addresses'); mounted!.submit(); await settle(); expect(candidates).not.toHaveBeenCalled(); expect(send).not.toHaveBeenCalled();
    });
    it('maps candidate and send errors through inviteErrorMessage', async () => {
        const { api, send, notify } = await detailsDialog(); vi.spyOn(api, 'joinCandidates').mockRejectedValue('UNUSABLE_ADDRESS: detail');
        mounted!.choose('Address'); mounted!.render(); mounted!.click('Find LAN addresses'); await settle(); mounted!.render();
        expect(notify).toHaveBeenCalledWith('This IP address cannot be used to join a game.', 'error');
        send.mockRejectedValue('SIGNAL_FLOW: detail'); mounted!.change('IP address', '10.0.0.2'); mounted!.render(); mounted!.submit(); await settle();
        expect(notify).toHaveBeenCalledWith('This invite cannot take that action now. Refresh your invites.', 'error');
    });
    it('discards candidate results after the dialog unmounts', async () => {
        const { api } = await detailsDialog(); let resolve: (values: Extract<Join, { kind: 'address' }>[]) => void = () => {};
        vi.spyOn(api, 'joinCandidates').mockImplementation(() => new Promise(done => { resolve = done; }));
        mounted!.choose('Address'); mounted!.render(); mounted!.click('Find LAN addresses'); mounted!.unmount(); mounted = undefined;
        const before = [...hooks.states]; resolve([{ kind: 'address', host: '10.0.0.12', port: 25565 }]); await settle(); expect(hooks.states).toEqual(before);
    });
});

describe('package invite dialog and button', () => {
    it('uses social contacts in real mode, sends each selected hex pubkey and reports each outcome', async () => {
        const api = new MockApi(0); const social = (await api.getSocial())!;
        social.contacts = [
            { pubkey: 'b'.repeat(64), npub: 'npub1exampleb', petname: 'Nickname', relayHint: null, profile: { displayName: 'Beta', name: 'Other', about: null, nip05: null }, followsMe: true },
            { pubkey: 'a'.repeat(64), npub: 'npub1examplea', petname: 'Alpha', relayHint: null, profile: null, followsMe: true },
            // A one-way follow is not a friend and is never offered for an invite.
            { pubkey: 'c'.repeat(64), npub: 'npub1examplec', petname: 'OneWay', relayHint: null, profile: null, followsMe: false },
        ]; social.privateOnly = true;
        vi.spyOn(api, 'getSocial').mockResolvedValue(social); const fixtures = vi.spyOn(api, 'listFriends');
        const send = vi.spyOn(api, 'sendInvite').mockRejectedValueOnce('IDENTITY_REMOTE: detail'); const notify = vi.fn(); const changed = vi.fn();
        mounted = mount(() => React.createElement(InviteDialog, { api, id: 'skycraft', revision: 0, notify, onClose: vi.fn(), changed })); await settle(); mounted!.render();
        expect(fixtures).not.toHaveBeenCalled(); expect(mounted!.html()).not.toContain('Invite link:'); expect(mounted!.html()).not.toContain('nosblox://');
        expect(mounted!.html()).toContain('social-avatar tint-'); expect(mounted!.html()).not.toContain('friend-avatar');
        mounted!.checkFriend('Alpha'); mounted!.render(); mounted!.checkFriend('Beta'); mounted!.render(); mounted!.click('Send invite'); await settle(); mounted!.render();
        // One Send invite is one op for every friend it goes to.
        expect(send.mock.calls).toEqual([['a'.repeat(64), 'skycraft', undefined, expect.stringMatching(/^ui-/)], ['b'.repeat(64), 'skycraft', undefined, expect.stringMatching(/^ui-/)]]);
        expect(send.mock.calls[0]![3]).toBe(send.mock.calls[1]![3]);
        expect(notify).toHaveBeenCalledWith('Alpha: Invites need a key on this PC for now. Your signer app cannot encrypt them yet.', 'error');
        expect(notify).toHaveBeenCalledWith('Invite sent to Beta.', 'success'); expect(changed).toHaveBeenCalledOnce();
        expect(mounted!.html()).toContain('Invite results'); expect(text(mounted!.tree())).toContain('Friends receive invites only through a private relay you both use.');
    });
    it('maps invite-dialog load errors to the inline alert and error toast', async () => {
        const api = new MockApi(0); const notify = vi.fn(); vi.spyOn(api, 'getSocial').mockRejectedValue('IDENTITY_REMOTE: detail');
        mounted = mount(() => React.createElement(InviteDialog, { api, id: 'skycraft', revision: 0, notify, onClose: vi.fn() })); await settle(); mounted.render();
        expect(mounted.html()).toContain('role="alert"');
        expect(notify).toHaveBeenCalledWith('Invites need a key on this PC for now. Your signer app cannot encrypt them yet.', 'error');
    });
    it('keeps the mock friends fixtures', async () => {
        mode.mock = true; const api = new MockApi(0); const fixtures = vi.spyOn(api, 'listFriends');
        mounted = mount(() => React.createElement(InviteDialog, { api, id: 'skycraft', revision: 0, notify: vi.fn(), onClose: vi.fn() })); await settle(); mounted!.render();
        expect(fixtures).toHaveBeenCalledOnce(); expect(mounted!.html()).toContain('Alex'); expect(mounted!.html()).toContain('online ·');
    });
    it.each(['remote', 'read-only'] as const)('does not offer invite actions in the %s dialog', async kind => {
        const api = new MockApi(0); vi.spyOn(api, 'getIdentity').mockResolvedValue({ ...local, kind });
        mounted = mount(() => React.createElement(InviteDialog, { api, id: 'skycraft', revision: 0, notify: vi.fn(), onClose: vi.fn() })); await settle(); mounted!.render();
        expect(mounted!.button('Send invite')).toBeUndefined(); expect(text(mounted!.tree())).toContain(kind === 'remote' ? 'Invites need a key on this PC for now.' : 'Watch-only:');
    });
    it.each(['local', 'remote', 'read-only', null] as const)('shows the package Invite button only for local identity: %s', async kind => {
        vi.stubGlobal('document', {}); const api = new MockApi(0); vi.spyOn(api, 'getIdentity').mockResolvedValue(kind ? { ...local, kind } : null);
        const invite = vi.fn(); mounted = mount(() => React.createElement(PackageScreen, { api, id: 'skycraft', revision: 0, autoPlay: false, back: vi.fn(), invite, tip: vi.fn(), refresh: vi.fn(), notify: vi.fn() })); await settle(); mounted!.render();
        expect(Boolean(mounted!.button('Invite'))).toBe(kind === 'local');
        if (kind === 'local') { mounted!.click('Invite'); expect(invite).toHaveBeenCalledOnce(); }
    });
    it.each([false, true])('places Invites after Friends on Play together in mode mock=%s', mock => {
        mode.mock = mock; const api = new MockApi(0);
        mounted = mount(() => React.createElement(PlayTogether, { api, revision: 0, open: vi.fn(), notify: vi.fn() }));
        const html = mounted.html(); expect(html.indexOf('aria-label="Invites"')).toBeGreaterThan(html.indexOf('aria-label="Friends"'));
    });
});

describe('mock mode complete invite flow', () => {
    it('invites, accepts, sends details, becomes joinable and marks joined', async () => {
        mode.mock = true;
        const api = new MockApi(0); const send = vi.spyOn(api, 'sendInvite');
        mounted = mount(() => React.createElement(InviteDialog, { api, id: 'skycraft', revision: 0, notify: vi.fn(), onClose: vi.fn() })); await settle(); mounted.render();
        mounted.checkFriend('Alex'); mounted.render(); mounted.click('Send invite'); await settle();
        const sent = await send.mock.results[0]!.value; expect(sent.invite.state).toBe('invited');
        // Explicit synthetic peer delivery at each boundary; the mock never accepts for the player.
        const incoming = inviteFixtures(now()); incoming.hosted = []; incoming.received = [{ ...incoming.received[0]!, inviteId: sent.invite.inviteId }];
        reset(); const guest = new MockApi(0, { invites: incoming }); const launch = vi.spyOn(guest, 'launch');
        mounted = mount(() => React.createElement(Invites, { api: guest, revision: 0, open: vi.fn(), notify: vi.fn() })); await settle(); mounted.render();
        mounted.click('Accept'); await settle(); mounted.render(); expect(text(mounted.tree())).toContain('Waiting for Alex to send join details');
        const hostBook: InviteLists = { hosted: [{ ...sent.invite, state: 'accepted' }], received: [] };
        reset(); const host = new MockApi(0, { invites: hostBook }); const details = vi.spyOn(host, 'sendJoinDetails');
        mounted = mount(() => React.createElement(JoinDetailsDialog, { api: host, inviteId: sent.invite.inviteId, name: 'Alex', sent: vi.fn(), onClose: vi.fn(), notify: vi.fn() }));
        mounted.change('Game link', 'game.example/world'); mounted.render(); mounted.submit(); await settle();
        expect((await details.mock.results[0]!.value).invite.state).toBe('sessionSent');
        incoming.received[0]!.state = { state: 'joinable', descriptor: descriptor({ kind: 'game-link', value: 'game.example/world' }), sessionExpiresAt: now() + 3600 };
        reset(); const readyGuest = new MockApi(0, { invites: incoming }); readyGuest.setScenario('installed', 'normal');
        mounted = mount(() => React.createElement(Invites, { api: readyGuest, revision: 0, open: vi.fn(), notify: vi.fn() })); await settle(); mounted.render();
        expect(text(mounted.tree())).toContain('Ready to join'); expect(text(mounted.tree())).toContain('game.example/world');
        mounted.click('Mark as joined'); await settle(); mounted.render(); expect((await readyGuest.getInvites()).received[0]!.state.state).toBe('joined'); expect(launch).not.toHaveBeenCalled();
    });
});

describe('hostile counterparty strings', () => {
    it('renders a package id that names an Object.prototype member as plain text', async () => {
        for (const id of ['__proto__', 'constructor', 'toString', 'hasOwnProperty']) {
            reset();
            const book = receivedBook({ state: 'pending' }); book.received[0]!.packageId = id;
            await panel(book);
            expect(text(mounted!.tree())).toContain(`invited you to ${id}`);
        }
    });
    it('shows direction overrides and invisible characters in game links as escapes', () => {
        const spoof = '\u202Eelpmaxe.detsurt\u202C';
        expect(visibleText(spoof)).toBe('\\u{202E}elpmaxe.detsurt\\u{202C}');
        expect(joinText({ kind: 'game-link', value: 'a\u200Bb\u2066c\u2069\uFEFF' })).toBe('a\\u{200B}b\\u{2066}c\\u{2069}\\u{FEFF}');
        expect(joinText({ kind: 'game-link', value: 'play.example/join?x=1' })).toBe('play.example/join?x=1');
    });
    it('renders the escaped game link in a joinable invite', async () => {
        await panel(receivedBook({ state: 'joinable', descriptor: descriptor({ kind: 'game-link', value: '\u202Eelpmaxe.detsurt' }), sessionExpiresAt: now() + 600 }, { status: 'ready' }));
        expect(text(mounted!.tree())).toContain('\\u{202E}elpmaxe.detsurt');
        expect(text(mounted!.tree())).not.toContain('\u202E');
    });
});

describe('BO2Rust lobby invites (ports-m4.md slice 2)', () => {
    const lobby: Join = { kind: 'port-lobby', host: '192.168.1.20', port: 52144 };
    function lobbyBook(compat: Compat): InviteLists {
        const book = receivedBook({ state: 'joinable', descriptor: { ...descriptor(lobby), packageId: 'bo2rust', packageVersion: '0.1.0' }, sessionExpiresAt: now() + 3600 }, compat);
        book.received[0]!.packageId = 'bo2rust'; book.received[0]!.packageVersion = '0.1.0'; return book;
    }
    it('a ready lobby shows only where to join, confirms, starts the join and opens the BO2Rust page', async () => {
        const { api, open } = await panel(lobbyBook({ status: 'ready' }));
        const joinPort = vi.spyOn(api, 'joinPort').mockResolvedValue({ package: 'bo2rust', sessionId: 's-3', op: 'join', state: 'admitted', server: '192.168.1.20:52144', inviteId: '3'.repeat(32) });
        const markJoined = vi.spyOn(api, 'markJoined');
        expect(text(mounted!.tree())).toContain('is hosting a lobby');
        expect(text(mounted!.tree())).toContain('192.168.1.20:52144');
        // No manual address tools and no self-reported join for a lobby nosblox joins itself.
        expect(mounted!.button('Check connection')).toBeUndefined(); expect(mounted!.button('Mark as joined')).toBeUndefined();
        const dialog = () => elements(mounted!.tree()).find(el => el.type === PortJoinDialog);
        mounted!.click('Join'); await settle(); mounted!.render();
        expect(dialog()).toBeDefined(); expect(joinPort).not.toHaveBeenCalled();
        // Nothing runs on this PC: the dialog says the game window opens first.
        expect(dialog()!.props.running).toBe(false);
        (dialog()!.props.cancel as () => void)(); mounted!.render(); expect(dialog()).toBeUndefined(); expect(joinPort).not.toHaveBeenCalled();
        mounted!.click('Join'); await settle(); mounted!.render();
        (dialog()!.props.confirm as () => void)(); await settle(); mounted!.render();
        expect(dialog()).toBeUndefined();
        expect(joinPort).toHaveBeenCalledExactlyOnceWith('3'.repeat(32), { confirmed: true, diagOp: expect.stringMatching(/^ui-/) });
        expect(open).toHaveBeenCalledExactlyOnceWith('bo2rust'); expect(markJoined).not.toHaveBeenCalled();
    });
    it('an open BO2Rust page follows a join started from Invites (JF7: it stayed on Play)', async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        mounted = mount(() => React.createElement(PortSetup, { api, id: PORT_ID, notify: vi.fn() })); await settle(); mounted.render();
        const page = () => (elements(mounted!.tree()).find(el => el.type === PortSection)!.props as { port: { phase: PortPhase; view: PortView } }).port;
        expect(page().phase).toBeNull(); expect(page().view.status.session.running).toBe(false);
        // Invites starts the join and opens this page, which is already open.
        const joined = api.joinPort(invite.inviteId, { confirmed: true });
        mounted.render();
        expect(page().phase).toBe('joining');
        await joined; await settle(); mounted.render(); await settle(); mounted.render();
        expect(page().phase).toBeNull();
        // SD13: the join opened this PC's own lobby, then moved its window into the friend's.
        expect(page().view.status.session).toMatchObject({ running: true, kind: 'host', connection: { state: 'remote' } });
    });
    it('SD13: with this PC hosting its own lobby, the dialog says the window moves and the lobby stays open', async () => {
        const { api, open, notify } = await panel(lobbyBook({ status: 'ready' }));
        api.setPortScenario('ready');
        await api.hostPort(PORT_ID, { confirmed: true });
        const joinPort = vi.spyOn(api, 'joinPort').mockResolvedValue({ package: 'bo2rust', sessionId: 's-3', op: 'join', state: 'admitted', server: '192.168.1.20:52144', inviteId: '3'.repeat(32) });
        const dialog = () => elements(mounted!.tree()).find(el => el.type === PortJoinDialog);
        mounted!.click('Join'); await settle(); mounted!.render();
        expect(dialog()!.props.running).toBe(true);
        expect(renderToStaticMarkup(dialog()!)).toContain('its window moves into their lobby. Your own lobby stays open');
        (dialog()!.props.confirm as () => void)(); await settle(); mounted!.render();
        expect(joinPort).toHaveBeenCalledExactlyOnceWith('3'.repeat(32), { confirmed: true, diagOp: expect.stringMatching(/^ui-/) });
        expect(open).toHaveBeenCalledExactlyOnceWith('bo2rust');
        expect(notify).not.toHaveBeenCalledWith(expect.anything(), 'error');
    });
    it('SD13: both pressed Play: a join moves the running window, and Back to my lobby returns it', async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        await api.hostPort(PORT_ID, { confirmed: true });
        const stop = vi.spyOn(api, 'stopPort');
        await expect(api.joinPort(invite.inviteId, { confirmed: true })).resolves.toMatchObject({ inviteId: invite.inviteId, op: 'join', state: 'admitted' });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'host', id: 'example-session-2', connection: { state: 'remote' } });
        await expect(api.switchPort(PORT_ID, 'home')).resolves.toMatchObject({ op: 'home', state: 'admitted' });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'host', connection: { state: 'own' } });
        expect(stop).not.toHaveBeenCalled();
    });
    it('SD13: a Join while the Play of this PC is still opening waits for it, then moves its window', async () => {
        const api = new MockApi(0, { now: () => 1_000_000 });
        api.setPortScenario('ready');
        const invite = (await api.getInvites()).received.find(entry => entry.packageId === PORT_ID)!;
        let release!: () => void;
        const opening = new Promise<void>(resolve => { release = resolve; });
        const wait = vi.spyOn(api as unknown as { wait: () => Promise<void> }, 'wait').mockImplementationOnce(() => opening);
        const hosting = api.hostPort(PORT_ID, { confirmed: true }).catch((e: unknown) => e);
        expect(api.portTask(PORT_ID)).toMatchObject({ kind: 'hosting', running: true });
        const stop = vi.spyOn(api, 'stopPort');
        const joined = api.joinPort(invite.inviteId, { confirmed: true });
        await settle();
        expect(stop).not.toHaveBeenCalled();
        release(); await hosting;
        await expect(joined).resolves.toMatchObject({ package: 'bo2rust', inviteId: invite.inviteId });
        expect((await api.getPortStatus(PORT_ID)).session).toMatchObject({ running: true, kind: 'host', connection: { state: 'remote' } });
        wait.mockRestore();
    });
    it('a join refusal that never reached the BO2Rust page is shown, not dropped (PORT_BUSY)', async () => {
        const { api, notify } = await panel(lobbyBook({ status: 'ready' }));
        vi.spyOn(api, 'joinPort').mockRejectedValue(new Error('PORT_BUSY: BO2Rust is still busy. Wait for it to finish.'));
        mounted!.click('Join'); await settle(); mounted!.render();
        (elements(mounted!.tree()).find(el => el.type === PortJoinDialog)!.props.confirm as () => void)(); await settle();
        expect(notify).toHaveBeenCalledWith(expect.stringContaining('BO2Rust is still busy'), 'error');
    });
    it('a lobby this PC cannot join yet offers setup, never Join', async () => {
        const { api, open } = await panel(lobbyBook({ status: 'installRequired' }));
        const joinPort = vi.spyOn(api, 'joinPort');
        expect(text(mounted!.tree())).toContain('Install required');
        expect(mounted!.button('Join')).toBeUndefined();
        const setup = elements(mounted!.tree()).find(el => el.type === 'button' && text(el).startsWith('Set up '))!;
        (setup.props.onClick as () => void)(); expect(open).toHaveBeenCalledExactlyOnceWith('bo2rust'); expect(joinPort).not.toHaveBeenCalled();
    });
    it('an accepted BO2Rust invite you sent says details go automatically and offers no join-details dialog', async () => {
        const book = inviteFixtures(now()); book.received = [];
        book.hosted = [{ ...book.hosted[1]!, packageId: 'bo2rust', packageVersion: '0.1.0', packageSha256: null }];
        await panel(book);
        expect(text(mounted!.tree())).toContain('accepted. Join details are sent automatically while you host.');
        expect(mounted!.button('Send join details')).toBeUndefined(); expect(mounted!.button('Revoke')).toBeDefined();
    });
});
describe('PortJoinDialog', () => {
    it('says what happens before any window opens', () => {
        const html = renderToStaticMarkup(React.createElement(PortJoinDialog, { name: 'Alex', confirm: () => {}, cancel: () => {} }));
        expect(html).toContain('Join Alex&#x27;s BO2Rust lobby?');
        expect(html).toContain('opens your game window first (about 1–2 minutes)');
        expect(html).toContain('You don&#x27;t type an address or code.');
        expect(html).not.toContain('closes');
        const running = renderToStaticMarkup(React.createElement(PortJoinDialog, { name: 'Alex', confirm: () => {}, cancel: () => {}, running: true }));
        expect(running).toContain('Your BO2Rust game keeps running: its window moves into their lobby. Your own lobby stays open');
        expect(running).not.toContain('closes');
    });
});
// S7.2b F3: SIGNAL_CLOCK_BEHIND offers a confirmed signaling clock reset, then a fresh sync.
describe('signaling clock reset (F3)', () => {
    const clockError = 'SIGNAL_CLOCK_BEHIND: Your PC clock (1700000000 seconds since Unix epoch) is more than 5 minutes behind the saved signaling time (1700000900 seconds since Unix epoch). Check the clock, then confirm a signaling clock reset, or wait for the clock to catch up. Nothing was sent or synced.';
    const behind = async () => {
        const opened = await panel(receivedBook({ state: 'pending' }));
        opened.sync.mockRejectedValueOnce(clockError); mounted!.click('Sync'); await settle(); mounted!.render();
        return opened;
    };
    it('shows the refusal where invite errors appear, with both times and the reset action', async () => {
        const { notify } = await behind();
        const page = text(mounted!.tree());
        expect(page).toContain(clockResetMessage); expect(notify).toHaveBeenCalledWith(clockResetMessage, 'error');
        expect(page).toContain(clockResetTexts.times(new Date(1700000000_000).toLocaleString(), new Date(1700000900_000).toLocaleString()));
        expect(mounted!.button(clockResetTexts.action)).toBeDefined();
        expect(mounted!.button(clockResetTexts.confirm)).toBeUndefined();
    });
    it('offers no reset for other errors', async () => {
        const { sync } = await panel(receivedBook({ state: 'pending' }));
        sync.mockRejectedValueOnce('RELAY_UNREACHABLE: detail'); mounted!.click('Sync'); await settle(); mounted!.render();
        expect(mounted!.button(clockResetTexts.action)).toBeUndefined();
    });
    it('asks first; Cancel resets nothing', async () => {
        const { api } = await behind();
        const reset = vi.spyOn(api, 'resetSignalClockFloor');
        mounted!.click(clockResetTexts.action); mounted!.render();
        expect(text(mounted!.tree())).toContain(clockResetTexts.body);
        expect(clockResetTexts.body).toBe('Use this only after you fixed your PC clock. Messages you already received stay received.');
        mounted!.click(clockResetTexts.cancel); await settle(); mounted!.render();
        expect(reset).not.toHaveBeenCalled();
        expect(mounted!.button(clockResetTexts.confirm)).toBeUndefined(); expect(mounted!.button(clockResetTexts.action)).toBeDefined();
    });
    it('a confirmed reset calls the host once with true, then syncs and clears the refusal', async () => {
        const { api, sync, notify } = await behind();
        const reset = vi.spyOn(api, 'resetSignalClockFloor').mockResolvedValue();
        const before = sync.mock.calls.length;
        mounted!.click(clockResetTexts.action); mounted!.render();
        mounted!.click(clockResetTexts.confirm); await settle(); mounted!.render();
        expect(reset).toHaveBeenCalledExactlyOnceWith(true);
        expect(sync.mock.calls.length).toBe(before + 1);
        expect(notify).toHaveBeenCalledWith(clockResetTexts.done, 'success');
        expect(mounted!.button(clockResetTexts.action)).toBeUndefined();
        expect(text(mounted!.tree())).not.toContain(clockResetMessage);
    });
    it('a busy refusal says so in its own words and keeps the action for a retry', async () => {
        const { api, sync } = await behind();
        vi.spyOn(api, 'resetSignalClockFloor').mockRejectedValue('SIGNAL_FLOW: Signaling is busy. Try resetting its clock again when it finishes.');
        const before = sync.mock.calls.length;
        mounted!.click(clockResetTexts.action); mounted!.render();
        mounted!.click(clockResetTexts.confirm); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain(clockResetTexts.busy);
        expect(sync.mock.calls.length).toBe(before);
        expect(mounted!.button(clockResetTexts.action)).toBeDefined();
    });
    it('mock path: the clock-behind preview refuses sync until the confirmed reset', async () => {
        const api = new MockApi(0); api.setSignalScenario('clock-behind');
        expect((await api.getIdentity())?.kind).toBe('local');
        await expect(api.syncInvites()).rejects.toThrow(/^SIGNAL_CLOCK_BEHIND:/);
        mounted = mount(() => React.createElement(Invites, { api, revision: 0, open: vi.fn(), notify: vi.fn() })); await settle(); mounted.render();
        expect(mounted.button(clockResetTexts.action)).toBeDefined();
        mounted.click(clockResetTexts.action); mounted.render();
        mounted.click(clockResetTexts.confirm); await settle(); mounted.render();
        expect(mounted.button(clockResetTexts.action)).toBeUndefined();
        await expect(api.syncInvites()).resolves.toBeDefined();
    });
    it('the desktop app sends signal_reset_clock_floor with confirmed true and keeps host errors verbatim', async () => {
        const invoke = vi.fn(async () => null);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        await new TauriApi().resetSignalClockFloor(true);
        expect(invoke).toHaveBeenCalledExactlyOnceWith('signal_reset_clock_floor', { confirmed: true });
        invoke.mockRejectedValueOnce('SIGNAL_FLOW: Signaling is busy.');
        await expect(new TauriApi().resetSignalClockFloor(true)).rejects.toThrow('SIGNAL_FLOW: Signaling is busy.');
    });
});

describe('LX5: join details and Join on the BO2Rust page', () => {
    const lobbyJoin: Join = { kind: 'port-lobby', host: '192.168.1.20', port: 52144 };
    function portBook(state: ReceivedInvite['state']): InviteLists {
        const book = receivedBook(state, { status: 'ready' });
        book.received[0]!.packageId = 'bo2rust'; book.received[0]!.packageVersion = '0.1.0';
        return book;
    }
    const joinable = (): ReceivedInvite['state'] => ({ state: 'joinable', descriptor: { ...descriptor(lobbyJoin), packageId: 'bo2rust', packageVersion: '0.1.0' }, sessionExpiresAt: now() + 3600 });
    async function page(book: InviteLists) {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        const getInvites = vi.spyOn(api, 'getInvites').mockResolvedValue(book);
        const listeners: (() => void)[] = [];
        (api as LauncherApi).onInvitesChanged = (listener: () => void) => { listeners.push(listener); return () => { listeners.splice(listeners.indexOf(listener), 1); }; };
        const notify = vi.fn();
        mounted = mount(() => React.createElement(LobbyInvites, { api, notify })); await settle(); mounted.render();
        return { api, getInvites, listeners, notify };
    }
    it('after Accept the page says it waits, and Join appears there when the backend says the details arrived', async () => {
        const { getInvites, listeners } = await page(portBook({ state: 'accepted' }));
        expect(text(mounted!.tree())).toContain('lobby details…');
        expect(mounted!.button('Join')).toBeUndefined();
        expect(listeners).toHaveLength(1);
        getInvites.mockResolvedValue(portBook(joinable()));
        listeners[0]!(); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain('is hosting a lobby');
        expect(mounted!.button('Join')).toBeDefined();
        mounted!.unmount(); expect(listeners).toHaveLength(0);
    });
    it('lists friends\' lobbies newest first, each with its send time and a named Join', async () => {
        const book = portBook(joinable()); const at = now();
        // Another friend's lobby (one from the same host would be replaced: see the next test).
        const older: ReceivedInvite = { ...book.received[0]!, inviteId: '9'.repeat(32), host: 'e'.repeat(64), hostNpub: 'npub1otherfriendexample', expiresAt: at + INVITE_TTL_SECS - 600, state: { state: 'accepted' } };
        book.received[0]!.expiresAt = at + INVITE_TTL_SECS - 120;
        book.received.push(older);
        await page(book);
        const rows = elements(mounted!.tree()).filter(el => el.type === 'li');
        expect(rows.map(row => text(row).includes('is hosting a lobby'))).toEqual([true, false]);
        expect(text(rows[0]!)).toContain('Invited 2 min ago'); expect(text(rows[1]!)).toContain('Invited 10 min ago');
        expect(mounted!.html()).toContain(`title="${exactTime(at - 120)}"`);
        expect(elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Join')!.props['aria-label']).toMatch(/^Join .+'s lobby$/);
    });
    // Emma, 2026-11-30, 8 GB Mac: "Mac 24GB is hosting a lobby · invited today 04:06 AM · Update required:
    // installed e6daf321, wanted 7cbe7024 · Finish the steps on this page to join", for a lobby that host
    // had replaced after a restart.
    it('drops a lobby once its host sent a newer invite, and never asks to update for it', async () => {
        const at = now();
        const stale: ReceivedInvite = { ...portBook(joinable()).received[0]!, inviteId: '5'.repeat(32), expiresAt: at + INVITE_TTL_SECS - 3 * 3600,
            packageVersion: '7cbe7024', compat: { status: 'updateRequired', installed: 'e6daf321', wanted: '7cbe7024' } };
        const fresh = (state: ReceivedInvite['state']): ReceivedInvite => ({ ...stale, inviteId: '6'.repeat(32), expiresAt: at + INVITE_TTL_SECS - 60, packageVersion: 'e6daf321', state, compat: { status: 'ready' } });
        // Negative control: alone, the old lobby shows with its update hint.
        expect(currentLobbies([stale]).map(invite => invite.inviteId)).toEqual(['5'.repeat(32)]);
        // The host's newer invite still waits for Accept (Play together): the old lobby is gone.
        const book: InviteLists = { hosted: [], received: [stale, fresh({ state: 'pending' })] };
        await page(book);
        expect(text(mounted!.tree())).toBe('');
        expect(mounted!.html()).not.toContain('Update required');
        // Once accepted and joinable, only the newer lobby is listed, with its named Join.
        mounted!.unmount();
        await page({ hosted: [], received: [stale, fresh(joinable())] });
        const rows = elements(mounted!.tree()).filter(el => el.type === 'li');
        expect(rows).toHaveLength(1);
        expect(mounted!.html()).not.toContain('Update required');
        expect(elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Join')!.props['aria-label']).toMatch(/^Join .+'s lobby$/);
        // The same rule in Play together: the replaced lobby moves to Earlier.
        const arranged = arrangeReceived([stale, fresh(joinable())], at);
        expect(arranged.current.map(invite => invite.inviteId)).toEqual(['6'.repeat(32)]);
        expect(arranged.earlier.map(({ invite, label }) => [invite.inviteId, label])).toEqual([['5'.repeat(32), supersededText]]);
        // Another friend's lobby, or another game from the same friend, replaces nothing.
        const otherHost = { ...fresh(joinable()), host: 'e'.repeat(64) };
        const otherGame = { ...fresh({ state: 'pending' }), packageId: 'skycraft' };
        expect(currentLobbies([stale, otherHost, otherGame]).map(invite => invite.inviteId)).toEqual(['5'.repeat(32), '6'.repeat(32)]);
    });
    it('drops a lobby whose join details expired, at the next render', () => {
        const lobby = portBook(joinable()).received[0]!;
        const end = (lobby.state as { sessionExpiresAt: number }).sessionExpiresAt;
        expect(currentLobbies([lobby], (end - 1) * 1000)).toHaveLength(1);
        expect(currentLobbies([lobby], end * 1000)).toHaveLength(0);
    });
    it('re-reads the book every 30 s when no invite waits for details', async () => {
        vi.useFakeTimers();
        const { getInvites } = await page(portBook(joinable()));
        const first = getInvites.mock.calls.length;
        await vi.advanceTimersByTimeAsync(LOBBY_READ_MS); await settle();
        expect(getInvites.mock.calls.length).toBe(first);
        await vi.advanceTimersByTimeAsync(LOBBY_IDLE_READ_MS - LOBBY_READ_MS); await settle();
        expect(getInvites.mock.calls.length).toBe(first + 1);
    });
    it('without the event, the page re-reads the local book every 5 s while it waits', async () => {
        vi.useFakeTimers();
        const { getInvites } = await page(portBook({ state: 'accepted' }));
        const first = getInvites.mock.calls.length;
        getInvites.mockResolvedValue(portBook(joinable()));
        await vi.advanceTimersByTimeAsync(LOBBY_READ_MS); await settle(); mounted!.render();
        expect(getInvites.mock.calls.length).toBeGreaterThan(first);
        expect(mounted!.button('Join')).toBeDefined();
    });
    it('Join on the page asks first, says the running game moves, and starts the join without leaving', async () => {
        const { api } = await page(portBook(joinable()));
        api.setPortScenario('ready');
        await api.hostPort(PORT_ID, { confirmed: true });
        const joinPort = vi.spyOn(api, 'joinPort').mockResolvedValue({ package: 'bo2rust', sessionId: 's-3', op: 'join', state: 'admitted', server: '192.168.1.20:52144', inviteId: '3'.repeat(32) });
        const dialog = () => elements(mounted!.tree()).find(el => el.type === PortJoinDialog);
        mounted!.click('Join'); await settle(); mounted!.render();
        expect(dialog()!.props.running).toBe(true);
        expect(joinPort).not.toHaveBeenCalled();
        (dialog()!.props.confirm as () => void)(); await settle(); mounted!.render();
        expect(joinPort).toHaveBeenCalledExactlyOnceWith('3'.repeat(32), { confirmed: true, diagOp: expect.stringMatching(/^ui-/) });
        expect(dialog()).toBeUndefined();
    });
    it('shows nothing for other packages, ended invites or expired lobbies', async () => {
        expect(lobbyInvite(portBook({ state: 'accepted' }).received[0]!)).toBe(true);
        expect(lobbyInvite(portBook(joinable()).received[0]!)).toBe(true);
        expect(lobbyInvite(receivedBook({ state: 'accepted' }).received[0]!)).toBe(false);
        expect(lobbyInvite(portBook({ state: 'revoked' }).received[0]!)).toBe(false);
        const late = portBook(joinable()).received[0]!;
        expect(lobbyInvite(late, ((late.state as { sessionExpiresAt: number }).sessionExpiresAt + 1) * 1000)).toBe(false);
        await page(portBook({ state: 'declined' }));
        expect(text(mounted!.tree())).toBe('');
    });
    it('shows cached invites and starts syncing while optional labels are still loading', async () => {
        const book = receivedBook({ state: 'pending' });
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        vi.spyOn(api, 'getInvites').mockResolvedValue(book);
        vi.spyOn(api, 'getSocial').mockImplementation(() => new Promise(() => {}));
        vi.spyOn(api, 'listCatalog').mockImplementation(() => new Promise(() => {}));
        const sync = vi.spyOn(api, 'syncInvites').mockResolvedValue(report(book));
        mounted = mount(() => React.createElement(Invites, { api, revision: 0, open: vi.fn(), notify: vi.fn() }));
        await settle(); mounted.render();
        expect(text(mounted.tree())).toContain('invited you to');
        expect(text(mounted.tree())).not.toContain('Loading invites');
        expect(sync).toHaveBeenCalledTimes(1);
    });
    it('the Invites list re-reads the book when the backend says it changed', async () => {
        const book = receivedBook({ state: 'accepted' });
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        const getInvites = vi.spyOn(api, 'getInvites').mockResolvedValue(book);
        vi.spyOn(api, 'syncInvites').mockResolvedValue(report(book));
        const listeners: (() => void)[] = [];
        (api as LauncherApi).onInvitesChanged = (listener: () => void) => { listeners.push(listener); return () => {}; };
        mounted = mount(() => React.createElement(Invites, { api, revision: 0, open: vi.fn(), notify: vi.fn() })); await settle(); mounted.render();
        const calls = getInvites.mock.calls.length;
        getInvites.mockResolvedValue(receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() + 3600 }, { status: 'ready' }));
        listeners.forEach(listener => listener()); await settle(); mounted.render();
        expect(getInvites.mock.calls.length).toBe(calls + 1);
        expect(text(mounted.tree())).not.toContain('Waiting for');
    });
    it.each(['newer sync', 'newer event', 'event started during an older sync', 'identity reload'])('keeps the current invite book when reads overlap (%s)', async source => {
        const waiting = receivedBook({ state: 'accepted' });
        const joinable = receivedBook({ state: 'joinable', descriptor: descriptor(), sessionExpiresAt: now() + 3600 }, { status: 'ready' });
        const api = new MockApi(0);
        const identity = vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        const getInvites = vi.spyOn(api, 'getInvites').mockResolvedValue(waiting);
        const sync = vi.spyOn(api, 'syncInvites').mockResolvedValue(report(waiting));
        let changed = () => {};
        (api as LauncherApi).onInvitesChanged = listener => { changed = listener; return () => {}; };
        let revision = 0;
        mounted = mount(() => React.createElement(Invites, { api, revision, open: vi.fn(), notify: vi.fn() }));
        await settle(); mounted.render();
        expect(text(mounted.tree())).toContain('Waiting for');

        let resolveOld!: (book: InviteLists) => void;
        const old = new Promise<InviteLists>(resolve => { resolveOld = resolve; });
        if (source === 'event started during an older sync') {
            sync.mockImplementationOnce(async () => report(await old));
            mounted.click('Sync');
            let resolveNew!: (book: InviteLists) => void;
            getInvites.mockImplementationOnce(() => new Promise(resolve => { resolveNew = resolve; }));
            changed();
            resolveOld(waiting);
            await settle(); mounted.render();
            expect(text(mounted.tree())).toContain('Waiting for');
            resolveNew(joinable);
            await settle(); mounted.render();
            expect(mounted.button('Open SkyCraft')).toBeDefined();
            return;
        }
        getInvites.mockImplementationOnce(() => old);
        changed();
        if (source === 'identity reload') {
            const empty: InviteLists = { hosted: [], received: [] };
            identity.mockResolvedValue({ ...local, pubkey: 'a'.repeat(64) });
            getInvites.mockResolvedValue(empty);
            sync.mockResolvedValue(report(empty));
            revision++;
            mounted.render(); await settle(); mounted.render();
            resolveOld(joinable);
            await settle(); mounted.render();
            expect(text(mounted.tree())).toContain('No invites yet.');
            expect(mounted.button('Open SkyCraft')).toBeUndefined();
            return;
        }
        if (source === 'newer sync') {
            sync.mockResolvedValue(report(joinable));
            mounted.click('Sync');
        } else {
            getInvites.mockResolvedValue(joinable);
            changed();
        }
        await settle(); mounted.render();
        expect(mounted.button('Open SkyCraft')).toBeDefined();

        resolveOld(waiting);
        await settle(); mounted.render();
        expect(mounted.button('Open SkyCraft')).toBeDefined();
        expect(text(mounted.tree())).not.toContain('Waiting for');
    });
    it('while a confirmed join closes the own lobby, the controls say joining, not "In your lobby"', async () => {
        const api = new MockApi(0); api.setPortScenario('ready');
        await api.hostPort(PORT_ID, { confirmed: true });
        const view: PortView = { status: await api.getPortStatus(PORT_ID), folders: await api.getPortFolders(PORT_ID) };
        expect(view.status.session).toMatchObject({ running: true, kind: 'host' });
        const html = renderToStaticMarkup(React.createElement(PortPlayControls, { view, phase: 'joining', devMode: false, play: vi.fn(), test: vi.fn(), stop: vi.fn() }));
        expect(html).toContain('Joining your friend');
        expect(html).not.toContain('In your lobby');
        expect(sessionText({ running: true, kind: 'join', id: 's', address: null, join: { state: 'joining' } } as never)).toBe('Connecting to your friend… Building the world can take 1–2 minutes.');
    });
});

// Emma, 2026-11-30: "There's also no way to determine like which invite came before. Like there's no timestamp."
import { INVITE_TTL_SECS, arrangeHosted, arrangeReceived, exactTime, expiresSoon, relativeTime, supersededText } from '../src/components/inviteTimes';
import { friendFixtures } from '../src/api/fixtures';
import { shortNpub } from '../src/api/socialMapping';
import type { HostedInvite } from '../src/api/types';
describe('invite times, order and history', () => {
    const clock = (date: Date) => date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    const stranger = { id: 'e'.repeat(64), npub: 'npub1strangerexamplekey9x2q' };
    /** A received invite sent `ago` seconds before `at`, from a friend fixture (index) or the stranger (-1). */
    const got = (id: string, ago: number, at: number, state: ReceivedInvite['state'] = { state: 'pending' }, host = 0, packageId = 'skycraft'): ReceivedInvite => {
        const sender = host >= 0 ? friendFixtures[host]! : stranger;
        return { inviteId: id.repeat(32), host: sender.id, hostNpub: sender.npub, packageId, packageVersion: '0.1.2', packageSha256: null, note: null, expiresAt: at - ago + INVITE_TTL_SECS, state, compat: null };
    };
    const sent = (id: string, ago: number, at: number, state: HostedInvite['state'] = 'invited'): HostedInvite => ({
        inviteId: id.repeat(32), invitee: friendFixtures[0]!.id, inviteeNpub: friendFixtures[0]!.npub, packageId: 'skycraft', packageVersion: '0.1.2', packageSha256: null,
        createdAt: at - ago, expiresAt: at - ago + INVITE_TTL_SECS, state });

    it('says relative times, never a future one, with the exact local time for the tooltip', () => {
        const at = Math.floor(new Date(2026, 10, 30, 12, 0, 0).getTime() / 1000);
        expect(relativeTime(at - 10, at)).toBe('just now');
        expect(relativeTime(at + 120, at)).toBe('just now');
        expect(relativeTime(at - 240, at)).toBe('4 min ago');
        const earlierToday = new Date(2026, 10, 30, 9, 5); const yesterday = new Date(2026, 10, 29, 21, 14); const lastMonth = new Date(2026, 9, 2, 8, 0);
        expect(relativeTime(earlierToday.getTime() / 1000, at)).toBe(`today ${clock(earlierToday)}`);
        expect(relativeTime(yesterday.getTime() / 1000, at)).toBe(`yesterday ${clock(yesterday)}`);
        expect(relativeTime(lastMonth.getTime() / 1000, at)).toBe(`${lastMonth.toLocaleDateString([], { day: 'numeric', month: 'short' })} ${clock(lastMonth)}`);
        expect(exactTime(at)).toBe(new Date(at * 1000).toLocaleString());
    });
    it('names the expiry only when it is soon', () => {
        expect(expiresSoon(1_000 + 180, 1_000)).toBe('expires in 3 min');
        expect(expiresSoon(1_000 + 30, 1_000)).toBe('expires in less than a minute');
        expect(expiresSoon(1_000 + 7_200, 1_000)).toBe('');
        expect(expiresSoon(1_000, 1_000)).toBe('');
    });
    it('orders newest first and keeps only the newest pending invite per sender and game actionable', () => {
        const at = 1_800_000_000;
        const { current, earlier } = arrangeReceived([
            got('1', 3_600, at), got('2', 60, at), got('3', 600, at, { state: 'revoked' }), got('4', 1_800, at),
            got('5', 7_200, at, { state: 'accepted' }), got('6', 900, at, { state: 'pending' }, 1), got('7', 300, at, { state: 'pending' }, 0, 'bo2rust'),
            got('8', INVITE_TTL_SECS + 5, at),
        ], at);
        expect(current.map(invite => invite.inviteId[0])).toEqual(['2', '7', '6', '5']);
        expect(earlier.map(({ invite, label }) => [invite.inviteId[0], label])).toEqual([
            ['3', 'Revoked'], ['4', supersededText], ['1', supersededText], ['8', 'Expired']]);
        // Sent: an older unanswered invite to the same friend and game is replaced; answered ones stay.
        const hosted = arrangeHosted([sent('a', 600, at), sent('b', 60, at), sent('c', 30, at, 'revoked'), sent('d', 120, at, 'accepted')], at);
        expect(hosted.current.map(invite => invite.inviteId[0])).toEqual(['b', 'd']);
        expect(hosted.earlier.map(({ invite, label }) => [invite.inviteId[0], label])).toEqual([['c', 'Revoked'], ['a', supersededText]]);
        const other = arrangeHosted([sent('e', 600, at, 'accepted'), sent('f', 60, at)], at);
        expect(other.current.map(invite => invite.inviteId[0])).toEqual(['f', 'e']);
    });
    it('shows times, one Accept per sender and game, a closed Earlier group, and names with an npub fallback', async () => {
        const at = now();
        const book: InviteLists = {
            received: [got('1', 3_600, at), got('3', 120, at, { state: 'revoked' }), got('2', 240, at), got('4', 60, at, { state: 'pending' }, -1)],
            hosted: [sent('a', 600, at), sent('b', 60, at)],
        };
        const { api } = await panel(book);
        const response = vi.spyOn(api, 'respondInvite');
        const accepts = elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === 'Accept');
        expect(accepts.map(el => el.props['aria-label'])).toEqual([`Accept ${shortNpub(stranger.npub)}'s invite to SkyCraft`, "Accept Alex Display's invite to SkyCraft"]);
        expect(elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === 'Not now').map(el => el.props['aria-label'])).toContain("Not now: Alex Display's invite to SkyCraft");
        expect(text(mounted!.tree())).toContain(`${shortNpub(stranger.npub)} invited you to SkyCraft`);
        const groups = elements(mounted!.tree()).filter(el => el.type === 'details' && el.props.className === 'invite-earlier');
        expect(groups).toHaveLength(2); expect(groups.map(group => group.props.open)).toEqual([undefined, undefined]);
        expect(text(groups[0]!)).toContain('Earlier (2)');
        expect(text(groups[0]!)).toContain(`SkyCraft · Alex Display · ${supersededText}`); expect(text(groups[0]!)).toContain('SkyCraft · Alex Display · Revoked · 2 min ago');
        const html = mounted!.html();
        expect(html).toContain(`title="${exactTime(at - 240)}"`); expect(html).toContain('>4 min ago</time>');
        // Sent: the newest invite to Alex keeps its time and Revoke; the older unanswered one is replaced.
        const sentRows = elements(mounted!.tree()).filter(el => el.type === 'li' && el.props.className === 'invite-item' && text(el).includes('Waiting for'));
        expect(sentRows.map(row => text(row).includes('1 min ago'))).toEqual([true]);
        expect(elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === 'Revoke').map(el => el.props['aria-label'])).toEqual(['Revoke your invite to Alex Display for SkyCraft']);
        expect(text(groups[1]!)).toContain('Earlier (1)'); expect(text(groups[1]!)).toContain(`SkyCraft · Alex Display · ${supersededText} · 10 min ago`);
        // The newest pending invite from Alex is the one accepted.
        (accepts[1]!.props.onClick as () => void)(); await settle();
        expect(response).toHaveBeenCalledExactlyOnceWith('2'.repeat(32), true, expect.stringMatching(/^ui-/));
    });
    it('shows pending, accepted and expired inbox statuses without expanding history', async () => {
        const at = now();
        await panel({ hosted: [], received: [
            got('1', 120, at), got('2', 240, at, { state: 'accepted' }),
            got('3', INVITE_TTL_SECS + 900, at), got('4', 60, at, { state: 'revoked' }),
        ] });
        const tree = mounted!.tree();
        expect(text(tree)).toContain('Pending · 2 min ago');
        expect(text(tree)).toContain('Accepted · 4 min ago');
        const history = elements(tree).find(el => el.type === 'details' && el.props.className === 'invite-earlier')!;
        expect(history.props.open).toBeUndefined();
        expect(text(elements(history).find(el => el.type === 'summary'))).toBe('Earlier (2) · 1 expired');
        expect(elements(tree).filter(el => el.type === 'button' && text(el) === 'Accept')).toHaveLength(1);
    });
    it('shows only known applicable expiry times in inactive Earlier rows', async () => {
        const at = now();
        const known = { ...got('1', 0, at), expiresAt: at - 300 };
        const sessionExpired = got('2', 120, at, { state: 'joinable', descriptor: descriptor(), sessionExpiresAt: at - 180 });
        // Once normalized, the backend no longer carries the former joinable session deadline.
        const terminal = got('3', 240, at, { state: 'expired' });
        const malformed = { ...got('4', 120, at, { state: 'expired' }), expiresAt: Number.NaN };
        const hosted = { ...sent('5', 0, at, 'expired'), expiresAt: at - 420 };
        const { sync } = await panel({ hosted: [hosted], received: [known, sessionExpired, terminal, malformed] });
        const rows = elements(mounted!.tree()).filter(el => el.type === 'li' && text(el).includes('Expired'));
        expect(rows.map(text)).toEqual(expect.arrayContaining([
            expect.stringContaining('Expired 5 min ago'), expect.stringContaining('Expired 3 min ago'), expect.stringContaining('Expired 7 min ago'),
        ]));
        expect(rows.filter(row => elements(row).some(el => el.type === 'time'))).toHaveLength(3);
        expect(rows.filter(row => elements(row).some(el => el.type === 'button' || el.type === 'a'))).toHaveLength(0);
        expect(mounted!.html()).not.toContain('Invalid Date');
        expect(sync).toHaveBeenCalledOnce();
    });
    it('says when a live invite expires soon', async () => {
        await panel({ received: [got('1', INVITE_TTL_SECS - 180, now())], hosted: [] });
        expect(text(mounted!.tree())).toContain('expires in 3 min');
    });
});

// docs/design/diagnostics.md 3 and 4.8: each invite button is one ui.action whose op the backend logs.
import { pendingDiag, resetDiag } from '../src/diag';
describe('invite buttons as diagnostics records', () => {
    it('Accept and Not now record the invite as corr and pass the same op to the backend', async () => {
        resetDiag();
        const book = inviteFixtures(now()); book.hosted = [];
        const pending = book.received.find(invite => invite.state.state === 'pending')!;
        const { api } = await panel({ received: [pending], hosted: [] });
        const response = vi.spyOn(api, 'respondInvite');
        mounted!.click('Accept'); await settle();
        const accept = pendingDiag().find(record => record.ev === 'ui.action' && record.name === 'accept')!;
        expect(accept).toMatchObject({ corr: pending.inviteId, page: 'together', package: pending.packageId });
        expect(response).toHaveBeenCalledExactlyOnceWith(pending.inviteId, true, accept.op);
        resetDiag();
    });
});

// PC 1, 2026-11-30: with the BO2Rust page open, `port-status bo2rust --json` ran 2-4 times a second,
// often two at once. The page now reads one at a time, polls on a steady clock, and re-reads only
// after a change (an action, or the API's data generation moving on).
import { IDLE_POLL_MS, JOINING_POLL_MS, RUNNING_FALLBACK_MS, RUNNING_POLL_MS } from '../src/components/PortSetup';
describe('Polling: port-status on the BO2Rust page', () => {
    type PortHook = ReturnType<typeof usePortSetup>;
    const probe: { port: PortHook | null } = { port: null };
    function Probe({ api }: { api: LauncherApi }) { probe.port = usePortSetup(api, PORT_ID, vi.fn(), true); return React.createElement('div'); }
    /** A MockApi whose port-status reads the test answers by hand, with a data cache it controls. */
    function setup() {
        const api = new MockApi(0);
        const answers: ((status: Awaited<ReturnType<LauncherApi['getPortStatus']>>) => void)[] = [];
        let status: Awaited<ReturnType<LauncherApi['getPortStatus']>> | null = null;
        const read = vi.spyOn(api, 'getPortStatus').mockImplementation(async () => new Promise(resolve => answers.push(resolve)));
        const listeners: (() => void)[] = [];
        let generation = 0;
        Object.assign(api, { dataGeneration: () => generation, onDataChange: (listener: () => void) => { listeners.push(listener); return () => undefined; } });
        const answer = async (running = false, joining = false) => {
            status ??= await new MockApi(0).getPortStatus(PORT_ID);
            const session = running ? { ...status.session, running: true, kind: joining ? 'join' : 'host', join: joining ? { state: 'joining' } : null } : status.session;
            answers.shift()!({ ...status, session } as never);
            await settle(); mounted!.render(); await settle(); mounted!.render();
        };
        return { api, read, answer, emit: (bump: boolean) => { if (bump) generation += 1; listeners.forEach(listener => listener()); }, pending: () => answers.length };
    }
    it('reads one at a time: requests while one runs make a single read after it', async () => {
        const { api, read, answer, pending } = setup();
        mounted = mount(() => React.createElement(Probe, { api })); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        // Retry, Retry, Retry while the first read runs: no second CLI read at once.
        probe.port!.retry(); probe.port!.retry(); probe.port!.retry(); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        expect(pending()).toBe(1);
        await answer();
        expect(read).toHaveBeenCalledTimes(2);
        await answer();
        expect(read).toHaveBeenCalledTimes(2);
        expect(probe.port!.checking).toBe(false);
    });
    it('polls quietly every 30 s when idle, 5 s while a session runs and 3 s while joining (a host without session events)', async () => {
        vi.useFakeTimers();
        const { api, read, answer } = setup();
        // A host that sends no session-changed event keeps the page's own 5 s read while a session runs.
        Object.assign(api, { onSessionChanged: undefined });
        mounted = mount(() => React.createElement(Probe, { api })); await settle();
        await answer();
        expect([IDLE_POLL_MS, RUNNING_POLL_MS, JOINING_POLL_MS]).toEqual([30_000, 5_000, 3_000]);
        await vi.advanceTimersByTimeAsync(RUNNING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        await vi.advanceTimersByTimeAsync(IDLE_POLL_MS - RUNNING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(2);
        // A poll never shows "Checking…": Play stays usable while it reads.
        expect(probe.port!.checking).toBe(false);
        await answer(true);
        await vi.advanceTimersByTimeAsync(RUNNING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(3);
        await answer(true, true);
        await vi.advanceTimersByTimeAsync(JOINING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(4);
    });
    it('SL4: with session-changed events, a running session is read every 30 s only (the watcher reports changes)', async () => {
        vi.useFakeTimers();
        const { api, read, answer } = setup();
        mounted = mount(() => React.createElement(Probe, { api })); await settle();
        await answer(true);
        expect(RUNNING_FALLBACK_MS).toBe(30_000);
        await vi.advanceTimersByTimeAsync(RUNNING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        // The event reads at once, quietly.
        (api as MockApi).emitSessionChanged(); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(2);
        expect(probe.port!.checking).toBe(false);
        await answer(true);
        await vi.advanceTimersByTimeAsync(RUNNING_FALLBACK_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(3);
        // Join progress also comes from the watcher when the backend has events.
        await answer(true, true);
        await vi.advanceTimersByTimeAsync(JOINING_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(3);
        (api as MockApi).emitSessionChanged(); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(4);
    });
    it('does not poll while an action runs; its end re-reads', async () => {
        vi.useFakeTimers();
        const { api, read, answer } = setup();
        mounted = mount(() => React.createElement(Probe, { api })); await settle();
        await answer();
        let built: () => void = () => undefined;
        vi.spyOn(api, 'preparePort').mockImplementation(() => new Promise(resolve => { built = () => resolve({} as never); }));
        probe.port!.actions.build(); mounted.render(); await settle(); mounted.render();
        expect(probe.port!.phase).toBe('building');
        await vi.advanceTimersByTimeAsync(2 * IDLE_POLL_MS); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        built(); await settle(); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(2);
    });
    it('re-reads after a change elsewhere, not after other screens\' background refreshes', async () => {
        const { api, read, answer, emit } = setup();
        mounted = mount(() => React.createElement(Probe, { api })); await settle();
        await answer();
        emit(false); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(1);
        emit(true); mounted.render(); await settle();
        expect(read).toHaveBeenCalledTimes(2);
        // An action's re-read shows "Checking…" until its fresh status arrives.
        expect(probe.port!.checking).toBe(true);
        await answer();
        expect(probe.port!.checking).toBe(false);
    });
});

// Three-machine test, 2026-11-30. The 24 GB Mac accepted the 8 GB Mac's older BO2Rust invite (05:07 AM),
// joined that lobby, and the 8 GB Mac then invited again (02:42 PM) while the same lobby ran
// (10.0.0.164:61692 in both invites' details). Play together still offered Accept for the newer one,
// and the BO2Rust page later read "Playing in a friend's lobby" instead of the host's name.
import { inLobbyText } from '../src/components/Invites';
import { inThisLobby, joinedLobby, mayBeInLobby } from '../src/components/inviteTimes';
import { keptLobbyHost, lobbyHostName, portMemo } from '../src/components/PortSetup';
import { recall } from '../src/api/cache';
import type { PortSession } from '../src/api/types';
describe('Three-machine test: an invite from the host whose lobby this PC is in', () => {
    const lobbyJoin: Join = { kind: 'port-lobby', host: '192.168.1.20', port: 52144 };
    const server = '192.168.1.20:52144';
    const portDescriptor = (value: Join = lobbyJoin) => ({ ...descriptor(value), packageId: 'bo2rust', packageVersion: '0.1.0' });
    /** From friend fixture 0 (Alex Display in the panel), sent `ago` seconds before now. */
    const lobbyInvite = (id: string, ago: number, state: ReceivedInvite['state'], host = friendFixtures[0]!): ReceivedInvite => ({
        inviteId: id.repeat(32), host: host.id, hostNpub: host.npub, packageId: 'bo2rust', packageVersion: '0.1.0', packageSha256: null, note: null,
        expiresAt: now() - ago + INVITE_TTL_SECS, state, compat: state.state === 'joinable' ? { status: 'ready' } : null });
    const joined = () => lobbyInvite('a', 9 * 3600, { state: 'joined', descriptor: portDescriptor(), sessionExpiresAt: now() + 3600 });
    const away = (at = server): PortSession => ({ running: true, id: 's-24gb', kind: 'host', address: '192.168.1.30:61000', join: null, connection: { state: 'remote', server: at, player: 1 } });
    const home: PortSession = { ...away(), connection: { state: 'own', server: '192.168.1.30:61000', player: 0 } };
    async function together(received: ReceivedInvite[], session: PortSession) {
        const result = await panel({ hosted: [], received });
        const status = vi.spyOn(result.api, 'getPortStatus').mockImplementation(async () => ({ ...(await new MockApi(0).getPortStatus(PORT_ID)), session }));
        // The status read runs when the list changes; make one change, as a sync does.
        result.sync.mockResolvedValue(report({ hosted: [], received: [...received] }));
        mounted!.click('Sync'); await settle(); mounted!.render(); await settle(); mounted!.render();
        return { ...result, status };
    }
    const acceptLabels = () => elements(mounted!.tree()).filter(el => el.type === 'button' && text(el) === 'Accept').map(el => String(el.props['aria-label']));

    it('finds the lobby by the window\'s server, among replaced invites too', () => {
        const newer = lobbyInvite('b', 60, { state: 'pending' });
        expect(joinedLobby([joined(), newer], away())?.invite.inviteId).toBe('a'.repeat(32));
        expect(joinedLobby([joined(), newer], away('192.168.1.99:1'))).toBeNull();
        expect(joinedLobby([joined(), newer], home)).toBeNull();
        expect(joinedLobby([joined()], { ...away(), running: false })).toBeNull();
        const lobby = joinedLobby([joined(), newer], away());
        expect(inThisLobby(newer, lobby)).toBe(true);
        expect(inThisLobby({ ...newer, state: { state: 'accepted' } }, lobby)).toBe(true);
        expect(inThisLobby({ ...newer, state: { state: 'joinable', descriptor: portDescriptor(), sessionExpiresAt: now() + 3600 } }, lobby)).toBe(true);
        // Join details for another lobby of that host, another host, or another game: not this lobby.
        expect(inThisLobby({ ...newer, state: { state: 'joinable', descriptor: portDescriptor({ ...lobbyJoin, port: 1 }), sessionExpiresAt: now() + 3600 } }, lobby)).toBe(false);
        expect(inThisLobby(lobbyInvite('c', 60, { state: 'pending' }, friendFixtures[1]!), lobby)).toBe(false);
        expect(inThisLobby({ ...newer, packageId: 'skycraft' }, lobby)).toBe(false);
        expect(inThisLobby(newer, null)).toBe(false);
        expect(mayBeInLobby([joined(), newer])).toBe(true);
        expect(mayBeInLobby([newer])).toBe(false);
        // SL2 rule 3: any joinable or live joined lobby shows Join only while the window is elsewhere,
        // so port-status is read for it; an ended joined one is history and needs no read.
        expect(mayBeInLobby([joined()])).toBe(true);
        expect(mayBeInLobby([{ ...newer, state: { state: 'joinable', descriptor: portDescriptor(), sessionExpiresAt: now() + 3600 } }])).toBe(true);
        expect(mayBeInLobby([lobbyInvite('a', 9 * 3600, { state: 'joined', descriptor: portDescriptor(), sessionExpiresAt: now() - 1 })])).toBe(false);
    });
    it('Play together: the newer invite reads "You\'re in this lobby" with no Accept while the window is in that lobby', async () => {
        const { status } = await together([joined(), lobbyInvite('b', 60, { state: 'pending' })], away());
        expect(status).toHaveBeenCalled();
        expect(text(mounted!.tree())).toContain(inLobbyText);
        expect(acceptLabels()).toEqual([]);
        expect(mounted!.button('Not now')).toBeUndefined();
        // The joined invite is replaced by the host's newer one (SL2 rule 2, the shared table).
        expect(text(elements(mounted!.tree()).find(el => el.type === 'details' && el.props.className === 'invite-earlier'))).toContain(supersededText);
    });
    it('negative control: back in its own lobby, the newer invite can be accepted again', async () => {
        await together([joined(), lobbyInvite('b', 60, { state: 'pending' })], home);
        expect(text(mounted!.tree())).not.toContain(inLobbyText);
        expect(acceptLabels()).toEqual([expect.stringMatching(/^Accept Alex Display's invite to /)]);
    });
    it('join details for the same lobby show no Join; details for a new lobby of that host keep Join', async () => {
        const same = lobbyInvite('b', 60, { state: 'joinable', descriptor: portDescriptor(), sessionExpiresAt: now() + 3600 });
        await together([joined(), same], away());
        expect(text(mounted!.tree())).toContain(inLobbyText);
        expect(mounted!.button('Join')).toBeUndefined();
        mounted!.unmount(); reset();
        const moved = lobbyInvite('b', 60, { state: 'joinable', descriptor: portDescriptor({ ...lobbyJoin, port: 60000 }), sessionExpiresAt: now() + 3600 });
        await together([joined(), moved], away());
        expect(text(mounted!.tree())).not.toContain(inLobbyText);
        expect(elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Join')!.props['aria-label']).toMatch(/^Join Alex Display's lobby in /);
    });
    it('reads port-status only when an invite could be for a lobby this PC joined', async () => {
        const { status } = await together([lobbyInvite('b', 60, { state: 'pending' })], away());
        expect(status).not.toHaveBeenCalled();
        expect(acceptLabels()).toHaveLength(1);
    });
    it('an older pending invite from the same host is replaced before it can be accepted, newest first', () => {
        const older = lobbyInvite('a', 9 * 3600, { state: 'pending' }); const newer = lobbyInvite('b', 60, { state: 'pending' });
        const arranged = arrangeReceived([older, newer], now());
        expect(arranged.current.map(invite => invite.inviteId[0])).toEqual(['b']);
        expect(arranged.earlier.map(({ invite, label }) => [invite.inviteId[0], label])).toEqual([['a', supersededText]]);
    });
    it('the BO2Rust page\'s lobby list says "You\'re in …\'s lobby" with no Join for that lobby', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        vi.spyOn(api, 'getInvites').mockResolvedValue({ hosted: [], received: [joined(), lobbyInvite('b', 60, { state: 'accepted' })] });
        const render = (session: PortSession | null) => { mounted = mount(() => React.createElement(LobbyInvites, { api, notify: vi.fn(), session })); };
        render(away()); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toMatch(/You're in .+'s lobby/);
        expect(text(mounted!.tree())).not.toContain('lobby details…');
        mounted!.unmount(); reset();
        render(home); await settle(); mounted!.render();
        expect(text(mounted!.tree())).not.toMatch(/You're in /);
        expect(text(mounted!.tree())).toContain('lobby details…');
    });

    // SL2 rule 3 (A6, L5): a live joined lobby stays in Friends' lobbies; Join when the window is elsewhere.
    const liveJoined = (): ReceivedInvite => ({ ...joined(), compat: { status: 'ready' } });
    const endedJoined = (): ReceivedInvite => ({ ...joined(), state: { state: 'joined', descriptor: portDescriptor(), sessionExpiresAt: now() - 1 }, compat: null });
    async function lobbies(received: ReceivedInvite[], session: PortSession | null) {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        vi.spyOn(api, 'getInvites').mockResolvedValue({ hosted: [], received });
        mounted = mount(() => React.createElement(LobbyInvites, { api, notify: vi.fn(), session })); await settle(); mounted.render();
        return api;
    }
    const lobbyReadinessStatus = () => elements(mounted!.tree()).find(el => el.props['aria-label'] === 'Lobby readiness')!;
    it('does not announce a ready lobby already present on first read', async () => {
        await lobbies([{ ...liveJoined(), state: { state: 'joinable', descriptor: portDescriptor(), sessionExpiresAt: now() + 120 } }], home);
        expect(text(lobbyReadinessStatus())).toBe('');
        expect(mounted!.button('Join')).toBeDefined();
    });
    it('announces when lobby details make a waiting invite joinable, once across existing polls', async () => {
        vi.useFakeTimers();
        const waiting = lobbyInvite('b', 10, { state: 'accepted' });
        const api = await lobbies([waiting], home);
        expect(text(lobbyReadinessStatus())).toBe('');
        const ready = { ...waiting, compat: { status: 'ready' } as const,
            state: { state: 'joinable' as const, descriptor: portDescriptor(), sessionExpiresAt: now() + 120 } };
        vi.mocked(api.getInvites).mockResolvedValue({ hosted: [], received: [ready] });
        await vi.advanceTimersByTimeAsync(LOBBY_READ_MS); mounted!.render();
        const first = lobbyReadinessStatus();
        expect(text(first)).toBe("A friend's lobby is ready to join.");
        expect(mounted!.button('Join')).toBeDefined();
        await vi.advanceTimersByTimeAsync(LOBBY_IDLE_READ_MS); mounted!.render();
        expect(text(lobbyReadinessStatus())).toBe(text(first));
        expect((lobbyReadinessStatus().props.children as React.ReactElement).key)
            .toBe((first.props.children as React.ReactElement).key);
    });
    it('SL2: Friends\' lobbies offers Join for a live joined lobby while the window is elsewhere', async () => {
        await lobbies([liveJoined()], home);
        expect(text(mounted!.tree())).toContain('is hosting a lobby');
        expect(elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Join')!.props['aria-label']).toMatch(/^Join .+'s lobby$/);
        mounted!.unmount(); reset();
        // No game running: Join too (it opens this PC's lobby first).
        await lobbies([liveJoined()], null);
        expect(mounted!.button('Join')).toBeDefined();
    });
    it('SL2: Friends\' lobbies reads "You\'re in …\'s lobby" for a live joined lobby when port-status says the window is there', async () => {
        await lobbies([liveJoined()], away());
        expect(text(mounted!.tree())).toMatch(/You're in .+'s lobby/);
        expect(mounted!.button('Join')).toBeUndefined();
    });
    it('SL2: an ended joined lobby is not listed and offers no Join', async () => {
        await lobbies([endedJoined()], home);
        expect(text(mounted!.tree())).not.toContain('is hosting a lobby');
        expect(mounted!.button('Join')).toBeUndefined();
    });
    it('SL2: Play together shows Join for a live joined lobby elsewhere, "You\'re in this lobby" there, and keeps an ended one as Joined', async () => {
        const { status } = await together([liveJoined()], home);
        expect(status).toHaveBeenCalled();
        expect(text(mounted!.tree())).toContain('Joined');
        expect(elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Join')!.props['aria-label']).toMatch(/^Join Alex Display's lobby in /);
        mounted!.unmount(); reset();
        await together([liveJoined()], away());
        expect(text(mounted!.tree())).toContain(inLobbyText);
        expect(mounted!.button('Join')).toBeUndefined();
        mounted!.unmount(); reset();
        await together([endedJoined()], home);
        expect(mounted!.button('Join')).toBeUndefined();
        expect(text(elements(mounted!.tree()).find(el => el.type === 'details' && el.props.className === 'invite-earlier'))).toContain('Joined');
    });
    it('SL4: the session-changed event re-reads where the window is (L4: the friend\'s lobby ended, the window is home)', async () => {
        const { api, status } = await together([liveJoined()], away());
        expect(text(mounted!.tree())).toContain(inLobbyText);
        // The game returns the window home; the backend watcher sends one event.
        status.mockImplementation(async () => ({ ...(await new MockApi(0).getPortStatus(PORT_ID)), session: home }));
        const reads = status.mock.calls.length;
        api.emitSessionChanged(); mounted!.render(); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(status.mock.calls.length).toBeGreaterThan(reads);
        expect(text(mounted!.tree())).not.toContain(inLobbyText);
        expect(mounted!.button('Join')).toBeDefined();
    });
    it('SL4: an invalidated lobby snapshot cannot claim the window is still there while the new read is pending or fails', async () => {
        const { api, status } = await together([liveJoined()], away());
        expect(text(mounted!.tree())).toContain(inLobbyText);
        let rejectRead!: (reason: Error) => void;
        status.mockImplementationOnce(() => new Promise((_resolve, reject) => { rejectRead = reject; }));
        const reads = status.mock.calls.length;
        api.emitSessionChanged(); mounted!.render();
        expect(status).toHaveBeenCalledTimes(reads + 1);
        expect(text(mounted!.tree())).not.toContain(inLobbyText);
        rejectRead(new Error('port status temporarily unavailable'));
        await settle(); mounted!.render();
        expect(text(mounted!.tree())).not.toContain(inLobbyText);

        status.mockImplementation(async () => ({ ...(await new MockApi(0).getPortStatus(PORT_ID)), session: home }));
        api.emitSessionChanged(); mounted!.render(); await settle(); mounted!.render();
        expect(text(mounted!.tree())).not.toContain(inLobbyText);
        expect(mounted!.button('Join')).toBeDefined();
        expect(status).toHaveBeenCalledTimes(reads + 2);
    });
    it('SL4: the BO2Rust page re-reads port-status on the session-changed event, quietly', async () => {
        const api = new MockApi(0);
        const status = vi.spyOn(api, 'getPortStatus');
        const probe: { port: ReturnType<typeof usePortSetup> | null } = { port: null };
        function Probe() { probe.port = usePortSetup(api, PORT_ID, vi.fn(), true); return React.createElement('div'); }
        mounted = mount(() => React.createElement(Probe)); await settle(); mounted.render(); await settle(); mounted.render();
        const reads = status.mock.calls.length;
        expect(reads).toBeGreaterThan(0);
        api.emitSessionChanged(); mounted.render();
        expect(probe.port!.checking).toBe(false);
        await settle(); mounted.render(); await settle(); mounted.render();
        expect(status.mock.calls.length).toBe(reads + 1);
        mounted.unmount();
        // Unsubscribed with the page: a later event reads nothing.
        api.emitSessionChanged(); await settle();
        expect(status.mock.calls.length).toBe(reads + 1);
    });

    // Status: the 20:48:14 line without the name came from the remembered checklist, which kept no name.
    it('the host name is remembered with the checklist and survives a lookup that finds nobody', async () => {
        const api = new MockApi(0);
        const social = (await api.getSocial())!; social.contacts[0]!.profile!.displayName = 'Mac 8GB';
        vi.spyOn(api, 'getSocial').mockResolvedValue(social);
        const invites = vi.spyOn(api, 'getInvites').mockResolvedValue({ hosted: [], received: [joined(), lobbyInvite('b', 60, { state: 'pending' })] });
        vi.spyOn(api, 'getPortStatus').mockImplementation(async () => ({ ...(await new MockApi(0).getPortStatus(PORT_ID)), session: away() }));
        expect(await lobbyHostName(api, away())).toBe('Mac 8GB');
        const probe: { port: ReturnType<typeof usePortSetup> | null } = { port: null };
        function Probe() { probe.port = usePortSetup(api, PORT_ID, vi.fn(), true); return React.createElement('div'); }
        mounted = mount(() => React.createElement(Probe)); await settle(); mounted.render(); await settle(); mounted.render();
        expect(probe.port!.view?.lobbyHost).toBe('Mac 8GB');
        expect(recall<PortView>(api, portMemo(PORT_ID))?.lobbyHost).toBe('Mac 8GB');
        // A revisit shows the name from its first render, before port-status answers.
        mounted.unmount(); reset();
        mounted = mount(() => React.createElement(Probe));
        expect(probe.port!.view?.lobbyHost).toBe('Mac 8GB');
        await settle(); mounted.render();
        // The invite list cannot be read on the next look: the name stays for the same session and server.
        invites.mockRejectedValue(new Error('SIGNAL_FLOW: busy'));
        probe.port!.retry(); mounted.render(); await settle(); mounted.render(); await settle(); mounted.render();
        expect(invites.mock.calls.length).toBeGreaterThanOrEqual(3);
        expect(probe.port!.view?.lobbyHost).toBe('Mac 8GB');
    });
    it('keeps a name only for the same session and server', () => {
        const view = (session: PortSession): PortView => ({ status: { session } as PortView['status'], folders: {} as PortView['folders'], lobbyHost: 'Mac 8GB' });
        expect(keptLobbyHost('PC 1', away(), view(away()))).toBe('PC 1');
        expect(keptLobbyHost(null, away(), view(away()))).toBe('Mac 8GB');
        expect(keptLobbyHost(null, away('192.168.1.99:1'), view(away()))).toBeNull();
        expect(keptLobbyHost(null, { ...away(), id: 's-other' }, view(away()))).toBeNull();
        expect(keptLobbyHost(null, home, view(away()))).toBeNull();
        expect(keptLobbyHost(null, away(), null)).toBeNull();
    });
});
