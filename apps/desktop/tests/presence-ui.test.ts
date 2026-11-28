import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PresenceSettings, presenceRelayTexts, relayReason } from '../src/components/PresenceSettings';
import { PresenceStatus } from '../src/components/PresenceStatus';
import { SocialFriends } from '../src/components/SocialFriends';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
/** RIGHT-TO-LEFT OVERRIDE, built at run time so the source stays plain. */
const RLO = String.fromCodePoint(0x202e);
import type { ContactPresence, PresenceState, PresenceView, SocialSnapshot } from '../src/api/types';

// The project's DOM-free harness exercises real handlers and async state.
const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], active: false,
    effectCursor: 0, deps: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
vi.mock('react', async original => {
    const actual = await original<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.states[index], (value: T | ((old: T) => T)) => { hooks.states[index] = typeof value === 'function' ? (value as (old: T) => T)(hooks.states[index] as T) : value; }];
        },
        useEffect: (effect: () => void | (() => void), deps?: readonly unknown[]) => {
            if (!hooks.active) return;
            const index = hooks.effectCursor++; const previous = hooks.deps[index];
            if (previous && deps && previous.length === deps.length && deps.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.deps[index] = deps;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
        useRef: <T,>(initial: T) => { const index = hooks.cursor++; if (!(index in hooks.states)) hooks.states[index] = { current: initial }; return hooks.states[index]; },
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
const settle = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };
function mount(component: () => ReactElement) {
    let tree: ReactElement;
    const render = () => {
        hooks.cursor = 0; hooks.effectCursor = 0; hooks.active = true;
        const root = component(); tree = (root.type as (props: unknown) => ReactElement)(root.props);
        hooks.active = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
    };
    const input = (name: string) => elements(elements(tree).find(el => el.type === 'label' && text(el) === name)).find(el => el.type === 'input')!;
    render();
    return { render, input, html: () => renderToStaticMarkup(tree),
        check: (name: string, checked: boolean) => (input(name).props.onChange as (event: unknown) => void)({ target: { checked } }),
        search: (value: string) => (input('Search friends').props.onChange as (event: unknown) => void)({ target: { value } }),
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()) };
}
let mounted: ReturnType<typeof mount> | undefined;
beforeEach(() => { hooks.states = []; hooks.cursor = 0; hooks.effects = []; hooks.active = false; hooks.effectCursor = 0; hooks.deps = []; hooks.cleanups = []; });
afterEach(() => { mounted?.unmount(); mounted = undefined; vi.restoreAllMocks(); vi.useRealTimers(); vi.unstubAllGlobals(); });

async function settings(api = new MockApi(0), snapshot?: SocialSnapshot) {
    const identity = await api.getIdentity(); const social = snapshot ?? await api.getSocial();
    mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot: social, revision: 0 }));
    await settle(); mounted.render(); return api;
}
describe('online status settings', () => {
    it('starts off with nobody picked and allows receive-only with clear copy', async () => {
        const api = await settings(); const save = vi.spyOn(api, 'setPresence');
        expect(mounted!.html()).toContain('Friends you choose see when you&#x27;re online or playing. Nobody else does.');
        expect(mounted!.input('Online status').props.checked).toBe(false);
        expect(mounted!.html()).toContain('0 of 64'); expect(mounted!.input('Alex').props.checked).toBe(false);
        mounted!.check('Online status', true); await settle(); mounted!.render();
        expect(save).toHaveBeenCalledExactlyOnceWith(true, []);
        expect(mounted!.input('Online status').props.checked).toBe(true);
        expect(mounted!.html()).toContain('Sharing with nobody');
    });
    it('saves picks while off, searches friends, and unpicks while on', async () => {
        const api = await settings(); const friend = (await api.getSocial())!.contacts[0]!;
        mounted!.check('Alex', true); await settle(); mounted!.render();
        expect((await api.getPresence()).enabled).toBe(false); expect(mounted!.html()).toContain('1 of 64');
        expect(api.presenceMessages).toEqual([]);
        mounted!.search('CASEY'); mounted!.render(); expect(mounted!.input('Alex')).toBeUndefined(); expect(mounted!.input('Casey')).toBeDefined();
        mounted!.search(''); mounted!.render(); mounted!.check('Online status', true); await settle(); mounted!.render();
        mounted!.check('Alex', false); await settle(); mounted!.render();
        expect(api.presenceMessages.filter(message => message.state === 'offline').map(message => message.recipient)).toEqual([friend.pubkey]);
        expect(mounted!.html()).toContain('Sharing with nobody');
    });
    it('disables new picks at 64 but lets a picked friend be removed', async () => {
        const api = new MockApi(0);
        for (let i = 0; i < 65; i++) await api.follow((i + 100).toString(16).padStart(64, '0'), `Friend ${i}`);
        const social = (await api.getSocial())!; const picks = social.contacts.slice(4, 68).map(contact => contact.pubkey);
        await api.setPresence(false, picks); await settings(api);
        expect(mounted!.html()).toContain('64 of 64');
        expect(mounted!.input('Friend 64').props.disabled).toBe(true);
        expect(mounted!.input('Friend 0').props.disabled).toBe(false);
        mounted!.check('Friend 0', false); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('63 of 64'); expect(mounted!.input('Friend 64').props.disabled).toBe(false);
    });
    it('shows strict-load errors while staying off and can save fresh consent', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getPresence').mockResolvedValueOnce({ enabled: false, shared: [], contacts: [], live: false, settingsError: 'PRESENCE_SETTINGS: broken' });
        await settings(api);
        expect(mounted!.input('Online status').props.checked).toBe(false);
        expect(mounted!.html()).toContain('role="alert"'); expect(mounted!.html()).toContain('Online status is off');
        mounted!.check('Online status', true); await settle(); mounted!.render();
        expect(mounted!.input('Online status').props.checked).toBe(true);
    });
    it('retains the saved toggle if delivery failed after persistence', async () => {
        const api = await settings();
        const set = api.setPresence.bind(api);
        vi.spyOn(api, 'setPresence').mockImplementation(async (enabled, shared) => { await set(enabled, shared); throw new Error('PRESENCE_DELIVERY: failed'); });
        mounted!.check('Online status', true); await settle(); mounted!.render();
        expect(mounted!.input('Online status').props.checked).toBe(true);
        expect(mounted!.html()).toContain('could not reach every chosen friend');
    });
    it('keeps sharing on with the second friend and shows the save error after unpicking the first', async () => {
        const fixture = new MockApi(0); const identity = await fixture.getIdentity(); const snapshot = (await fixture.getSocial())!;
        const [bob, charlie] = snapshot.contacts;
        const initial: PresenceView = { enabled: true, shared: [bob!, charlie!].map(({ pubkey, npub }) => ({ pubkey, npub })), contacts: [], live: true, settingsError: null };
        const actual: PresenceView = { ...initial, shared: [{ pubkey: charlie!.pubkey, npub: charlie!.npub }], settingsError: 'IO: Your online status settings could not be saved.' };
        const invoke = vi.fn().mockResolvedValueOnce(initial).mockRejectedValueOnce('IO: save failed').mockResolvedValue(actual);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi(); let revision = 0;
        mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot, revision }));
        await settle(); mounted.render();
        expect(mounted.input('Alex').props.checked).toBe(true); expect(mounted.input('Casey').props.checked).toBe(true);
        mounted.check('Alex', false); await settle(); mounted.render();
        expect(invoke.mock.calls).toEqual([['presence_get', undefined], ['presence_set', { enabled: true, shared: [charlie!.pubkey] }], ['presence_get', undefined]]);
        const checkActual = () => {
            expect(mounted!.input('Online status').props.checked).toBe(true);
            expect(mounted!.input('Alex').props.checked).toBe(false); expect(mounted!.input('Casey').props.checked).toBe(true);
            expect(mounted!.html()).toContain('1 of 64'); expect(mounted!.html()).not.toContain('Sharing with nobody');
            expect(mounted!.html()).not.toContain('Waiting for a presence connection.');
            expect(mounted!.html()).toContain('Your sharing choice could not be saved. It applies until nosblox restarts.');
            expect(mounted!.html()).toContain('role="alert"');
        };
        checkActual();
        revision++; mounted.render(); await settle(); mounted.render(); checkActual();
    });
    it.each(['disable', 'unpick'] as const)('warns by name after a rejected offline send on %s, keeping the choice', async action => {
        const fixture = new MockApi(0); const identity = await fixture.getIdentity(); const snapshot = (await fixture.getSocial())!;
        const alex = snapshot.contacts[0]!;
        const initial: PresenceView = { enabled: true, shared: [{ pubkey: alex.pubkey, npub: alex.npub }], contacts: [], live: true, settingsError: null };
        const changed: PresenceView = action === 'disable'
            ? { enabled: false, shared: initial.shared, contacts: [], live: false, settingsError: null }
            : { enabled: true, shared: [], contacts: [], live: true, settingsError: null };
        const invoke = vi.fn().mockResolvedValueOnce(initial).mockResolvedValueOnce({
            presence: changed, offlineUndelivered: [{ pubkey: alex.pubkey, npub: alex.npub }], statusError: null,
        });
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi();
        mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot, revision: 0 }));
        await settle(); mounted.render();
        mounted.check(action === 'disable' ? 'Online status' : 'Alex', false);
        await settle(); mounted.render();
        expect(invoke).toHaveBeenLastCalledWith('presence_set', { enabled: action === 'unpick', shared: action === 'disable' ? [alex.pubkey] : [] });
        expect(mounted.input('Online status').props.checked).toBe(action === 'unpick');
        expect(mounted.input('Alex').props.checked).toBe(action === 'disable');
        expect(mounted.html()).toContain('role="alert"');
        expect(mounted.html()).toContain('Couldn&#x27;t tell Alex you went offline. Their app will show you as away until it expires.');
    });
    it('keeps offline warnings when refreshing the remaining picks also fails', async () => {
        const api = await settings(); const friend = (await api.getSocial())!.contacts[0]!;
        vi.spyOn(api, 'setPresence').mockResolvedValue({
            presence: { enabled: true, shared: [], contacts: [], live: false, settingsError: null },
            offlineUndelivered: [{ pubkey: friend.pubkey, npub: friend.npub }], statusError: 'PRESENCE_DELIVERY: failed',
        });
        mounted!.check('Online status', true); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('Couldn&#x27;t tell Alex you went offline.');
        expect(mounted!.html()).toContain('could not reach every chosen friend');
    });
    it.each(['remote', 'read-only'] as const)('shows %s refusal without turning on', async kind => {
        const api = new MockApi(0); await api.removeIdentity(true);
        if (kind === 'remote') await api.connectRemoteSigner('bunker://example'); else await api.watchIdentity('a'.repeat(64));
        await settings(api); mounted!.check('Online status', true); await settle(); mounted!.render();
        expect(mounted!.input('Online status').props.checked).toBe(false); expect(mounted!.html()).toContain('role="alert"');
    });
    it('explains private-only routing', async () => {
        const api = new MockApi(0); await api.setRelays([{ url: 'wss://private.test', read: true, write: true, private: true }]);
        await settings(api); expect(mounted!.html()).toContain('private relay you both added');
    });
});

const presence = (state: PresenceState): ContactPresence => ({ npub: 'npub1examplealex', state, packageId: state === 'playing' ? 'skycraft' : null,
    packageTitle: state === 'playing' ? 'SkyCraft' : null, sentAt: 1000, expiresAt: 1300 });
describe('fresh presence in friends', () => {
    it.each([['playing', 'Playing SkyCraft'], ['online', 'Online'], ['away', 'Away'], ['offline', 'Offline']] as const)('renders a dot and %s label', (state, label) => {
        const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: presence(state), now: 1100 }));
        expect(html).toContain(`presence-dot presence-${state}`); expect(html.replace(/<[^>]*>/g, '')).toContain(label);
    });
    it('renders no label or dot for unknown, absent, or expired presence', () => {
        for (const entry of [undefined, presence('unknown'), { ...presence('playing'), expiresAt: 1100 }]) {
            expect(renderToStaticMarkup(React.createElement(PresenceStatus, { presence: entry, now: 1100 }))).toBe('');
        }
    });
    it.each(['playing', 'online', 'away', 'offline', 'unknown'] as const)('connects %s to the actual friends row, refreshes, and stops polling on unmount', async state => {
        vi.useFakeTimers(); vi.setSystemTime(1100 * 1000);
        const api = new MockApi(0); const view: PresenceView = { enabled: true, shared: [], contacts: [presence(state)], live: true, settingsError: null };
        const get = vi.spyOn(api, 'getPresence').mockResolvedValue(view);
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed: () => {} }));
        await settle(); mounted.render();
        expect(mounted.html().includes(`presence-dot presence-${state}`)).toBe(state !== 'unknown');
        await vi.advanceTimersByTimeAsync(5000); mounted.render(); expect(get).toHaveBeenCalledTimes(2);
        get.mockResolvedValue({ ...view, contacts: [{ ...presence(state), expiresAt: 1100 }] });
        await vi.advanceTimersByTimeAsync(5000); mounted.render(); expect(mounted.html()).not.toContain('presence-dot');
        mounted.unmount(); const calls = get.mock.calls.length;
        await vi.advanceTimersByTimeAsync(5000); expect(get).toHaveBeenCalledTimes(calls);
    });
});
// A6/B4 (S7.2a rule 4): relays that do not carry friends' status are listed, each with a plain reason.
describe('per-relay presence report', () => {
    const view = (relays: PresenceView['relays']): PresenceView => ({ enabled: true, shared: [], contacts: [], live: true, relays, settingsError: null });
    const mountWith = async (presence: PresenceView) => {
        const api = new MockApi(0); vi.spyOn(api, 'getPresence').mockResolvedValue(presence);
        await settings(api); return api;
    };
    it('maps both sign-in codes and any other reason, and lists only relays that are not live', async () => {
        await mountWith(view([
            { url: 'wss://live.example.test', live: true, error: null },
            { url: 'wss://auth.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: raw relay text' },
            { url: 'wss://refused.example.test', live: false, error: 'RELAY_AUTH_REFUSED: raw relay text' },
            { url: 'wss://other.example.test', live: false, error: 'The presence subscription is not running.' },
        ]));
        const html = mounted!.html().replaceAll('&#x27;', "'");
        expect(html).toContain(presenceRelayTexts.summary(1, 4));
        expect(html).toContain(presenceRelayTexts.details(3));
        expect(html).toContain(presenceRelayTexts.reasons.RELAY_AUTH_REQUIRED); expect(html).toContain(presenceRelayTexts.reasons.RELAY_AUTH_REFUSED);
        expect(html).toContain(presenceRelayTexts.fallback);
        expect(html).not.toContain('wss://live.example.test'); expect(html).not.toContain('raw relay text'); expect(html).not.toContain('not running');
    });
    it('wraps an untrusted relay URL in bdi with direction and control characters escaped', async () => {
        await mountWith(view([{ url: `wss://evil${RLO}.example.test/\n`, live: false, error: null }]));
        const html = mounted!.html();
        expect(html).toContain('<bdi class="mono">wss://evil\\u{202E}.example.test/\\u{A}</bdi>');
        expect(html).not.toContain(RLO);
    });
    it('shows nothing while sharing is off or when the view has no relay list', async () => {
        await mountWith({ ...view([{ url: 'wss://auth.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: x' }]), enabled: false });
        expect(mounted!.html()).not.toContain('presence-relays');
        mounted!.unmount(); hooks.states = []; hooks.deps = []; hooks.cleanups = []; hooks.effects = [];
        await mountWith(view(undefined));
        expect(mounted!.html()).not.toContain('presence-relays');
    });
    it('Check again reads the presence view once more and keeps the rest of the panel as it is', async () => {
        const api = await mountWith(view([{ url: 'wss://auth.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: x' }]));
        const read = vi.mocked(api.getPresence); const before = read.mock.calls.length;
        mounted!.search('Casey'); mounted!.render();
        read.mockResolvedValue(view([{ url: 'wss://auth.example.test', live: true, error: null }]));
        const button = elements(mounted!.render()).find(el => el.type === 'button' && text(el) === presenceRelayTexts.recheck)!;
        (button.props.onClick as () => void)(); mounted!.render();
        // While it reads, the switch stays on and the search stays.
        expect(mounted!.input('Online status').props.checked).toBe(true);
        await settle(); mounted!.render();
        expect(read.mock.calls.length).toBe(before + 1);
        expect(mounted!.input('Search friends').props.value).toBe('Casey');
        expect(mounted!.html().replaceAll('&#x27;', "'")).toContain(presenceRelayTexts.summary(1, 1));
    });
    it('mock path: the relay-auth preview reports two relays with the sign-in reasons', async () => {
        const api = new MockApi(0); api.setSignalScenario('relay-auth');
        await api.setPresence(true, []);
        const relays = (await api.getPresence()).relays!;
        expect(relays.filter(relay => !relay.live).map(relay => relay.error?.split(':')[0])).toEqual(['RELAY_AUTH_REQUIRED', 'RELAY_AUTH_REFUSED']);
        await settings(api);
        const html = mounted!.html().replaceAll('&#x27;', "'");
        expect(html).toContain(presenceRelayTexts.summary(1, 3));
        expect(html).toContain(presenceRelayTexts.reasons.RELAY_AUTH_REQUIRED);
    });
    it('relayReason never shows the raw text or an Object.prototype member', () => {
        expect(relayReason(null)).toBe(presenceRelayTexts.fallback);
        expect(relayReason('constructor: x')).toBe(presenceRelayTexts.fallback);
        expect(relayReason('RELAY_AUTH_REFUSED: x')).toBe(presenceRelayTexts.reasons.RELAY_AUTH_REFUSED);
    });
});
