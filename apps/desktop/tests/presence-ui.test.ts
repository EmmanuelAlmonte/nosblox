import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PresenceSettings, presenceRelayTexts, presenceTexts, relayReason } from '../src/components/PresenceSettings';
import { PresenceStatus } from '../src/components/PresenceStatus';
import { SocialFriends, friendTexts } from '../src/components/SocialFriends';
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
describe('online status settings (D6)', () => {
    it('is online by default with one Appear offline switch and no per-friend picker', async () => {
        const api = await settings(); const save = vi.spyOn(api, 'setPresence');
        const html = mounted!.html().replaceAll('&#x27;', "'");
        expect(html).toContain(presenceTexts.about);
        expect(mounted!.input('Appear offline').props.checked).toBe(false);
        expect(html).not.toContain('Share my status with'); expect(html).not.toContain('of 64');
        expect(mounted!.input('Alex')).toBeUndefined(); expect(mounted!.input('Search friends')).toBeUndefined();
        mounted!.check('Appear offline', true); await settle(); mounted!.render();
        expect(save).toHaveBeenCalledExactlyOnceWith(true);
        expect(mounted!.input('Appear offline').props.checked).toBe(true);
        mounted!.check('Appear offline', false); await settle(); mounted!.render();
        expect(save).toHaveBeenLastCalledWith(false);
        expect(mounted!.input('Appear offline').props.checked).toBe(false);
    });
    it('shows an unreadable setting as appear offline and can save a fresh choice', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getPresence').mockResolvedValueOnce({ appearOffline: true, contacts: [], live: false, settingsError: 'PRESENCE_SETTINGS: broken' });
        await settings(api);
        expect(mounted!.input('Appear offline').props.checked).toBe(true);
        expect(mounted!.html()).toContain('role="alert"'); expect(mounted!.html()).toContain('You appear offline because');
        mounted!.check('Appear offline', false); await settle(); mounted!.render();
        expect(mounted!.input('Appear offline').props.checked).toBe(false);
    });
    it('retains the saved choice if delivery failed after it was saved', async () => {
        const api = await settings();
        const set = api.setPresence.bind(api);
        vi.spyOn(api, 'setPresence').mockImplementation(async appearOffline => { await set(appearOffline); throw new Error('PRESENCE_DELIVERY: failed'); });
        mounted!.check('Appear offline', true); await settle(); mounted!.render();
        expect(mounted!.input('Appear offline').props.checked).toBe(true);
        expect(mounted!.html()).toContain('could not reach every friend');
    });
    it('shows the save error and the actual choice after a failed save', async () => {
        const fixture = new MockApi(0); const identity = await fixture.getIdentity(); const snapshot = (await fixture.getSocial())!;
        const actual: PresenceView = { appearOffline: true, contacts: [], live: true, settingsError: 'IO: Your online status settings could not be saved.' };
        const invoke = vi.fn().mockResolvedValueOnce({ appearOffline: false, contacts: [], live: true, settingsError: null }).mockRejectedValueOnce('IO: save failed').mockResolvedValue(actual);
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi(); let revision = 0;
        mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot, revision }));
        await settle(); mounted.render();
        mounted.check('Appear offline', true); await settle(); mounted.render();
        expect(invoke.mock.calls).toEqual([['presence_get', undefined], ['presence_set', { appearOffline: true }], ['presence_get', undefined]]);
        const checkActual = () => {
            expect(mounted!.input('Appear offline').props.checked).toBe(true);
            expect(mounted!.html()).toContain('Your online status choice could not be saved. It applies until nosblox restarts.');
            expect(mounted!.html()).toContain('role="alert"');
        };
        checkActual();
        revision++; mounted.render(); await settle(); mounted.render(); checkActual();
    });
    it('warns by name after a rejected offline send, keeping the choice', async () => {
        const fixture = new MockApi(0); const identity = await fixture.getIdentity(); const snapshot = (await fixture.getSocial())!;
        const alex = snapshot.contacts[0]!;
        const invoke = vi.fn().mockResolvedValueOnce({ appearOffline: false, contacts: [], live: true, settingsError: null }).mockResolvedValueOnce({
            presence: { appearOffline: true, contacts: [], live: true, settingsError: null }, offlineUndelivered: [{ pubkey: alex.pubkey, npub: alex.npub }], statusError: null,
        });
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        const api = new TauriApi();
        mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot, revision: 0 }));
        await settle(); mounted.render();
        mounted.check('Appear offline', true); await settle(); mounted.render();
        expect(invoke).toHaveBeenLastCalledWith('presence_set', { appearOffline: true });
        expect(mounted.input('Appear offline').props.checked).toBe(true);
        expect(mounted.html().replaceAll('&#x27;', "'")).toContain(presenceTexts.offlineNotSent('Alex'));
    });
    it.each(['remote', 'read-only'] as const)('explains that a %s identity sends no status', async kind => {
        const api = new MockApi(0); await api.removeIdentity(true);
        if (kind === 'remote') await api.connectRemoteSigner('bunker://example'); else await api.watchIdentity('a'.repeat(64));
        await settings(api);
        expect(mounted!.html()).toContain(kind === 'remote' ? presenceTexts.remote : presenceTexts.readOnly);
        expect(mounted!.html()).not.toContain('presence-relays');
    });
    it('explains private-only routing', async () => {
        const api = new MockApi(0); await api.setRelays([{ url: 'wss://private.test', read: true, write: true, private: true }]);
        await settings(api); expect(mounted!.html()).toContain('private relay you both added');
    });
});

const presence = (state: PresenceState): ContactPresence => ({ npub: 'npub1examplealex', state, packageId: null, packageTitle: null, sentAt: 1000, expiresAt: 1180 });
describe('friends and their status', () => {
    it.each([['online', 'Online'], ['offline', 'Offline']] as const)('shows a fresh %s update on %s', (state, label) => {
        const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: presence(state), now: 1100 }));
        expect(html).toContain(`presence-dot presence-${label.toLowerCase()}`);
        expect(html).toContain(`>${label}</span>`);
        expect(html).toContain('Last update <time dateTime="1970-01-01T00:16:40.000Z">');
        expect(html).not.toContain('(expired)');
    });
    it('distinguishes a missing status from an expired trusted update', () => {
        for (const entry of [undefined, { ...presence('unknown'), sentAt: 0, expiresAt: 0 }]) {
            const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: entry, now: 1100 }));
            expect(html).toContain('presence-offline');
            expect(html).toContain('No status update received');
            expect(html).not.toContain('<time');
        }
        for (const entry of [{ ...presence('online'), expiresAt: 1100 }, { ...presence('unknown'), expiresAt: 1100 }]) {
            const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: entry, now: 1100 }));
            expect(html).toContain('presence-offline');
            expect(html).toContain('Last update <time dateTime="1970-01-01T00:16:40.000Z">');
            expect(html).toContain('(expired)');
        }
    });
    it('does not label malformed or absent timing as a fresh online update', () => {
        for (const entry of [
            { ...presence('online'), sentAt: 0 },
            { ...presence('online'), expiresAt: Infinity },
            { ...presence('online'), sentAt: 1200, expiresAt: 1180 },
            { ...presence('online'), sentAt: 8_640_000_000_001, expiresAt: 8_640_000_000_002 },
        ]) {
            const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: entry, now: 1100 }));
            expect(html).not.toContain('presence-online');
            expect(html).not.toContain('<time');
            expect(html).toContain('Status update unavailable');
        }
    });
    const friendsPanel = async (api = new MockApi(0)) => {
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed: () => {} }));
        await settle(); mounted.render(); await settle(); mounted.render(); return api;
    };
    it('lists friends with status, Request sent for one-way follows, and Add back for followers', async () => {
        vi.useFakeTimers(); vi.setSystemTime(1100 * 1000);
        const api = new MockApi(0); vi.spyOn(api, 'getPresence').mockResolvedValue({ appearOffline: false, contacts: [presence('online')], live: true, settingsError: null });
        await friendsPanel(api);
        const html = mounted!.html().replaceAll('&#x27;', "'");
        const section = (label: string) => html.slice(html.indexOf(`aria-label="${label}"`)).split('</ul>')[0]!;
        expect(section('Friends list')).toContain('Alex'); expect(section('Friends list')).toContain('Casey'); expect(section('Friends list')).not.toContain('Riley');
        expect(section('Friends list')).toContain('presence-online'); expect(section('Friends list')).toContain('presence-offline');
        expect(section('Friends list')).toContain('Last update <time'); expect(section('Friends list')).toContain('No status update received');
        expect(section(friendTexts.followingTitle)).toContain('Riley'); expect(section(friendTexts.followingTitle)).toContain(friendTexts.requestSent);
        expect(section(friendTexts.followersTitle)).toContain('Jordan'); expect(section(friendTexts.followersTitle)).toContain(friendTexts.addBack);
        expect(html).toContain('aria-label="3 friends"');
        expect(html).toContain(friendTexts.youOnline);
    });
    it('Add back follows the follower and moves them into Friends', async () => {
        const api = await friendsPanel(); const follow = vi.spyOn(api, 'follow');
        const button = elements(mounted!.render()).find(el => el.type === 'button' && el.props['aria-label'] === 'Add back Jordan')!;
        (button.props.onClick as () => void)(); await settle(); mounted!.render();
        expect(follow).toHaveBeenCalledExactlyOnceWith('e'.repeat(64), undefined);
        const html = mounted!.html();
        expect(html).toContain('aria-label="4 friends"'); expect(html).not.toContain('Add back Jordan');
    });
    it('the friends panel has the same global Appear offline switch', async () => {
        const api = await friendsPanel(); const save = vi.spyOn(api, 'setPresence');
        mounted!.check('Appear offline', true); await settle(); mounted!.render();
        expect(save).toHaveBeenCalledExactlyOnceWith(true);
        expect(mounted!.html()).toContain(friendTexts.youOffline);
    });
    it('polls status, shows an expired one as Offline, and stops polling on unmount', async () => {
        vi.useFakeTimers(); vi.setSystemTime(1100 * 1000);
        const api = new MockApi(0); const view: PresenceView = { appearOffline: false, contacts: [presence('online')], live: true, settingsError: null };
        const get = vi.spyOn(api, 'getPresence').mockResolvedValue(view);
        await friendsPanel(api);
        const before = get.mock.calls.length;
        expect(mounted!.html()).toContain('presence-online');
        get.mockResolvedValue({ ...view, contacts: [{ ...presence('online'), expiresAt: 1100 }] });
        await vi.advanceTimersByTimeAsync(5000); mounted!.render();
        expect(get.mock.calls.length).toBeGreaterThan(before); expect(mounted!.html()).not.toContain('presence-online');
        expect(mounted!.html()).toContain('(expired)');
        mounted!.unmount(); const calls = get.mock.calls.length;
        await vi.advanceTimersByTimeAsync(5000); expect(get).toHaveBeenCalledTimes(calls);
    });
});
// A6/B4 (S7.2a rule 4): relays that do not carry friends' status are listed, each with a plain reason.
describe('per-relay presence report', () => {
    const view = (relays: PresenceView['relays']): PresenceView => ({ appearOffline: false, contacts: [], live: true, relays, settingsError: null });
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
    it('still shows relays while appearing offline (status is still received), and nothing without a relay list', async () => {
        await mountWith({ ...view([{ url: 'wss://auth.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: x' }]), appearOffline: true });
        expect(mounted!.html()).toContain('presence-relays');
        mounted!.unmount(); hooks.states = []; hooks.deps = []; hooks.cleanups = []; hooks.effects = [];
        await mountWith(view(undefined));
        expect(mounted!.html()).not.toContain('presence-relays');
    });
    it('Check again reads the presence view once more and keeps the rest of the panel as it is', async () => {
        const api = await mountWith(view([{ url: 'wss://auth.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: x' }]));
        const read = vi.mocked(api.getPresence); const before = read.mock.calls.length;
        read.mockResolvedValue(view([{ url: 'wss://auth.example.test', live: true, error: null }]));
        const button = elements(mounted!.render()).find(el => el.type === 'button' && text(el) === presenceRelayTexts.recheck)!;
        (button.props.onClick as () => void)(); mounted!.render();
        // While it reads, the switch stays as it is.
        expect(mounted!.input('Appear offline').props.checked).toBe(false);
        await settle(); mounted!.render();
        expect(read.mock.calls.length).toBe(before + 1);
        const html = mounted!.html().replaceAll('&#x27;', "'");
        expect(html).toContain(presenceRelayTexts.summary(1, 1));
        expect(html).toContain('Last observed relay problem this visit');
        expect(html).toContain(presenceRelayTexts.reasons.RELAY_AUTH_REQUIRED);
        expect(html).toContain('<time dateTime=');
        expect(html).not.toContain('wss://auth.example.test');
        mounted!.unmount(); hooks.states = []; hooks.deps = []; hooks.cleanups = []; hooks.effects = [];
        await mountWith(view([{ url: 'wss://auth.example.test', live: true, error: null }]));
        expect(mounted!.html()).not.toContain('Last observed relay problem this visit');
    });
    it.each(['result', 'failure'])('does not let an earlier Check again replace a recovered Profile revision (%s)', async outcome => {
        const api = new MockApi(0);
        const identity = await api.getIdentity();
        const snapshot = await api.getSocial();
        let revision = 0;
        const failed = view([{ url: 'wss://removed.example.test', live: false, error: 'RELAY_AUTH_REQUIRED: internal evidence' }]);
        const current = view([{ url: 'wss://current.example.test', live: true, error: null }]);
        const read = vi.spyOn(api, 'getPresence').mockResolvedValue(failed);
        mounted = mount(() => React.createElement(PresenceSettings, { api, identity, snapshot, revision }));
        await settle(); mounted.render();
        let complete!: (value: PresenceView) => void;
        let reject!: (error: Error) => void;
        read.mockImplementationOnce(() => new Promise((resolve, fail) => { complete = resolve; reject = fail; }));
        const button = elements(mounted.render()).find(el => el.type === 'button' && text(el) === presenceRelayTexts.recheck)!;
        (button.props.onClick as () => void)();

        read.mockResolvedValue(current);
        revision++; mounted.render(); await settle(); mounted.render();
        expect(mounted.html().replaceAll('&#x27;', "'")).toContain(presenceRelayTexts.summary(1, 1));
        if (outcome === 'result') complete(failed);
        else reject(new Error('PRESENCE_DELIVERY: internal evidence'));
        await settle(); mounted.render();
        const html = mounted.html().replaceAll('&#x27;', "'");
        expect(html).toContain(presenceRelayTexts.summary(1, 1));
        expect(html).toContain('Last observed relay problem this visit');
        expect(html).not.toContain('removed.example.test');
        expect(html).not.toContain('internal evidence');
        expect(html).not.toContain('role="alert"');
        expect(read).toHaveBeenCalledTimes(3);
    });
    it('mock path: the relay-auth preview reports two relays with the sign-in reasons', async () => {
        const api = new MockApi(0); api.setSignalScenario('relay-auth');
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
