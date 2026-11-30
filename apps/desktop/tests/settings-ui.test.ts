import React, { isValidElement, useState, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IdentityPanel, ProfilePanel, PublishResults, RelaysPanel, SocialSettings, privateRelaysSaved } from '../src/components/SocialSettings';
import { Dialog } from '../src/components/shared';
import { MockApi } from '../src/api/mock';
import type { Identity, PublishReport, RelayEntry, SocialSnapshot } from '../src/api/types';

// Same hook harness as social-components.test.ts: it runs the real handlers and
// state changes without a DOM dependency.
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
        }, useId: () => 'test-id',
        useContext: () => null,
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
    const field = (name: string) => {
        const label = elements(tree).find(el => el.type === 'label' && text(el) === name);
        return label ? elements(label).find(el => el.type === 'input' || el.type === 'textarea')
            : elements(tree).find(el => (el.type === 'input' || el.type === 'textarea') && el.props['aria-label'] === name);
    };
    const button = (name: string) => {
        const buttons = elements(tree).filter(el => el.type === 'button');
        return buttons.find(el => text(el) === name) ?? buttons.find(el => text(el).startsWith(name));
    };
    return {
        render: () => { tree = render(); return tree; },
        tree: () => tree,
        html: () => renderToStaticMarkup(tree),
        text: () => text(tree),
        button,
        click: (name: string) => { const found = button(name); expect(found, name).toBeDefined(); (found!.props.onClick as () => void)(); },
        change: (name: string, value: string) => {
            const input = field(name);
            expect(input, name).toBeDefined(); (input!.props.onChange as (e: unknown) => void)({ target: { value } });
        },
        input: (name: string) => field(name)!,
        submit: () => { const form = elements(tree).find(el => el.type === 'form')!; (form.props.onSubmit as (e: typeof event) => void)(event); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
beforeEach(() => { hooks.states = []; hooks.cursor = 0; hooks.effects = []; hooks.enabled = false; hooks.effectCursor = 0; hooks.dependencies = []; hooks.cleanups = []; });
afterEach(() => { mounted?.unmount(); mounted = undefined; vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

type ReportProps = { report: PublishReport | null; setReport: (report: PublishReport | null) => void };
function withReport<P extends ReportProps>(Panel: (props: P) => React.ReactElement, props: Omit<P, keyof ReportProps>) {
    return mount(() => React.createElement(function Reported() {
        const [report, setReport] = useState<PublishReport | null>(null);
        return Panel({ ...props, report, setReport } as P);
    }));
}
const local: Identity = { kind: 'local', pubkey: 'owner', npub: 'npub1exampleowner' };
const snapshot: SocialSnapshot = { owner: 'owner', ownProfile: null, relays: [], contacts: [], followers: [], syncedAt: null, relayListPublished: false, privateOnly: false };
const relay: RelayEntry = { url: 'wss://one.example.test', read: true, write: true };
const className = (el: Element | undefined) => el?.props.className;

describe('danger buttons', () => {
    it('marks identity Remove, Confirm remove and relay Remove as danger', () => {
        const api = new MockApi(0);
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: local, changed: () => {} }));
        expect(className(mounted.button('Remove'))).toBe('btn btn-danger');
        expect(className(mounted.button('Back up'))).toBe('btn');
        mounted.click('Remove'); mounted.render();
        expect(className(mounted.button('Confirm remove'))).toBe('btn btn-danger');
        mounted.unmount(); hooks.states = [];
        mounted = withReport(RelaysPanel, { api, initial: [relay], changed: () => {} });
        const remove = elements(mounted.tree()).find(el => el.type === 'button' && el.props['aria-label'] === 'Remove relay 1');
        expect(className(remove)).toBe('small-btn small-btn-danger');
    });
});

describe('identity panel', () => {
    it.each([
        ['local', 'Key on this PC', 'Your secret key is stored on this PC, protected by your Windows account.'],
        ['remote', 'Signer app', 'Your signer app holds the key and approves every change.'],
        ['read-only', 'Watch-only', "You can see this identity's friends, but you can't follow, unfollow or edit the profile."],
    ] as const)('shows the %s kind as a pill with one explanatory line', (kind, label, hint) => {
        mounted = mount(() => React.createElement(IdentityPanel, { api: new MockApi(0), identity: { ...local, kind }, changed: () => {} }));
        const heading = elements(mounted.tree()).find(el => el.type === 'h2')!;
        const pill = elements(heading).find(el => el.type === 'span')!;
        expect(className(pill)).toBe('badge b-plain'); expect(text(pill)).toBe(label);
        expect(elements(mounted.tree()).filter(el => el.type === 'p' && className(el) === 'hint').map(text)).toEqual([hint]);
        expect(Boolean(mounted.button('Back up'))).toBe(kind === 'local');
    });
    it('shows Copied on the button for 2 seconds after copying the npub', async () => {
        vi.useFakeTimers();
        const writeText = vi.fn().mockResolvedValue(undefined);
        vi.stubGlobal('navigator', { clipboard: { writeText } });
        mounted = mount(() => React.createElement(IdentityPanel, { api: new MockApi(0), identity: local, changed: () => {} }));
        const row = elements(mounted.tree()).find(el => className(el) === 'social-key')!;
        expect(elements(row).map(el => el.type)).toEqual(['div', 'span', 'button']);
        mounted.click('Copy npub'); await settle(); mounted.render();
        expect(writeText).toHaveBeenCalledExactlyOnceWith(local.npub);
        expect(mounted.button('Copied')).toBeDefined(); expect(mounted.text()).not.toContain('Copied.');
        vi.advanceTimersByTime(1999); mounted.render(); expect(mounted.button('Copied')).toBeDefined();
        vi.advanceTimersByTime(1); mounted.render(); expect(mounted.button('Copy npub')).toBeDefined();
    });
    it('keeps the error text when the clipboard fails', async () => {
        vi.stubGlobal('navigator', { clipboard: { writeText: vi.fn().mockRejectedValue(new Error('denied')) } });
        mounted = mount(() => React.createElement(IdentityPanel, { api: new MockApi(0), identity: local, changed: () => {} }));
        mounted.click('Copy npub'); await settle(); mounted.render();
        expect(mounted.text()).toContain('Could not copy. Select and copy the text yourself.');
        expect(mounted.button('Copy npub')).toBeDefined();
    });
    it('lists the five identity choices in order with their hints', async () => {
        const api = new MockApi(0); await api.removeIdentity(true);
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed: () => {} }));
        expect(mounted.text()).toContain('Choose how nosblox should hold your Nostr identity.');
        const choices = elements(mounted.tree()).filter(el => el.type === 'button');
        expect(choices.map(el => [text(elements(el.props.children)[0]), text(elements(el.props.children)[1])])).toEqual([
            ['Create new', 'Make a new Nostr identity on this PC.'],
            ['Use a signer app', 'Keep your key in nsec.app, Amber or a bunker. Safest.'],
            ['Import key', 'Use an nsec you already have.'],
            ['Restore backup', 'Use an ncryptsec backup and its password.'],
            ['Watch an npub', "See someone's friends without signing anything."],
        ]);
        expect(choices.map(className)).toEqual(['settings-choice is-primary', 'settings-choice', 'settings-choice', 'settings-choice', 'settings-choice']);
        for (const choice of choices) expect(text(choice).startsWith(text(elements(choice.props.children)[0]))).toBe(true);
    });
    it.each(['Use a signer app', 'Import key', 'Restore backup', 'Watch an npub'])('%s opens its dialog', async title => {
        const api = new MockApi(0); await api.removeIdentity(true);
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed: () => {} }));
        mounted.click(title); mounted.render();
        expect(elements(mounted.tree()).find(el => el.type === Dialog)!.props.title).toBe(title);
    });
    it('Create new still creates an identity', async () => {
        const api = new MockApi(0); await api.removeIdentity(true);
        const create = vi.spyOn(api, 'createIdentity'); const changed = vi.fn();
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed }));
        mounted.click('Create new'); await settle(); mounted.render();
        expect(create).toHaveBeenCalledOnce(); expect(changed).toHaveBeenCalledOnce();
        expect(elements(mounted.tree()).find(el => el.type === Dialog)!.props.title).toBe('Back up identity');
    });
});

describe('publish results', () => {
    const report = (acceptedBy: string[], rejectedBy: PublishReport['rejectedBy']): PublishReport => ({ snapshot, acceptedBy, rejectedBy });
    it('summarizes accepted relays and lists rejected hosts with plain reasons', () => {
        const html = renderToStaticMarkup(PublishResults({ report: report(['wss://a.example.test', 'wss://b.example.test'], [{ url: 'wss://rejected.example.test:7777/path', error: 'PUBLISH_FAILED: detail' }]) })!);
        expect(html).toContain('role="status"'); expect(html).toContain('<p>Saved to 2 of 3 relays.</p>');
        expect(html.match(/<li>/g)).toHaveLength(1);
        expect(html).toContain('<li>rejected.example.test:7777: No relay accepted the change, so nothing was changed.</li>');
        expect(html).not.toContain('wss://');
    });
    it('uses singular wording for one relay and falls back to the raw URL', () => {
        expect(renderToStaticMarkup(PublishResults({ report: report(['wss://a.example.test'], []) })!)).toContain('Saved to 1 of 1 relay.');
        const html = renderToStaticMarkup(PublishResults({ report: report(['wss://a.example.test'], [{ url: 'not a url', error: 'RELAY_UNREACHABLE: detail' }]) })!);
        expect(html).toContain('Saved to 1 of 2 relays.'); expect(html).toContain('<li>not a url: Couldn&#x27;t reach any relay.</li>');
    });
    it('marks a save that no relay accepted as an error', () => {
        const html = renderToStaticMarkup(PublishResults({ report: report([], [{ url: 'wss://a.example.test', error: 'PUBLISH_FAILED: detail' }]) })!);
        expect(html).toContain('role="status"'); expect(html).toContain('<p class="error-text">Not saved: no relay accepted it.</p>');
        expect(html).not.toContain('Saved to');
    });
    it('a save that asked no relay is an error unless the caller says why (JF7: all-private relays read "Not saved")', () => {
        expect(renderToStaticMarkup(PublishResults({ report: report([], []) })!)).toContain('Not saved: no relay accepted it.');
        const html = renderToStaticMarkup(PublishResults({ report: report([], []), unsent: privateRelaysSaved })!);
        expect(html).toContain(`<p>${privateRelaysSaved}</p>`); expect(html).not.toContain('error-text');
        // A relay that refused is still a failure, whatever the caller says.
        expect(renderToStaticMarkup(PublishResults({ report: report([], [{ url: 'wss://a.example.test', error: 'PUBLISH_FAILED: x' }]), unsent: privateRelaysSaved })!)).toContain('Not saved');
    });
    it('the relays panel explains a private-only save and nothing else', () => {
        for (const privateOnly of [true, false]) {
            const report: PublishReport = { snapshot: { ...snapshot, privateOnly }, acceptedBy: [], rejectedBy: [] };
            mounted = mount(() => React.createElement(RelaysPanel, { api: new MockApi(0), initial: [relay], changed: () => {}, report, setReport: () => {} }));
            expect(elements(mounted.tree()).find(el => el.type === PublishResults)!.props.unsent).toBe(privateOnly ? privateRelaysSaved : undefined);
            mounted.unmount(); hooks.states = [];
        }
    });
    it('renders nothing without a report', () => { expect(PublishResults({ report: null })).toBeNull(); });
});

describe('reports survive the save remount', () => {
    // Renders SocialSettings and one of its panels inline. A changed key drops the
    // panel's hook state, as React does when it remounts the keyed panel.
    function Settings({ api, revision, saved, panel, keys }: { api: MockApi; revision: number; saved: () => void; panel: typeof RelaysPanel | typeof ProfilePanel; keys: unknown[] }) {
        const tree = SocialSettings({ api, revision, saved });
        const start = hooks.cursor;
        const element = elements(tree).find(el => el.type === panel);
        if (!element) return React.createElement('p', null, 'Loading');
        if (keys.at(-1) !== element.key) { hooks.states.splice(start); keys.push(element.key); }
        return (element.type as (props: unknown) => React.ReactElement)(element.props);
    }
    async function setup(panel: typeof RelaysPanel | typeof ProfilePanel, after: SocialSnapshot, saveReport: PublishReport) {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
        const get = vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        const save = vi.spyOn(api, panel === RelaysPanel ? 'setRelays' : 'updateProfile').mockImplementation(async () => { get.mockResolvedValue(after); return saveReport; });
        let revision = 0; const keys: unknown[] = [];
        mounted = mount(() => React.createElement(Settings, { api, revision, saved: () => { revision++; }, panel, keys }));
        await settle(); mounted.render();
        return { save, keys, revision: () => revision };
    }
    it('keeps the relay report after the panel remounts and clears it on the next edit', async () => {
        const after = { ...snapshot, relays: [relay] };
        const { save, keys, revision } = await setup(RelaysPanel, after, { snapshot: after, acceptedBy: [relay.url], rejectedBy: [] });
        mounted!.click('Add relay'); mounted!.render(); mounted!.change('Relay 1 URL', relay.url); mounted!.render();
        mounted!.submit(); await settle(); mounted!.render();
        expect(save).toHaveBeenCalledExactlyOnceWith([relay]); expect(revision()).toBe(1);
        await settle(); mounted!.render();
        expect(keys).toEqual([JSON.stringify([]), JSON.stringify([relay])]);
        expect(mounted!.html()).toContain('Saved to 1 of 1 relay.');
        expect(mounted!.input('Relay 1 URL').props.value).toBe(relay.url);
        expect(mounted!.button('Save relays')!.props.disabled).toBe(true);
        mounted!.change('Relay 1 URL', 'wss://two.example.test'); mounted!.render();
        expect(mounted!.html()).not.toContain('Saved to');
    });
    it('keeps the profile report after the panel remounts and clears it on the next edit', async () => {
        const after = { ...snapshot, ownProfile: { name: 'New', displayName: null, about: null, nip05: null } };
        const { save, keys, revision } = await setup(ProfilePanel, after, { snapshot: after, acceptedBy: ['wss://a.example.test'], rejectedBy: [{ url: 'wss://b.example.test', error: 'PUBLISH_FAILED: detail' }] });
        mounted!.change('Name', 'New'); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(save).toHaveBeenCalledExactlyOnceWith({ name: 'New' }); expect(revision()).toBe(1);
        await settle(); mounted!.render();
        expect(keys).toEqual([JSON.stringify(null), JSON.stringify(after.ownProfile)]);
        expect(mounted!.html()).toContain('Saved to 1 of 2 relays.'); expect(mounted!.html()).toContain('b.example.test: ');
        expect(mounted!.input('Name').props.value).toBe('New');
        mounted!.change('About', 'Hi'); mounted!.render();
        expect(mounted!.html()).not.toContain('Saved to');
    });
    it('clears the report when a new save starts', async () => {
        const api = new MockApi(0);
        let resolve: (report: PublishReport) => void = () => {};
        vi.spyOn(api, 'updateProfile').mockImplementationOnce(async () => ({ snapshot, acceptedBy: ['wss://a.example.test'], rejectedBy: [] }))
            .mockImplementationOnce(() => new Promise(done => { resolve = done; }));
        mounted = withReport(ProfilePanel, { api, profile: null, changed: () => {} });
        mounted.change('Name', 'One'); mounted.render(); mounted.submit(); await settle(); mounted.render();
        expect(mounted.html()).toContain('Saved to 1 of 1 relay.');
        mounted.submit(); mounted.render();
        expect(mounted.html()).not.toContain('Saved to');
        resolve({ snapshot, acceptedBy: [], rejectedBy: [] }); await settle();
    });
});

describe('unsaved changes', () => {
    it('enables Save relays only when rows differ and adds a relay row', () => {
        mounted = withReport(RelaysPanel, { api: new MockApi(0), initial: [relay], changed: () => {} });
        expect(mounted.text()).toContain("Read relays are where nosblox looks for your friends' updates. Write relays are where your changes are published.");
        expect(elements(mounted.tree()).filter(el => el.type === 'label').map(text)).toEqual(['Read', 'Write', "Private — don't publish"]);
        expect(mounted.button('Save relays')!.props.disabled).toBe(true); expect(mounted.text()).not.toContain('Unsaved changes');
        mounted.change('Relay 1 URL', 'wss://two.example.test'); mounted.render();
        expect(mounted.button('Save relays')!.props.disabled).toBe(false); expect(mounted.text()).toContain('Unsaved changes');
        mounted.change('Relay 1 URL', relay.url); mounted.render();
        expect(mounted.button('Save relays')!.props.disabled).toBe(true);
        // The harness attaches no DOM refs; stand in for the last row's input.
        const focus = vi.fn(); const lastInput = mounted.input('Relay 1 URL').props.ref as { current: unknown };
        lastInput.current = { focus };
        expect(mounted.button('Add row')).toBeUndefined();
        mounted.click('Add relay'); mounted.render();
        expect(mounted.input('Relay 2 URL').props.value).toBe(''); expect(focus).toHaveBeenCalledOnce();
        expect(mounted.input('Relay 2 URL').props.ref).toBe(lastInput); expect(mounted.input('Relay 1 URL').props.ref).toBeUndefined();
        expect(mounted.button('Save relays')!.props.disabled).toBe(true); expect(mounted.text()).toContain('Unsaved changes');
        mounted.change('Relay 2 URL', 'wss://new.example.test'); mounted.render();
        expect(mounted.button('Save relays')!.props.disabled).toBe(false);
    });
    it('enables Save profile only when a field differs and counts about characters', () => {
        mounted = withReport(ProfilePanel, { api: new MockApi(0), profile: { name: 'Name', displayName: null, about: 'About', nip05: null }, changed: () => {} });
        expect(mounted.button('Save profile')!.props.disabled).toBe(true); expect(mounted.text()).not.toContain('Unsaved changes');
        expect(mounted.text()).toContain('5/500');
        mounted.change('About', 'About me'); mounted.render();
        expect(mounted.button('Save profile')!.props.disabled).toBe(false); expect(mounted.text()).toContain('Unsaved changes');
        expect(mounted.text()).toContain('8/500');
        mounted.change('About', 'About'); mounted.render();
        expect(mounted.button('Save profile')!.props.disabled).toBe(true); expect(mounted.text()).not.toContain('Unsaved changes');
    });
});
