// Where a tip can start and what the window draws around it (verification-and-tips.md 3.10):
// the Tip action on a friend row, the package Tip button only when the package has 1 to 8
// recipients, the QR code as SVG shapes, and the "Invoices shown" history.
import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SocialFriends } from '../src/components/SocialFriends';
import { FriendsContent } from '../src/components/Friends';
import { PlayTogether } from '../src/screens/PlayTogetherScreen';
import { PackageScreen } from '../src/screens/PackageScreen';
import { SettingsScreen } from '../src/screens/SettingsScreen';
import { QUIET_ZONE, QrCode, qrPath } from '../src/components/QrCode';
import { ZapHistory, ZapHistoryRows, historyRecipient } from '../src/components/ZapHistory';
import { reviewShortcut } from '../src/App';
import { MockApi } from '../src/api/mock';
import { exampleMatrix } from '../src/api/mockZap';
import { friendFixtures } from '../src/api/fixtures';
import { zapTexts } from '../src/api/zap';
import type { Contact, Identity, LauncherApi, SocialSnapshot, ZapHistoryEntry } from '../src/api/types';
import packageScreenSource from '../src/screens/PackageScreen.tsx?raw';
import mainSource from '../src/main.tsx?raw';
import appSource from '../src/App.tsx?raw';

const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
const mode = vi.hoisted(() => ({ mock: false, zapTips: true }));
vi.mock('../src/features', () => ({ get mockMode() { return mode.mock; },
    features: { invites: true, social: false, tips: false, get zapTips() { return mode.zapTips; }, create: false, friends: true, identity: true, settings: true, exampleCatalog: false } }));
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
        useId: () => 'zap-entry-id',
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
    return {
        render: () => { tree = render(); return tree; }, tree: () => tree,
        html: () => renderToStaticMarkup(tree), button,
        click: (name: string) => { expect(button(name), name).toBeDefined(); (button(name)!.props.onClick as () => void)(); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
function reset() { mounted?.unmount(); mounted = undefined; hooks.states = []; hooks.dependencies = []; hooks.cleanups = []; hooks.effects = []; hooks.enabled = false; }
beforeEach(() => { reset(); mode.mock = false; mode.zapTips = true; });
afterEach(() => { reset(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const local: Identity = { kind: 'local', pubkey: 'owner', npub: 'npub1exampleowner' };
const ann: Contact = { pubkey: 'b'.repeat(64), npub: 'npub1exampleann', petname: null, relayHint: null, profile: { name: 'Ann', displayName: null, about: null, nip05: null }, followsMe: true };
const snapshot: SocialSnapshot = { owner: 'owner', ownProfile: null, relays: [], contacts: [ann], followers: [], syncedAt: null, relayListPublished: false, privateOnly: false };
async function friends(identity: Identity, tip?: (contact: Contact) => void) {
    const api = new MockApi(0);
    vi.spyOn(api, 'getIdentity').mockResolvedValue(identity);
    vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
    vi.spyOn(api, 'syncSocial').mockResolvedValue({ snapshot, answered: [], failed: [] });
    mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed: () => {}, tip }));
    await settle(); mounted.render();
}

describe('Tip on a friend row', () => {
    it('shows Tip on each row and hands the contact to the dialog opener', async () => {
        const tip = vi.fn();
        await friends(local, tip);
        expect(mounted!.html()).toContain('<button class="social-tip" aria-label="Tip Ann">Tip</button>');
        // Unfollow is unchanged beside it.
        expect(mounted!.html()).toContain('<button class="social-unfollow" aria-label="Unfollow Ann">Unfollow</button>');
        mounted!.click('Tip');
        expect(tip).toHaveBeenCalledExactlyOnceWith(ann);
    });
    it('shows no Tip without an opener', async () => {
        await friends(local);
        expect(mounted!.html()).not.toContain('social-tip'); expect(mounted!.button('Tip')).toBeUndefined();
    });
    it('still offers Tip to a watch-only identity: a private tip needs no signature', async () => {
        await friends({ ...local, kind: 'read-only' }, vi.fn());
        expect(mounted!.html()).toContain('<button class="social-tip social-tip-only" aria-label="Tip Ann">Tip</button>');
        expect(mounted!.html()).not.toContain('Unfollow');
    });
    it('passes the opener to Play together only while zap tips are on, as a contact target', () => {
        const tip = vi.fn();
        const rail = (PlayTogether as (props: Parameters<typeof PlayTogether>[0]) => React.ReactElement)({ api: {} as LauncherApi, revision: 0, open: vi.fn(), notify: vi.fn(), tip });
        const panel = elements(rail).find(el => el.type === SocialFriends)!;
        (panel.props.tip as (contact: Contact) => void)(ann);
        expect(tip).toHaveBeenCalledExactlyOnceWith({ target: { kind: 'contact', pubkey: ann.pubkey }, label: 'Ann' });
        mode.zapTips = false;
        const off = (PlayTogether as (props: Parameters<typeof PlayTogether>[0]) => React.ReactElement)({ api: {} as LauncherApi, revision: 0, open: vi.fn(), notify: vi.fn(), tip });
        expect(elements(off).find(el => el.type === SocialFriends)!.props.tip).toBeUndefined();
        // Control: no opener, no Tip, whatever the flag.
        mode.zapTips = true;
        const none = (PlayTogether as (props: Parameters<typeof PlayTogether>[0]) => React.ReactElement)({ api: {} as LauncherApi, revision: 0, open: vi.fn(), notify: vi.fn() });
        expect(elements(none).find(el => el.type === SocialFriends)!.props.tip).toBeUndefined();
    });
    it('gives the mock rail the same action', () => {
        const tip = vi.fn();
        const html = renderToStaticMarkup(React.createElement(FriendsContent, { friends: friendFixtures, open: vi.fn(), tip }));
        expect(html.match(/aria-label="Tip /g)).toHaveLength(friendFixtures.length);
        expect(html).toContain('<button class="small-btn" aria-label="Tip Alex">Tip</button>');
        expect(renderToStaticMarkup(React.createElement(FriendsContent, { friends: friendFixtures, open: vi.fn() }))).not.toContain('Tip');
    });
});

describe('package Tip button', () => {
    async function screen(count: number, tip = vi.fn()) {
        vi.stubGlobal('document', {});
        const api = new MockApi(0);
        const pkg = await api.getPackage('skycraft');
        vi.spyOn(api, 'getPackage').mockResolvedValue({ ...pkg, tipRecipientCount: count });
        mounted = mount(() => React.createElement(PackageScreen, { api, id: 'skycraft', revision: 0, autoPlay: false, back: vi.fn(), invite: vi.fn(), tip, refresh: vi.fn(), notify: vi.fn() }));
        await settle(); mounted.render();
        return tip;
    }
    it.each([[0, false], [1, true], [8, true], [9, false]])('with %i recipients: shown=%s', async (count, shown) => {
        await screen(count);
        expect(Boolean(mounted!.button('ϟ Tip creators'))).toBe(shown);
    });
    it('opens the dialog for this package, sending only its id and title', async () => {
        const tip = await screen(2);
        mounted!.click('ϟ Tip creators');
        expect(tip).toHaveBeenCalledExactlyOnceWith({ target: { kind: 'package', packageId: 'skycraft' }, label: 'SkyCraft' });
    });
    it('is hidden while zap tips are off', async () => {
        mode.zapTips = false;
        await screen(2);
        expect(mounted!.button('ϟ Tip creators')).toBeUndefined();
    });
    it('has one package Tip button, gated by zapTips and the recipient count, never by the old flag', () => {
        const source = packageScreenSource;
        expect(source.match(/Tip creators/g)).toHaveLength(1);
        expect(source).toContain('features.zapTips && pkg.tipRecipientCount >= 1 && pkg.tipRecipientCount <= MAX_RECIPIENTS');
        expect(source).not.toContain('features.tips');
    });
});

describe('the tip dialog opens only from a Tip action', () => {
    it('no shortcut and no review parameter produces it', () => {
        for (const code of ['KeyT', 'KeyZ', 'KeyD', 'KeyP'])
            for (const ctrlKey of [true, false]) for (const shiftKey of [true, false])
                expect(reviewShortcut({ ctrlKey, shiftKey, code })).not.toBe('zap');
        const main = mainSource;
        expect(main).toContain("modal: modal === 'tip' || modal === 'invite' ? modal : null");
        expect(main).not.toContain("'zap'");
        const app = appSource;
        expect(app).toContain("modal: 'tip' | 'invite' | null;");
        expect(app).toContain("modal === 'zap' && zapRequest && features.zapTips");
        expect(app.match(/setModal\('zap'\)/g)).toHaveLength(1);
    });
});

describe('QR code drawn from the backend matrix', () => {
    const rows = ['1101', '0000', '0110', '1111'].map(row => row.padEnd(21, '0')).concat(Array.from({ length: 17 }, () => '0'.repeat(21)));
    const matrix = { size: 21, rows };
    it('draws SVG shapes with a quiet zone, an accessible name and no inline style', () => {
        const html = renderToStaticMarkup(React.createElement(QrCode, { matrix, label: 'QR code of the invoice' }));
        expect(QUIET_ZONE).toBe(4);
        expect(html).toContain('<svg class="qr-code" role="img" aria-label="QR code of the invoice" viewBox="0 0 29 29" shape-rendering="crispEdges">');
        expect(html).toContain('<rect width="29" height="29" fill="#fff"></rect>');
        expect(html).toContain('<path d="M4 4h2v1h-2zM7 4h1v1h-1zM5 6h2v1h-2zM4 7h4v1h-4z" fill="#000"></path>');
        expect(html).not.toMatch(/\sstyle=|<canvas|<img|<text/);
    });
    it('covers every dark module exactly once', () => {
        const example = exampleMatrix('coverage');
        const drawn = [...qrPath(example).matchAll(/h(\d+)v1/g)].reduce((sum, run) => sum + Number(run[1]), 0);
        expect(drawn).toBe(example.rows.join('').split('1').length - 1);
        expect(qrPath({ size: 21, rows: Array.from({ length: 21 }, () => '0'.repeat(21)) })).toBe('');
    });
    it('stamps the mock noise so it cannot pass for a code', () => {
        const html = renderToStaticMarkup(React.createElement(QrCode, { matrix: exampleMatrix('x'), label: zapTexts.example, example: true }));
        expect(html).toContain('aria-label="Example code, not a real invoice"');
        expect(html).toContain('>EXAMPLE</text>');
        expect(html).not.toMatch(/\sstyle=/);
    });
});

describe('Invoices shown', () => {
    const entry = (over: Partial<ZapHistoryEntry> = {}): ZapHistoryEntry => ({ time: 1790000000, targetKind: 'contact', recipient: ann.pubkey, amountSat: 1500, mode: 'public', providerDomain: 'wallet.test', paymentHash: 'c'.repeat(64), state: 'watch-ended', ...over });
    const render = (entries: ZapHistoryEntry[]) => renderToStaticMarkup(React.createElement(ZapHistoryRows, { entries, contacts: [ann] }));
    it('names the recipient, amount, mode and provider, newest first, with no payment word', () => {
        const html = render([entry({ time: 1790000000 }), entry({ time: 1790000600, amountSat: 21, mode: 'private', recipient: 'e'.repeat(64), state: 'no-receipt-expected' })]);
        expect(html.indexOf('21 sats')).toBeLessThan(html.indexOf('1,500 sats'));
        expect(html).toContain('<b>1,500 sats</b> to <bdi>Ann</bdi> · Public zap · <bdi>wallet.test</bdi>');
        expect(html).toContain('<b>21 sats</b> to <bdi>eeeeeeee…eeee</bdi> · Private tip');
        expect(html).not.toMatch(/\b(paid|sent|done|complete)\b/i);
        expect(historyRecipient(entry(), [])).toBe('bbbbbbbb…bbbb');
    });
    it('adds the receipt line only to receipt-seen rows', () => {
        for (const state of ['watch-ended', 'invoice-expired', 'no-receipt-expected'] as const) expect(render([entry({ state })])).not.toContain('Receipt');
        expect(render([entry({ state: 'receipt-seen' })])).toContain(' · Receipt reported by the provider');
    });
    it('escapes a provider host and says so when nothing was shown', () => {
        const html = render([entry({ providerDomain: `wallet${String.fromCodePoint(0x202E)}.test` })]);
        expect(html).toContain('<bdi>wallet\\u{202E}.test</bdi>');
        expect(render([])).toBe('<p>No invoice has been shown yet.</p>');
    });
    it('loads the list under its title, and treats a missing identity as an empty list', async () => {
        const api = new MockApi(0);
        vi.spyOn(api.zap, 'history').mockResolvedValue([entry({ state: 'receipt-seen' })]);
        mounted = mount(() => React.createElement(ZapHistory, { api, revision: 0 }));
        await settle(); mounted.render();
        expect(mounted.html()).toContain('<h2>Invoices shown</h2>');
        expect(mounted.html()).toContain('Receipt reported by the provider');
        reset();
        vi.spyOn(api.zap, 'history').mockRejectedValue(new Error('IDENTITY_MISSING: none'));
        mounted = mount(() => React.createElement(ZapHistory, { api, revision: 0 }));
        await settle(); mounted.render();
        expect(mounted.html()).toContain('No invoice has been shown yet.'); expect(mounted.html()).not.toContain('role="alert"');
        reset();
        vi.spyOn(api.zap, 'history').mockRejectedValue(new Error('IO: C:/Users/someone/zaps.json is locked'));
        mounted = mount(() => React.createElement(ZapHistory, { api, revision: 0 }));
        await settle(); mounted.render();
        expect(mounted.html()).toContain('role="alert"'); expect(mounted.html()).not.toContain('someone');
        // A failure with no known code gets the list's own sentence, not the tip dialog's and not the raw text.
        reset();
        vi.spyOn(api.zap, 'history').mockRejectedValue(new Error('unknown command zap_history'));
        mounted = mount(() => React.createElement(ZapHistory, { api, revision: 0 }));
        await settle(); mounted.render();
        expect(mounted.html()).toContain('The list of shown invoices could not be loaded. Try again.');
        expect(mounted.html()).not.toContain('zap_history'); expect(mounted.html()).not.toContain('Close this dialog');
    });
    it('sits in Settings while zap tips are on', () => {
        const html = (on: boolean) => { mode.zapTips = on; return renderToStaticMarkup(React.createElement(SettingsScreen, { api: {} as LauncherApi, revision: 0, saved: () => {}, notify: () => {} })); };
        expect(html(true)).toContain('Invoices shown');
        expect(html(false)).not.toContain('Invoices shown');
    });
});
