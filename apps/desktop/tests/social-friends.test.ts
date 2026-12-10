import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SocialFriends, avatarInitial, avatarTint, sortContacts } from '../src/components/SocialFriends';
import { MockApi } from '../src/api/mock';
import { shortNpub } from '../src/api/socialMapping';
import type { Contact, Identity, PublishReport, SocialSnapshot, SyncReport } from '../src/api/types';

// Same DOM-free hook harness as social-components.test.ts.
const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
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
const event = { preventDefault: () => {} };
const settle = async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); };
function mount(component: () => React.ReactElement) {
    const render = () => {
        hooks.cursor = 0; hooks.effectCursor = 0; hooks.enabled = true;
        const root = component();
        const tree = (root.type as (props: unknown) => React.ReactElement)(root.props);
        hooks.enabled = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
    };
    let tree = render();
    const button = (name: string) => elements(tree).find(el => el.type === 'button' && text(el) === name);
    const input = (name: string) => { const label = elements(tree).find(el => el.type === 'label' && text(el) === name); return elements(label).find(el => el.type === 'input'); };
    return {
        render: () => { tree = render(); return tree; },
        html: () => renderToStaticMarkup(tree),
        tree: () => tree,
        button, input,
        click: (name: string) => { expect(button(name), name).toBeDefined(); (button(name)!.props.onClick as () => void)(); },
        change: (name: string, value: string) => { expect(input(name), name).toBeDefined(); (input(name)!.props.onChange as (e: unknown) => void)({ target: { value } }); },
        submit: () => { const form = elements(tree).find(el => el.type === 'form')!; (form.props.onSubmit as (e: typeof event) => void)(event); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
beforeEach(() => { hooks.states = []; hooks.cursor = 0; hooks.effects = []; hooks.enabled = false; hooks.effectCursor = 0; hooks.dependencies = []; hooks.cleanups = []; });
afterEach(() => { mounted?.unmount(); mounted = undefined; vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const local: Identity = { kind: 'local', pubkey: 'owner', npub: 'npub1exampleowner' };
function contact(pubkey: string, fields: { displayName?: string; name?: string; petname?: string; nip05?: string } = {}): Contact {
    const profile = fields.displayName || fields.name || fields.nip05
        ? { displayName: fields.displayName ?? null, name: fields.name ?? null, about: null, nip05: fields.nip05 ?? null } : null;
    return { pubkey, npub: `npub1${pubkey}example${pubkey}tail`, petname: fields.petname ?? null, relayHint: null, profile, followsMe: true };
}
// The player has a name unless a test says otherwise (no 'Your name' prompt).
const snapshotOf = (contacts: Contact[]): SocialSnapshot => ({ owner: 'owner', ownProfile: { displayName: 'Me', name: null, about: null, nip05: null }, relays: [], contacts, followers: [], syncedAt: null, relayListPublished: false, privateOnly: false });
const many = (count: number) => Array.from({ length: count }, (_, i) => contact(`p${i}`, { displayName: `Person ${i}` }));
async function panel(snapshot: SocialSnapshot | null, identity: Identity | null = local, settings = () => {}) {
    const api = new MockApi(0);
    vi.spyOn(api, 'getIdentity').mockResolvedValue(identity);
    vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
    const sync = vi.spyOn(api, 'syncSocial').mockResolvedValue({ snapshot: snapshot!, answered: [], failed: [] });
    mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings, changed: () => {} }));
    await settle(); mounted.render(); return { api, sync };
}
const names = () => elements(mounted!.tree()).filter(el => el.type === 'strong').map(text);

describe('friends panel layout', () => {
    it('shows the total in a count badge and offers search only above 8 contacts', async () => {
        await panel(snapshotOf(many(8)));
        expect(mounted!.html()).toContain('<span class="count" aria-label="8 friends">8</span>');
        expect(mounted!.input('Search friends')).toBeUndefined();
        mounted!.unmount(); hooks.states = []; hooks.dependencies = []; hooks.cleanups = [];
        await panel(snapshotOf([...many(8), contact('zed', { name: 'Zed', nip05: 'zed@games.test' })]));
        expect(mounted!.html()).toContain('<span class="count" aria-label="9 friends">9</span>');
        expect(mounted!.input('Search friends')).toBeDefined();
    });
    it('filters by name, nip05 and npub case-insensitively and reports no matches', async () => {
        const zed = contact('zed', { name: 'Zed', nip05: 'zed@games.test' });
        const anon = contact('anon');
        await panel(snapshotOf([...many(8), zed, anon]));
        mounted!.change('Search friends', 'person 3'); mounted!.render();
        expect(names()).toEqual(['Person 3']);
        expect(mounted!.html()).toContain('aria-label="10 friends">10</span>');
        mounted!.change('Search friends', 'GAMES.test'); mounted!.render();
        expect(names()).toEqual(['Zed']);
        mounted!.change('Search friends', 'anonexample'); mounted!.render();
        expect(names()).toEqual([shortNpub(anon.npub)]);
        mounted!.change('Search friends', 'nobody'); mounted!.render();
        expect(names()).toEqual([]);
        expect(mounted!.html()).toContain('No friends match &quot;nobody&quot;.');
    });
    it('sorts named contacts alphabetically and npub-only contacts last without mutating the snapshot', async () => {
        const contacts = [contact('x1'), contact('b', { name: 'bob' }), contact('a', { displayName: 'Alice' }), contact('x2'), contact('c', { petname: 'Carol' })];
        const snapshot = snapshotOf(contacts); const before = [...contacts];
        expect(sortContacts(contacts).map(c => c.pubkey)).toEqual(['a', 'b', 'c', 'x1', 'x2']);
        await panel(snapshot);
        expect(names()).toEqual(['Alice', 'bob', 'Carol', shortNpub(contacts[0]!.npub), shortNpub(contacts[3]!.npub)]);
        expect(snapshot.contacts).toEqual(before);
    });
    it('renders initial avatars with a deterministic tint and no images', async () => {
        const alice = contact('aa11', { displayName: 'alice' }); const anon = contact('bb22');
        expect(avatarInitial(alice)).toBe('A'); expect(avatarInitial(anon)).toBe('?');
        expect(avatarTint('aa11')).toBe(avatarTint('aa11'));
        for (const key of ['', 'aa11', 'bb22', 'f'.repeat(64)]) expect([0, 1, 2, 3, 4, 5]).toContain(avatarTint(key));
        await panel(snapshotOf([alice, anon]));
        const html = mounted!.html();
        expect(html).toContain(`<span class="social-avatar tint-${avatarTint('aa11')}" aria-hidden="true">A</span>`);
        expect(html).toContain(`<span class="social-avatar tint-${avatarTint('bb22')}" aria-hidden="true">?</span>`);
        expect(html).not.toContain('<img');
    });
    it('shows nip05 as an unverified claim and the short npub otherwise', async () => {
        const anon = contact('anon');
        await panel(snapshotOf([contact('n', { name: 'Nia', nip05: 'nia@example.test' }), anon]));
        const html = mounted!.html();
        expect(html).toContain('title="claims nia@example.test">claims nia@example.test</span>');
        expect(html).toContain(`<span class="hint social-line mono" title="${anon.npub}">${shortNpub(anon.npub)}</span>`);
        expect(html).not.toMatch(/verified/i);
    });
});

describe('friends panel actions', () => {
    it('warns by the removed friend name after a rejected offline unfollow and keeps the revocation', async () => {
        const ann = contact('b'.repeat(64), { name: 'Ann' });
        const { api } = await panel(snapshotOf([ann]));
        const unfollow = vi.spyOn(api, 'unfollow').mockResolvedValue({ snapshot: snapshotOf([]), acceptedBy: ['wss://accepted.test'], rejectedBy: [],
            offlineUndelivered: [{ pubkey: ann.pubkey, npub: ann.npub }] });
        mounted!.click('Unfollow'); mounted!.render(); mounted!.click('Confirm unfollow'); await settle(); mounted!.render();
        expect(unfollow).toHaveBeenCalledExactlyOnceWith(ann.pubkey);
        expect(mounted!.html()).toContain('aria-label="0 friends"'); expect(mounted!.html()).toContain('No friends yet.');
        expect(mounted!.html()).not.toContain('Confirm unfollow'); expect(mounted!.html()).not.toContain('aria-label="Unfollow Ann"');
        expect(mounted!.html()).toContain('role="alert"');
        expect(mounted!.html()).toContain('Couldn&#x27;t tell Ann you went offline. Their app shows you as offline within 3 minutes.');
        expect(mounted!.html()).not.toContain(ann.npub);
    });
    it('toggles the add form, cancels by clearing and hiding it, and hides it after a follow', async () => {
        const snapshot = snapshotOf([contact('a', { name: 'Ann' })]);
        const { api } = await panel(snapshot);
        expect(mounted!.button('Add friend')).toBeDefined(); expect(mounted!.html()).not.toContain('<form');
        // No DOM here: stand in for the attached input to observe the focus effect.
        const ref = hooks.states.find(state => state !== null && typeof state === 'object' && Object.keys(state).join() === 'current') as { current: unknown };
        const focus = vi.fn(); ref.current = { focus };
        mounted!.click('Add friend'); mounted!.render();
        expect(focus).toHaveBeenCalledOnce();
        expect(mounted!.button('Add friend')).toBeUndefined(); expect(mounted!.html()).toContain('<form');
        expect(mounted!.button('Add')).toBeDefined();
        mounted!.change('Add friend (npub/nprofile)', 'npub1typed'); mounted!.change('Nickname (optional)', 'Pal'); mounted!.render();
        mounted!.click('Cancel'); mounted!.render();
        expect(mounted!.html()).not.toContain('<form'); expect(mounted!.button('Add friend')).toBeDefined();
        mounted!.click('Add friend'); mounted!.render();
        expect(mounted!.input('Add friend (npub/nprofile)')!.props.value).toBe('');
        expect(mounted!.input('Nickname (optional)')!.props.value).toBe('');
        const follow = vi.spyOn(api, 'follow').mockResolvedValue({ snapshot, acceptedBy: [], rejectedBy: [] } satisfies PublishReport);
        mounted!.change('Add friend (npub/nprofile)', 'npub1new'); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(follow).toHaveBeenCalledExactlyOnceWith('npub1new', undefined);
        expect(mounted!.html()).not.toContain('<form'); expect(mounted!.button('Add friend')).toBeDefined();
        mounted!.click('Add friend'); mounted!.render();
        expect(mounted!.input('Add friend (npub/nprofile)')!.props.value).toBe('');
    });
    it('shows a compact Unfollow per row for signing identities and none for watch-only', async () => {
        await panel(snapshotOf([contact('a', { name: 'Ann' })]));
        expect(mounted!.html()).toContain('<button class="social-unfollow" aria-label="Unfollow Ann">Unfollow</button>');
        mounted!.click('Unfollow'); mounted!.render();
        expect(mounted!.html()).toContain('<button class="btn btn-danger">Confirm unfollow</button>');
        mounted!.unmount(); hooks.states = []; hooks.dependencies = []; hooks.cleanups = [];
        await panel(snapshotOf([contact('a', { name: 'Ann' })]), { ...local, kind: 'read-only' });
        expect(mounted!.button('Add friend')).toBeUndefined(); expect(mounted!.html()).not.toContain('Unfollow');
        expect(mounted!.html()).not.toContain('<form');
    });
    it('shows Syncing… while a sync is pending', async () => {
        const snapshot = snapshotOf([]);
        const { sync } = await panel(snapshot);
        expect(mounted!.button('Sync')!.props.disabled).toBe(false);
        let resolve: (report: SyncReport) => void = () => {};
        sync.mockImplementation(() => new Promise<SyncReport>(done => { resolve = done; }));
        mounted!.click('Sync'); mounted!.render();
        expect(mounted!.button('Syncing…')!.props.disabled).toBe(true); expect(mounted!.button('Sync')).toBeUndefined();
        resolve({ snapshot, answered: [], failed: [] }); await settle(); mounted!.render();
        expect(mounted!.button('Sync')!.props.disabled).toBe(false);
    });
    it('shows empty-list text with an add hint only for signing identities', async () => {
        await panel(snapshotOf([]));
        expect(mounted!.html()).toContain('<p>No friends yet.</p><p class="hint">Add one with their npub. You become friends once they follow you back.</p>');
        expect(mounted!.html()).toContain('aria-label="0 friends">0</span>');
        mounted!.unmount(); hooks.states = []; hooks.dependencies = []; hooks.cleanups = [];
        await panel(snapshotOf([]), { ...local, kind: 'read-only' });
        expect(mounted!.html()).toContain('No friends yet.'); expect(mounted!.html()).not.toContain('Add one with their npub.');
    });
    it('offers an Open Settings button without an identity', async () => {
        const settings = vi.fn();
        const { sync } = await panel(null, null, settings);
        expect(sync).not.toHaveBeenCalled();
        expect(mounted!.html()).toContain('<p>Add a Nostr identity to see your friends.</p><button class="btn">Open Settings</button>');
        expect(mounted!.html()).not.toContain('class="count"');
        mounted!.click('Open Settings'); expect(settings).toHaveBeenCalledOnce();
    });
});

// Names (2026-11-30): with no kind 0 profile, each friend saw only the nickname they
// typed (or the key), so one player had a different name on every machine.
describe('your name and friends\' names', () => {
    it('shows a friend\'s own profile name over the nickname you gave them', async () => {
        await panel(snapshotOf([contact('m', { displayName: 'Mac 24GB', petname: 'mac' }), contact('p', { petname: 'PC 1' })]));
        expect(names()).toEqual(['Mac 24GB', 'PC 1']);
    });
    it('asks a player with no profile name for one and saves it as the display name', async () => {
        const { api } = await panel({ ...snapshotOf([]), ownProfile: null });
        expect(mounted!.html()).toContain('You have no name yet');
        expect(mounted!.button('Save name')!.props.disabled).toBe(true);
        const named = { ...snapshotOf([]), ownProfile: { displayName: 'Mac 24GB', name: null, about: null, nip05: null } };
        const update = vi.spyOn(api, 'updateProfile').mockResolvedValue({ snapshot: named, acceptedBy: ['wss://relay.test'], rejectedBy: [] });
        mounted!.change('Your name', '  Mac 24GB '); mounted!.render();
        mounted!.submit(); await settle(); mounted!.render();
        expect(update).toHaveBeenCalledExactlyOnceWith({ displayName: 'Mac 24GB' });
        expect(mounted!.html()).not.toContain('You have no name yet');
        expect(mounted!.input('Your name')).toBeUndefined();
    });
    it('does not ask when the profile has a name, or a watch-only identity', async () => {
        await panel({ ...snapshotOf([]), ownProfile: { displayName: null, name: 'pc1', about: null, nip05: null } });
        expect(mounted!.input('Your name')).toBeUndefined();
        mounted!.unmount(); hooks.states = []; hooks.dependencies = []; hooks.cleanups = [];
        await panel({ ...snapshotOf([]), ownProfile: null }, { kind: 'read-only', pubkey: 'owner', npub: 'npub1exampleowner' });
        expect(mounted!.input('Your name')).toBeUndefined();
    });
});


describe('favorite friends', () => {
    it.each(['queued pins', 'account switch'])('keeps current local favorite preferences through %s', async scenario => {
        const first = 'd'.repeat(64), second = 'e'.repeat(64);
        const ann = contact('a'.repeat(64), { name: 'Ann' });
        const bea = contact('b'.repeat(64), { name: 'Bea' });
        const rows = snapshotOf([ann, bea]);
        const key = (owner: string) => `nosblox.friend-favorites.${owner}`;
        const data = new Map([[key(second), JSON.stringify([bea.pubkey])]]);
        const storage = {
            getItem: vi.fn((name: string) => data.get(name) ?? null),
            setItem: vi.fn((name: string, value: string) => { data.set(name, value); }),
            removeItem: vi.fn((name: string) => { data.delete(name); }),
        };
        vi.stubGlobal('localStorage', storage);
        let owner = first, revision = 0;
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockImplementation(async () => ({ ...local, pubkey: owner }));
        vi.spyOn(api, 'getSocial').mockImplementation(async () => ({ ...rows, owner }));
        const sync = vi.spyOn(api, 'syncSocial').mockImplementation(async () => ({ snapshot: { ...rows, owner }, answered: [], failed: [] }));
        const follow = vi.spyOn(api, 'follow');
        mounted = mount(() => React.createElement(SocialFriends, { api, revision, settings: () => {}, changed: () => {} }));
        const settleView = async () => { await settle(); mounted!.render(); await settle(); mounted!.render(); };
        const button = (name: string) => elements(mounted!.tree()).find(el => el.props['aria-label'] === `Pin ${name} as a favorite`)!;
        await settleView();
        const firstAnn = button('Ann').props.onClick as () => void;
        if (scenario === 'queued pins') {
            const firstBea = button('Bea').props.onClick as () => void;
            firstAnn(); firstBea(); mounted.render();
            expect(data.get(key(first))).toBe(JSON.stringify([ann.pubkey, bea.pubkey]));
            expect(button('Ann').props['aria-pressed']).toBe(true);
            expect(button('Bea').props['aria-pressed']).toBe(true);
        } else {
            owner = second; revision++; mounted.render(); await settleView();
            expect(button('Bea').props['aria-pressed']).toBe(true);
            firstAnn(); mounted.render();
            expect(storage.setItem).not.toHaveBeenCalled();
            expect(button('Ann').props['aria-pressed']).toBe(false);
            owner = first; revision++; mounted.render(); await settleView();
            firstAnn(); mounted.render();
            expect(storage.setItem).not.toHaveBeenCalled();
            expect(button('Bea').props['aria-pressed']).toBe(false);
        }
        expect(data.get(key(second))).toBe(JSON.stringify([bea.pubkey]));
        expect(follow).not.toHaveBeenCalled();
        expect(sync).toHaveBeenCalledTimes(scenario === 'queued pins' ? 1 : 3);
    });
    it('pins mutual friends locally, keeps alphabetical order within groups, and isolates identities', async () => {
        const owner = 'd'.repeat(64), other = 'e'.repeat(64);
        const ann = contact('a'.repeat(64), { name: 'Ann' });
        const bea = contact('b'.repeat(64), { name: 'Bea' });
        const cam = contact('c'.repeat(64), { name: 'Cam' });
        const lou = { ...contact('f'.repeat(64), { name: 'Lou' }), followsMe: false };
        const rows = snapshotOf([cam, lou, ann, bea]);
        const data = new Map<string, string>();
        const storage = {
            getItem: vi.fn((key: string) => data.get(key) ?? null),
            setItem: vi.fn((key: string, value: string) => { data.set(key, value); }),
            removeItem: vi.fn((key: string) => { data.delete(key); }),
        };
        vi.stubGlobal('localStorage', storage);
        const button = (name: string) => elements(mounted!.tree()).find(el => el.props['aria-label'] === `Pin ${name} as a favorite`);
        const click = (name: string) => { (button(name)!.props.onClick as () => void)(); mounted!.render(); };
        const remount = async (pubkey: string) => {
            mounted?.unmount(); hooks.states = []; hooks.dependencies = []; hooks.cleanups = [];
            const result = await panel({ ...rows, owner: pubkey }, { ...local, pubkey });
            mounted!.render();
            return result;
        };
        const { sync, api } = await remount(owner);
        const follow = vi.spyOn(api, 'follow');
        const syncCount = sync.mock.calls.length;
        expect(names()).toEqual(['Ann', 'Bea', 'Cam', 'Lou']);
        expect(button('Lou')).toBeUndefined();
        click('Cam'); click('Bea');
        expect(names()).toEqual(['Bea', 'Cam', 'Ann', 'Lou']);
        expect(button('Cam')!.props['aria-pressed']).toBe(true);
        expect(follow).not.toHaveBeenCalled();
        expect(sync).toHaveBeenCalledTimes(syncCount);
        expect(storage.setItem).toHaveBeenLastCalledWith(`nosblox.friend-favorites.${owner}`, JSON.stringify([cam.pubkey, bea.pubkey]));

        await remount(other);
        expect(names()).toEqual(['Ann', 'Bea', 'Cam', 'Lou']);
        expect(button('Cam')!.props['aria-pressed']).toBe(false);

        await remount(owner);
        expect(names()).toEqual(['Bea', 'Cam', 'Ann', 'Lou']);
        click('Bea');
        expect(names()).toEqual(['Cam', 'Ann', 'Bea', 'Lou']);
        click('Cam');
        expect(storage.removeItem).toHaveBeenCalledExactlyOnceWith(`nosblox.friend-favorites.${owner}`);
        expect(names()).toEqual(['Ann', 'Bea', 'Cam', 'Lou']);
        storage.setItem.mockImplementationOnce(() => { throw new Error('storage disabled'); });
        click('Cam');
        expect(button('Cam')!.props['aria-pressed']).toBe(false);
        expect(mounted!.html()).toContain('Could not save favorites on this device.');
    });
});
