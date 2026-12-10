// The tip dialog (docs/design/verification-and-tips.md 3.2, 3.10): who and where before any
// provider is contacted, the review before Confirm, one invoice per recipient only when asked,
// and no wording of a payment result. Mock data only; nothing is contacted or opened.
import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ZapDialog, recipientName } from '../src/components/ZapDialog';
import { LabBanner } from '../src/components/LabBanner';
import { MockApi } from '../src/api/mock';
import { exampleMatrix } from '../src/api/mockZap';
import { EXPIRY_TICK_MS, RECEIPT_POLL_MS, zapTexts } from '../src/api/zap';
import type { TipApi, ZapInvoice, ZapNetwork, ZapReceiptState, ZapResolved, ZapSession, ZapTarget } from '../src/api/types';
import appSource from '../src/App.tsx?raw';

// Same DOM-free hook harness as the friends and invite tests; handlers, effects and cleanup are real.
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
        useId: () => 'zap-test-id',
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
    const button = (name: string) => elements(tree).find(el => el.type === 'button' && text(el).startsWith(name));
    return {
        render: () => { tree = render(); return tree; },
        html: () => renderToStaticMarkup(tree), button,
        click: (name: string) => { expect(button(name), name).toBeDefined(); expect(button(name)!.props.disabled, `${name} is disabled`).not.toBe(true); (button(name)!.props.onClick as () => void)(); },
        amount: (value: string) => { (elements(tree).find(el => el.type === 'input')!.props.onChange as (event: unknown) => void)({ target: { value } }); },
        comment: (value: string) => { (elements(tree).find(el => el.type === 'textarea' && !el.props.readOnly)!.props.onChange as (event: unknown) => void)({ target: { value } }); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
function reset() { mounted?.unmount(); mounted = undefined; hooks.states = []; hooks.dependencies = []; hooks.cleanups = []; hooks.effects = []; hooks.enabled = false; }
beforeEach(reset);
afterEach(() => { reset(); vi.useRealTimers(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const friend = 'a'.repeat(64);
const contact: ZapTarget = { kind: 'contact', pubkey: friend };
const pack: ZapTarget = { kind: 'package', packageId: 'skycraft' };
const RLO = String.fromCodePoint(0x202E);
const BELL = String.fromCodePoint(0x07);
async function open(target: ZapTarget = contact, api: { zap: TipApi } = new MockApi(0), label = target.kind === 'contact' ? 'Alex' : 'SkyCraft') {
    const onClose = vi.fn();
    mounted = mount(() => React.createElement(ZapDialog, { api, request: { target, label }, onClose }));
    await settle(); mounted.render();
    return { api, onClose };
}
const step = async (name: string) => { mounted!.click(name); await settle(); mounted!.render(); };
/** Continue, pick a mode, review and confirm: the first invoice is on screen. */
async function toInvoice(mode = 'Private tip', amount = '500') {
    await step('Continue');
    mounted!.amount(amount); mounted!.click(mode); mounted!.render();
    await step('Review tip');
    await step('Confirm and get invoice');
}
const count = (calls: readonly string[], name: string) => calls.filter(call => call === name).length;

/** A hand-built backend for cases the mock does not produce. */
function fake(over: Partial<TipApi> & { session?: ZapSession; invoice?: Partial<ZapInvoice>; callback?: string } = {}): { zap: TipApi } {
    const session = over.session ?? { sessionId: 'fake-session', recipients: [{ pubkey: friend, npub: 'npub1examplefriend', name: 'Ann', role: '', weight: 1, address: 'ann@wallet.test', providerDomain: 'wallet.test' }] };
    const invoice: ZapInvoice = { zapId: 'fake-zap', amountSat: 500, invoice: 'lnbc5u1examplenotreal', qr: exampleMatrix('fake'), expiresAt: Math.floor(Date.now() / 1000) + 3600, receiptExpected: true, ...over.invoice };
    return { zap: {
        open: vi.fn(async () => session),
        resolve: vi.fn(async () => ({ recipients: session.recipients.map(() => ({ canZap: true, minSat: 1, maxSat: 1000000, commentMax: 140, callbackDomain: over.callback ?? 'wallet.test' })), modes: ['public', 'anonymous', 'private'] as const })),
        review: vi.fn(async input => ({ shares: session.recipients.map((_, recipientIndex) => ({ recipientIndex, amountSat: Math.floor(input.totalSat / session.recipients.length) })) })),
        prepare: vi.fn(async () => invoice),
        openWallet: vi.fn(async () => undefined),
        status: vi.fn(async (): Promise<ZapReceiptState> => 'waiting'),
        close: vi.fn(async () => undefined),
        history: vi.fn(async () => []),
        network: vi.fn(async (): Promise<ZapNetwork> => 'mainnet'),
        ...over,
    } as TipApi };
}

describe('tip dialog: nothing reaches a provider before Continue', () => {
    it('shows the recipient, full npub, Lightning address and provider, and only reads profiles', async () => {
        const { api } = await open();
        const calls = (api as MockApi).zap.calls;
        expect(calls).toEqual(['open']);
        const html = mounted!.html();
        expect(html).toContain('Tip Alex</h2>');
        expect(html).toContain('<span class="mono zap-key">npub1examplealex</span>');
        expect(html).toContain('Lightning address: <bdi>friend@wallet.example.invalid</bdi>');
        expect(html).toContain('Provider: <bdi>wallet.example.invalid</bdi>');
        expect(html).toContain('<p class="zap-provider">Continuing contacts <bdi>wallet.example.invalid</bdi>. It will see your IP address.</p>');
        expect(html).toContain(zapTexts.providersLead);
        expect(html).not.toContain('Custom amount');
        // Waiting and re-rendering contacts nothing: only the Continue click does.
        await settle(); mounted!.render(); await settle();
        expect(calls).toEqual(['open']);
        await step('Continue');
        expect(calls).toEqual(['open', 'resolve']);
        expect(mounted!.html()).toContain('Custom amount');
    });
    it('lists each distinct provider of a package once, with roles and weights', async () => {
        await open(pack);
        const html = mounted!.html();
        expect(html).toContain('Tip SkyCraft’s creators</h2>');
        expect(html.match(/class="zap-provider"/g)).toHaveLength(2);
        expect(html).toContain('Continuing contacts <bdi>author.example.invalid</bdi>. It will see your IP address.');
        expect(html).toContain('Continuing contacts <bdi>component.example.invalid</bdi>. It will see your IP address.');
        expect(html).toContain('<bdi>author</bdi> · weight 80');
        const same = fake({ session: { sessionId: 's', recipients: [0, 1].map(i => ({ pubkey: `${i}`.repeat(64), npub: `npub1example${i}`, name: `R${i}`, role: 'author', weight: 1, address: `r${i}@one.test`, providerDomain: 'one.test' })) } });
        reset(); await open(pack, same);
        expect(mounted!.html().match(/class="zap-provider"/g)).toHaveLength(1);
    });
    it('shows a fixed message when opening is refused, never the remote text', async () => {
        await open(contact, fake({ open: vi.fn(async () => { throw new Error('ZAP_NO_ADDRESS: profile said <b>pay here</b>'); }) }));
        expect(mounted!.html()).toContain(`<p class="error-text" role="alert">${zapTexts.errors.ZAP_NO_ADDRESS}</p>`);
        expect(mounted!.html()).not.toContain('pay here');
        expect(mounted!.button('Close')).toBeDefined(); expect(mounted!.button('Continue')).toBeUndefined();
        reset();
        await open(contact, fake({ open: vi.fn(async () => { throw new Error('boom from a relay'); }) }));
        expect(mounted!.html()).toContain(zapTexts.errorOther); expect(mounted!.html()).not.toContain('boom');
    });
    it('stays on the provider step with a fixed message when a provider refuses', async () => {
        const api = fake({ resolve: vi.fn(async () => { throw new Error('ZAP_PROVIDER_ERROR: reason: try our premium plan'); }) });
        await open(contact, api);
        await step('Continue');
        expect(mounted!.html()).toContain(zapTexts.errors.ZAP_PROVIDER_ERROR);
        expect(mounted!.html()).not.toContain('premium');
        expect(mounted!.button('Continue')).toBeDefined(); expect(mounted!.html()).not.toContain('Custom amount');
        expect(mounted!.html()).not.toContain(zapTexts.providersLead);
    });
    it('stops saying that no provider was contacted once Continue is pressed', async () => {
        let refuse: (error: Error) => void = () => {};
        const api = fake({ resolve: vi.fn(() => new Promise<ZapResolved>((_, reject) => { refuse = reject; })) });
        await open(contact, api);
        expect(mounted!.html()).toContain(`<p>${zapTexts.providersLead}</p>`);
        // While the request is out, and after it is refused, the provider may have seen the player.
        await step('Continue');
        expect(mounted!.button('Contacting…')).toBeDefined();
        expect(mounted!.html()).not.toContain(zapTexts.providersLead);
        refuse(new Error('ZAP_PROVIDER_INVALID: reply was not JSON'));
        await settle(); mounted!.render();
        const html = mounted!.html();
        expect(html).not.toContain(zapTexts.providersLead);
        expect(html).not.toMatch(/contacted no/i);
        expect(html).toContain(`<p>${zapTexts.providersCheck}</p>`);
        expect(html).toContain(`<p class="error-text" role="alert">${zapTexts.errors.ZAP_PROVIDER_INVALID}</p>`);
        // Who and where stay on screen for a second try.
        expect(html).toContain('Provider: <bdi>wallet.test</bdi>');
        expect(html).toContain('class="zap-provider"');
        expect(mounted!.button('Continue')!.props.disabled).toBe(false);
    });
    it('escapes and isolates names, addresses and provider hosts from profiles', async () => {
        const session: ZapSession = { sessionId: 's', recipients: [{ pubkey: friend, npub: 'npub1examplefriend', name: `Ann${RLO}${BELL}`, role: '', weight: 1,
            address: `ann${RLO}@wallet.test`, providerDomain: `${'x'.repeat(300)}.test` }] };
        await open(contact, fake({ session }));
        const html = mounted!.html();
        expect(html.includes(RLO) || html.includes(BELL), 'raw control characters reach the dialog').toBe(false);
        expect(html).toContain('<b><bdi>Ann\\u{202E}\\u{7}</bdi></b>');
        expect(html).toContain('Lightning address: <bdi>ann\\u{202E}@wallet.test</bdi>');
        expect(html).toContain(`Provider: <bdi>${'x'.repeat(253)}…</bdi>`);
        expect(html).not.toContain('x'.repeat(254));
        expect(recipientName({ name: '  ', npub: 'npub1exampleverylongkeytail' })).toBe('npub1exam…tail');
    });
});

describe('tip dialog: amount, mode and review', () => {
    it('keeps the confirmation tied to the submitted mode and comment when a review response is delayed', async () => {
        let finish!: (result: Awaited<ReturnType<TipApi['review']>>) => void;
        const review = vi.fn(() => new Promise<Awaited<ReturnType<TipApi['review']>>>(resolve => { finish = resolve; }));
        const api = fake({ review });
        await open(contact, api);
        await step('Continue');
        mounted!.click('Private tip');
        mounted!.comment('Submitted comment');
        mounted!.render();
        const queuedModeEdit = mounted!.button('Public zap')!.props.onClick as () => void;
        mounted!.click('Review tip');
        mounted!.render();
        expect(mounted!.html().match(/<fieldset disabled="">/g)).toHaveLength(2);
        expect(mounted!.html()).toContain('<textarea maxLength="280" rows="2" disabled=""');
        // Exercise already queued callbacks as well as the displayed busy guard.
        queuedModeEdit();
        mounted!.comment('New draft comment');
        finish({ shares: [{ recipientIndex: 0, amountSat: 500 }] });
        await settle(); mounted!.render();
        expect(api.zap.review).toHaveBeenCalledExactlyOnceWith({
            sessionId: 'fake-session', totalSat: 500, comment: 'Submitted comment', mode: 'private',
        });
        expect(mounted!.html()).toContain('Recorded as: Private tip');
        expect(mounted!.html()).toContain('Submitted comment');
        expect(mounted!.html()).not.toContain('New draft comment');
        expect(mounted!.html()).toContain(zapTexts.disclosure.private);
        expect(api.zap.prepare).not.toHaveBeenCalled();
        await step('Confirm and get invoice');
        expect(api.zap.prepare).toHaveBeenCalledExactlyOnceWith('fake-session', 0);
    });
    it('chooses no mode for the player and reviews only with a mode and a valid amount', async () => {
        const { api } = await open();
        await step('Continue');
        expect(mounted!.html()).toContain('Accepts 1 to 1,000,000 sats.');
        for (const mode of ['Public zap', 'Anonymous zap', 'Private tip']) expect(mounted!.button(mode)!.props['aria-pressed']).toBe(false);
        expect(mounted!.button('Review tip')!.props.disabled).toBe(true);
        mounted!.click('Anonymous zap'); mounted!.render();
        expect(mounted!.button('Review tip')!.props.disabled).toBe(false);
        for (const bad of ['0', '', '1.5', '1000001']) {
            mounted!.amount(bad); mounted!.render();
            expect(mounted!.button('Review tip')!.props.disabled, bad).toBe(true);
            expect(mounted!.html()).toContain(zapTexts.amountRule);
        }
        mounted!.amount('500'); mounted!.comment('x'.repeat(281)); mounted!.render();
        expect(mounted!.button('Review tip')!.props.disabled).toBe(true);
        expect(mounted!.html()).toContain(zapTexts.errors.ZAP_COMMENT_TOO_LONG);
        expect((api as MockApi).zap.calls).toEqual(['open', 'resolve']);
    });
    it('turns off a mode the backend did not offer and says why in general terms', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue({ kind: 'read-only', pubkey: 'owner', npub: 'npub1exampleowner' });
        await open(contact, api);
        await step('Continue');
        expect(mounted!.button('Public zap')!.props.disabled).toBe(true);
        expect(mounted!.button('Anonymous zap')!.props.disabled).toBe(false);
        expect(mounted!.button('Private tip')!.props.disabled).toBe(false);
        expect(mounted!.html()).toContain(zapTexts.modeOff);
    });
    it('limits a private tip comment to the provider limit', async () => {
        await open();
        await step('Continue');
        mounted!.click('Private tip'); mounted!.comment('x'.repeat(141)); mounted!.render();
        expect(mounted!.html()).toContain('A private tip to this provider can carry 140 characters.');
        expect(mounted!.button('Review tip')!.props.disabled).toBe(true);
        mounted!.click('Public zap'); mounted!.render();
        expect(mounted!.button('Review tip')!.props.disabled).toBe(false);
    });
    it('clears a comment when the chosen mode takes none, so the box is never locked with text in it', async () => {
        const api = fake({ resolve: vi.fn(async (): Promise<ZapResolved> => ({ recipients: [{ canZap: true, minSat: 1, maxSat: 1000000, commentMax: 0, callbackDomain: 'wallet.test' }], modes: ['public', 'anonymous', 'private'] })) });
        await open(contact, api);
        await step('Continue');
        const box = () => elements(mounted!.render()).find(el => el.type === 'textarea' && !el.props.readOnly)!;
        // No mode is chosen yet, so a comment can be typed.
        mounted!.comment('Thanks');
        expect(box().props.value).toBe('Thanks'); expect(box().props.disabled).toBe(false);
        mounted!.click('Private tip');
        expect(box().props.value).toBe(''); expect(box().props.disabled).toBe(true);
        expect(mounted!.html()).toContain(zapTexts.commentOff);
        expect(mounted!.html()).not.toContain(zapTexts.errors.ZAP_COMMENT_TOO_LONG);
        expect(mounted!.button('Review tip')!.props.disabled).toBe(false);
        // A mode that takes a comment gives the box back, empty; the limit of 0 is the only thing that turns it off.
        mounted!.click('Public zap');
        expect(box().props.value).toBe(''); expect(box().props.disabled).toBe(false);
        mounted!.comment('Hello');
        expect(box().props.value).toBe('Hello');
        mounted!.click('Anonymous zap');
        expect(box().props.value).toBe('Hello'); expect(box().props.disabled).toBe(false);
        mounted!.click('Private tip'); mounted!.render();
        await step('Review tip');
        expect(api.zap.review).toHaveBeenCalledExactlyOnceWith({ sessionId: 'fake-session', totalSat: 500, comment: '', mode: 'private' });
        expect(mounted!.html()).toContain('Comment: No comment');
    });
    it('shows share, full npub, address, provider, callback host and the public disclosure before Confirm', async () => {
        const { api } = await open();
        await step('Continue');
        mounted!.amount('500'); mounted!.comment('Thanks'); mounted!.click('Public zap'); mounted!.render();
        await step('Review tip');
        const calls = (api as MockApi).zap.calls;
        expect(calls).toEqual(['open', 'resolve', 'review']);
        const html = mounted!.html();
        expect(html).toContain('<span class="mono">500 sats</span>');
        expect(html).toContain('npub1examplealex'); expect(html).toContain('friend@wallet.example.invalid');
        expect(html).toContain('Recorded as: Public zap'); expect(html).toContain('Comment: <bdi>Thanks</bdi>');
        expect(html).toContain('<p>Public: anyone can see that you sent 500 sats to <bdi>Alex</bdi>, along with your comment.</p>');
        expect(html).toContain('<p>The receipt is published to your relays. The recipient may not see it in their own app.</p>');
        // The callback host differs from the provider: it is shown with the same sentence before Confirm.
        expect(html).toContain('Continuing contacts <bdi>pay.wallet.example.invalid</bdi>. It will see your IP address.');
        expect(html).not.toMatch(/friend(s|ship)/i);
        // Back returns to the form; nothing was asked of the provider.
        mounted!.click('Back'); mounted!.render();
        expect(mounted!.html()).toContain('Custom amount');
        expect(calls).toEqual(['open', 'resolve', 'review']);
    });
    it('names no package and shows the anonymous and private texts as written', async () => {
        await open(pack);
        await step('Continue');
        mounted!.amount('500'); mounted!.click('Public zap'); mounted!.render();
        await step('Review tip');
        let html = mounted!.html();
        expect(html).toContain('sent 400 sats to <bdi>chasmlol</bdi>, along with your comment.');
        expect(html).toContain('sent 100 sats to <bdi>SKSE team</bdi>, along with your comment.');
        expect(html).toContain('to 2 recipients, one invoice each');
        expect(html).not.toMatch(/for SkyCraft|tipped/);
        mounted!.click('Back'); mounted!.render(); mounted!.click('Anonymous zap'); mounted!.render(); await step('Review tip');
        html = mounted!.html();
        expect(html).toContain(zapTexts.disclosure.anonymous); expect(html).toContain(zapTexts.disclosure.anonymousReceipt);
        mounted!.click('Back'); mounted!.render(); mounted!.click('Private tip'); mounted!.render(); await step('Review tip');
        expect(mounted!.html()).toContain('Private: no zap request or public receipt. Check your wallet for payment status.');
    });
    it('shows no second provider sentence when the callback host is the provider', async () => {
        await open(contact, fake());
        await step('Continue'); mounted!.click('Private tip'); mounted!.render(); await step('Review tip');
        expect(mounted!.html()).not.toContain('class="zap-provider"');
        reset();
        await open(contact, fake({ callback: 'other.test' }));
        await step('Continue'); mounted!.click('Private tip'); mounted!.render(); await step('Review tip');
        expect(mounted!.html()).toContain('Continuing contacts <bdi>other.test</bdi>. It will see your IP address.');
    });
    it('shows the fixed message when the backend refuses the review', async () => {
        const api = fake({ review: vi.fn(async () => { throw new Error('ZAP_SPLIT_INVALID: share 0 below minSat'); }) });
        await open(contact, api);
        await step('Continue'); mounted!.click('Private tip'); mounted!.render(); await step('Review tip');
        expect(mounted!.html()).toContain(zapTexts.errors.ZAP_SPLIT_INVALID);
        expect(mounted!.html()).toContain('Custom amount');
        expect(api.zap.prepare).not.toHaveBeenCalled();
    });
});

describe('tip dialog: invoice, wallet handoff and copy', () => {
    it('draws the code as SVG shapes with the invoice as selectable text, marked as an example in the mock', async () => {
        const { api } = await open();
        await toInvoice();
        expect(count((api as MockApi).zap.calls, 'prepare')).toBe(1);
        const html = mounted!.html();
        expect(html).toContain('<h3>Example code, not a real invoice</h3>');
        expect(html).toContain('<svg class="qr-code" role="img" aria-label="Example code, not a real invoice" viewBox="0 0 41 41"');
        expect(html).toContain('>EXAMPLE</text>');
        expect(html).toMatch(/<textarea class="mono zap-invoice" readOnly="" rows="3" spellCheck="false">EXAMPLE-NOT-AN-INVOICE-1-500<\/textarea>/);
        expect(html).toContain('<b><bdi>Alex</bdi> · 500 sats</b>');
        expect(html).toContain(zapTexts.invoice.how);
        expect(html).not.toContain('<canvas');
        expect(mounted!.button('Close')).toBeDefined();
    });
    it('uses the real label and no example stamp for a backend invoice', async () => {
        await open(contact, fake());
        await toInvoice();
        const html = mounted!.html();
        expect(html).toContain('aria-label="QR code of the invoice"');
        expect(html).not.toContain('Example code'); expect(html).not.toContain('EXAMPLE');
        expect(html).toContain('>lnbc5u1examplenotreal</textarea>');
    });
    it('keeps copy and the wallet handoff when the invoice does not fit a code', async () => {
        await open(contact, fake({ invoice: { qr: null } }));
        await toInvoice();
        expect(mounted!.html()).toContain(zapTexts.invoice.noQr); expect(mounted!.html()).not.toContain('<svg');
        expect(mounted!.button('Open in wallet')).toBeDefined(); expect(mounted!.button('Copy invoice')).toBeDefined();
    });
    it('hands only the invoice id to the backend for Open in wallet, and shows its fixed failure text', async () => {
        const api = fake();
        await open(contact, api);
        await toInvoice();
        await step('Open in wallet');
        expect(api.zap.openWallet).toHaveBeenCalledExactlyOnceWith('fake-zap');
        expect(mounted!.html()).toContain(zapTexts.invoice.walletAsked);
        vi.mocked(api.zap.openWallet).mockRejectedValueOnce(new Error('ZAP_OPEN_FAILED: ShellExecuteW returned 31'));
        await step('Open in wallet');
        expect(mounted!.html()).toContain('No wallet app opened. Scan the QR code or copy the invoice.');
        expect(mounted!.html()).not.toContain('ShellExecuteW');
        // The code and Copy stay on screen.
        expect(mounted!.html()).toContain('qr-code'); expect(mounted!.button('Copy invoice')).toBeDefined();
    });
    it('copies through the clipboard and falls back to select-and-copy', async () => {
        const writeText = vi.fn(async () => undefined);
        vi.stubGlobal('navigator', { clipboard: { writeText } });
        await open(contact, fake());
        await toInvoice();
        await step('Copy invoice');
        expect(writeText).toHaveBeenCalledExactlyOnceWith('lnbc5u1examplenotreal');
        expect(mounted!.html()).toContain('Copied.');
        writeText.mockRejectedValueOnce(new Error('denied'));
        await step('Copy invoice');
        expect(mounted!.html()).toContain(zapTexts.invoice.copyFailed);
        vi.stubGlobal('navigator', {});
        await step('Copy invoice');
        expect(mounted!.html()).toContain('Could not copy. Select the invoice text and copy it yourself.');
        // The fallback: focusing the invoice selects all of it.
        const select = vi.fn();
        const area = (function find(node: unknown): Element | undefined { return elements(node).find(el => el.type === 'textarea' && el.props.readOnly === true); })(mounted!.render());
        (area!.props.onFocus as (event: unknown) => void)({ target: { select } });
        expect(select).toHaveBeenCalledOnce();
    });
    it('shows the fixed message and no invoice when the provider invoice is refused', async () => {
        const api = fake({ prepare: vi.fn(async () => { throw new Error('ZAP_INVOICE_MISMATCH: amount 499000 msat'); }) });
        await open(contact, api);
        await step('Continue'); mounted!.click('Private tip'); mounted!.render(); await step('Review tip'); await step('Confirm and get invoice');
        expect(mounted!.html()).toContain(zapTexts.errors.ZAP_INVOICE_MISMATCH);
        expect(mounted!.html()).not.toContain('499000'); expect(mounted!.html()).not.toContain('qr-code');
        expect(mounted!.button('Confirm and get invoice')).toBeDefined();
    });
    it('offers no Back once an invoice was asked for; Confirm asks again and Cancel closes', async () => {
        let refuse: (error: Error) => void = () => {};
        const api = fake();
        vi.mocked(api.zap.prepare).mockImplementationOnce(() => new Promise<ZapInvoice>((_, reject) => { refuse = reject; }));
        const { onClose } = await open(contact, api);
        await step('Continue'); mounted!.click('Private tip'); mounted!.render(); await step('Review tip');
        // Until an invoice is asked for, the review can still change.
        expect(mounted!.button('Back')).toBeDefined();
        // The backend fixes the review at the first request (3.9), so Back goes when it is made.
        await step('Confirm and get invoice');
        expect(mounted!.button('Getting the invoice…')).toBeDefined();
        expect(mounted!.button('Back')).toBeUndefined();
        refuse(new Error('ZAP_PROVIDER_UNREACHABLE: connect timed out'));
        await settle(); mounted!.render();
        expect(mounted!.html()).toContain(`<p class="error-text" role="alert">${zapTexts.errors.ZAP_PROVIDER_UNREACHABLE}</p>`);
        expect(mounted!.html()).toContain('<h3>Check this tip</h3>');
        expect(mounted!.button('Back')).toBeUndefined();
        expect(mounted!.button('Cancel')!.props.disabled).not.toBe(true);
        mounted!.click('Cancel');
        expect(onClose).toHaveBeenCalledOnce();
        // Confirm asks for the same recipient again; the review is never sent a second time.
        await step('Confirm and get invoice');
        expect(api.zap.prepare).toHaveBeenCalledTimes(2);
        expect(api.zap.prepare).toHaveBeenLastCalledWith('fake-session', 0);
        expect(api.zap.review).toHaveBeenCalledOnce();
        expect(mounted!.html()).toContain('>lnbc5u1examplenotreal</textarea>');
        expect(mounted!.html()).not.toContain(zapTexts.errors.ZAP_PROVIDER_UNREACHABLE);
    });
    it('renders no inline style at any step', async () => {
        await open(pack);
        const pages = [mounted!.html()];
        await step('Continue'); pages.push(mounted!.html());
        mounted!.click('Public zap'); mounted!.render(); await step('Review tip'); pages.push(mounted!.html());
        await step('Confirm and get invoice'); pages.push(mounted!.html());
        for (const page of pages) expect(page).not.toMatch(/\sstyle=/);
    });
});

describe('tip dialog: receipt and expiry', () => {
    it('asks for the receipt state while waiting and stops at the first terminal state', async () => {
        vi.useFakeTimers();
        const { api } = await open();
        await toInvoice('Public zap');
        const calls = (api as MockApi).zap.calls;
        expect(count(calls, 'status')).toBe(0);
        expect(mounted!.html()).toContain(`<p class="zap-receipt" role="status">${zapTexts.receipt.waiting}</p>`);
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        expect(count(calls, 'status')).toBe(1);
        expect(mounted!.html()).toContain(zapTexts.receipt.waiting);
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        expect(count(calls, 'status')).toBe(2);
        expect(mounted!.html()).toContain('Receipt seen: reported by the recipient’s Lightning provider.');
        expect(mounted!.button('Copy invoice')).toBeUndefined();
        expect(mounted!.button('Open in wallet')).toBeUndefined();
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 5); await settle(); mounted!.render();
        expect(count(calls, 'status')).toBe(2);
    });
    it('never overlaps a slow receipt status request or reverts a terminal state', async () => {
        vi.useFakeTimers();
        let finish: (state: ZapReceiptState) => void = () => {};
        const status = vi.fn(() => new Promise<ZapReceiptState>(resolve => { finish = resolve; }));
        await open(contact, fake({ status }));
        await toInvoice('Public zap');
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 3);
        expect(status).toHaveBeenCalledTimes(1);
        finish('waiting'); await settle(); mounted!.render();
        vi.advanceTimersByTime(RECEIPT_POLL_MS);
        expect(status).toHaveBeenCalledTimes(2);
        finish('receipt-seen'); await settle(); mounted!.render();
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 3);
        expect(status).toHaveBeenCalledTimes(2);
        expect(mounted!.html()).toContain(zapTexts.receipt['receipt-seen']);
    });
    it('replaces the local expiry notice with a late provider-reported receipt without showing the invoice again', async () => {
        vi.useFakeTimers();
        let finish!: (state: ZapReceiptState) => void;
        const status = vi.fn(() => new Promise<ZapReceiptState>(resolve => { finish = resolve; }));
        await open(contact, fake({ invoice: { expiresAt: Math.floor(Date.now() / 1000) + 4 }, status }));
        await toInvoice('Public zap');
        vi.advanceTimersByTime(EXPIRY_TICK_MS); await settle(); mounted!.render();
        expect(status).toHaveBeenCalledTimes(1);
        expect(mounted!.html()).toContain(zapTexts.invoice.expired);
        expect(mounted!.html()).toContain(zapTexts.receipt.waiting);
        finish('receipt-seen'); await settle(); mounted!.render();
        let html = mounted!.html();
        expect(html).toContain(zapTexts.receipt['receipt-seen']);
        expect(html).not.toContain(zapTexts.invoice.expired);
        expect(html).not.toContain('lnbc5u1examplenotreal');
        expect(mounted!.button('Copy invoice')).toBeUndefined();
        expect(mounted!.button('Open in wallet')).toBeUndefined();
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 4); await settle(); mounted!.render();
        html = mounted!.html();
        expect(html).toContain(zapTexts.receipt['receipt-seen']);
        expect(html).not.toContain(zapTexts.invoice.expired);
        expect(status).toHaveBeenCalledTimes(1);
    });
    it('expects no receipt for a private tip and never asks for one', async () => {
        vi.useFakeTimers();
        const { api } = await open();
        await toInvoice('Private tip');
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 4); await settle(); mounted!.render();
        expect(count((api as MockApi).zap.calls, 'status')).toBe(0);
        expect(mounted!.html()).toContain('Only your wallet shows the result of a private tip.');
    });
    it.each(['watch-ended', 'invoice-expired'] as const)('shows the no-receipt text as information, not an error, for %s', async state => {
        vi.useFakeTimers();
        const api = fake({ status: vi.fn(async (): Promise<ZapReceiptState> => state) });
        await open(contact, api);
        await toInvoice('Public zap');
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        const html = mounted!.html();
        expect(html).toContain('<p class="zap-receipt" role="status">No receipt was reported. nosblox cannot tell whether you paid. Check your wallet before you tip again.</p>');
        expect(html).not.toContain('role="alert"');
        // An expired invoice is no longer shown; one whose watch ended still is.
        expect(html.includes('qr-code')).toBe(state === 'watch-ended');
        expect(html.includes(zapTexts.invoice.expired)).toBe(state === 'invoice-expired');
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 3); await settle();
        expect(api.zap.status).toHaveBeenCalledTimes(1);
    });
    it('hides the invoice once its expiry time passes on this PC', async () => {
        vi.useFakeTimers();
        const api = fake({ invoice: { receiptExpected: false, expiresAt: Math.floor(Date.now() / 1000) + 4 } });
        await open(contact, api);
        await toInvoice('Private tip');
        expect(mounted!.html()).toContain('qr-code');
        vi.advanceTimersByTime(EXPIRY_TICK_MS); await settle(); mounted!.render();
        const html = mounted!.html();
        expect(html).toContain('This invoice has expired, so it is no longer shown.');
        expect(html).not.toContain('qr-code'); expect(html).not.toContain('lnbc5u1examplenotreal');
        expect(mounted!.button('Open in wallet')).toBeUndefined(); expect(mounted!.button('Copy invoice')).toBeUndefined();
    });
    it('keeps waiting when a status answer cannot be read', async () => {
        vi.useFakeTimers();
        const api = fake({ status: vi.fn(async () => { throw new Error('does not understand'); }) });
        await open(contact, api);
        await toInvoice('Public zap');
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        expect(mounted!.html()).toContain(zapTexts.receipt.waiting); expect(mounted!.html()).not.toContain('role="alert"');
    });
});

describe('tip dialog: a session that ended has no watch left', () => {
    it('stops asking and shows the no-receipt text when the backend says the session ended', async () => {
        vi.useFakeTimers();
        const api = fake({ status: vi.fn(async () => { throw new Error('ZAP_SESSION_EXPIRED: no live tip session'); }) });
        await open(contact, api);
        await toInvoice('Public zap');
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        const html = mounted!.html();
        expect(html).toContain(`<p class="zap-receipt" role="status">${zapTexts.receipt['watch-ended']}</p>`);
        expect(html).not.toContain('role="alert"'); expect(html).not.toContain('no live tip session');
        vi.advanceTimersByTime(RECEIPT_POLL_MS * 4); await settle();
        expect(api.zap.status).toHaveBeenCalledTimes(1);
    });
    it('keeps asking after any other failure', async () => {
        vi.useFakeTimers();
        const api = fake({ status: vi.fn(async () => { throw new Error('RELAY_UNREACHABLE: no relay answered'); }) });
        await open(contact, api);
        await toInvoice('Public zap');
        await vi.advanceTimersByTimeAsync(RECEIPT_POLL_MS * 3); mounted!.render();
        expect(api.zap.status).toHaveBeenCalledTimes(3);
        expect(mounted!.html()).toContain(zapTexts.receipt.waiting);
    });
});

describe('tip dialog: several recipients, one after another', () => {
    it('asks for the next invoice only when the player advances, and never says the split is finished', async () => {
        const { api } = await open(pack);
        await toInvoice('Private tip', '500');
        const calls = (api as MockApi).zap.calls;
        expect(count(calls, 'prepare')).toBe(1);
        let html = mounted!.html();
        expect(html).toContain('<h3>Invoice 1 of 2</h3>');
        expect(html).toContain('<b><bdi>chasmlol</bdi> · 400 sats</b>');
        expect(html).toContain('<p>1 of 2 invoices shown.</p>');
        expect(html).toContain('<bdi>SKSE team</bdi> · 100 sats · No invoice created');
        await settle(); mounted!.render();
        expect(count(calls, 'prepare')).toBe(1);
        await step('Next recipient');
        expect(count(calls, 'prepare')).toBe(2);
        html = mounted!.html();
        expect(html).toContain('<h3>Invoice 2 of 2</h3>');
        expect(html).toContain('<b><bdi>SKSE team</bdi> · 100 sats</b>');
        expect(html).toContain('EXAMPLE-NOT-AN-INVOICE-2-100');
        expect(html).toContain('<p>2 of 2 invoices shown.</p>');
        expect(mounted!.button('Next recipient')).toBeUndefined();
        expect(html).not.toMatch(/tip complete|>Done<|\bcomplete\b|\bpaid\b|\bsent\b/i);
    });
    it('stops the split when a later invoice is refused and lists what was shown', async () => {
        const api = new MockApi(0);
        await open(pack, api);
        await toInvoice('Private tip', '500');
        vi.spyOn(api.zap, 'prepare').mockRejectedValueOnce(new Error('ZAP_SESSION_EXPIRED: 15 minutes passed'));
        await step('Next recipient');
        const html = mounted!.html();
        expect(html).toContain('<p>1 of 2 invoices shown; the rest were not created.</p>');
        expect(html).toContain(`<p class="error-text" role="alert">${zapTexts.errors.ZAP_SESSION_EXPIRED}</p>`);
        expect(html).toContain('<bdi>SKSE team</bdi> · 100 sats · No invoice created');
        // The first invoice stays on screen; no further invoice can be asked for.
        expect(html).toContain('EXAMPLE-NOT-AN-INVOICE-1-400');
        expect(mounted!.button('Next recipient')).toBeUndefined();
        expect(html).not.toMatch(/tip complete|>Done</i);
    });
    it('shows each part with its own receipt state', async () => {
        vi.useFakeTimers();
        const { api } = await open(pack);
        await toInvoice('Public zap', '500');
        await step('Next recipient');
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        expect(count((api as MockApi).zap.calls, 'status')).toBe(2);
        vi.spyOn((api as MockApi).zap, 'status').mockImplementation(async zapId => zapId.endsWith('2') ? 'receipt-seen' : 'waiting');
        vi.advanceTimersByTime(RECEIPT_POLL_MS); await settle(); mounted!.render();
        const html = mounted!.html();
        // The first invoice (its id ends in 2) has a receipt; the second is still waiting. Each row shows its own.
        expect(html).toContain(`<li><bdi>chasmlol</bdi> · 400 sats · ${zapTexts.receipt['receipt-seen']}</li>`);
        expect(html).toContain(`<li><bdi>SKSE team</bdi> · 100 sats · ${zapTexts.receipt.waiting}</li>`);
        expect(html.match(/<li>/g)).toHaveLength(2);
        // The line above the list is the invoice on screen, the second one.
        expect(html).toContain(`<p class="zap-receipt" role="status">${zapTexts.receipt.waiting}</p>`);
    });
});

describe('tip dialog: the session ends with the dialog', () => {
    it('closes the session on unmount, which stops its watches', async () => {
        const api = fake();
        await open(contact, api);
        expect(api.zap.close).not.toHaveBeenCalled();
        mounted!.unmount();
        expect(api.zap.close).toHaveBeenCalledExactlyOnceWith('fake-session');
        mounted = undefined;
    });
    it('closes a session that opens after the dialog was already closed', async () => {
        let finish: (session: ZapSession) => void = () => {};
        const api = fake({ open: vi.fn(() => new Promise<ZapSession>(resolve => { finish = resolve; })) });
        mounted = mount(() => React.createElement(ZapDialog, { api, request: { target: contact, label: 'Ann' }, onClose: () => {} }));
        expect(mounted.html()).toContain('Looking up who gets this tip…');
        mounted.unmount(); mounted = undefined;
        finish({ sessionId: 'late-session', recipients: [] });
        await settle();
        expect(api.zap.close).toHaveBeenCalledExactlyOnceWith('late-session');
    });
    it('Cancel and Close call onClose and nothing else', async () => {
        const { onClose } = await open();
        mounted!.click('Cancel');
        expect(onClose).toHaveBeenCalledOnce();
    });
});

// A regtest lab build (cargo feature `zap-lab`): a private Lightning test network on this PC.
// `zap.network()` names it. Nothing here contacts anything: the answers are given by the test.
describe('lab build: the tip dialog on a test network', () => {
    const regtest = () => fake({ network: vi.fn(async (): Promise<ZapNetwork> => 'regtest'), invoice: { invoice: 'lnbcrt5u1examplenotreal' } });
    it('says the invoice is a test invoice and offers no wallet action', async () => {
        const api = regtest();
        await open(contact, api);
        await toInvoice();
        const html = mounted!.html();
        // The test-invoice line stands in for the usual wallet line, so the two never contradict each other.
        expect(html).toContain('<div><p>Test invoice. A real wallet cannot pay it. Pay it with the lab script.</p><div class="actions"><button class="btn">Copy invoice</button></div></div>');
        expect(html).not.toContain(zapTexts.invoice.how); expect(html).not.toContain('wallet app'); expect(html).not.toContain(zapTexts.invoice.noQr);
        expect(html.match(/Test invoice\./g)).toHaveLength(1);
        expect(mounted!.button('Open in wallet')).toBeUndefined();
        expect(html).not.toContain('Open in wallet');
        // Copy, the code and the invoice text stay, as does the receipt line.
        expect(mounted!.button('Copy invoice')).toBeDefined();
        expect(html).toContain('>lnbcrt5u1examplenotreal</textarea>');
        expect(html).toContain('aria-label="QR code of the invoice"');
        expect(html).toContain(zapTexts.receipt.waiting);
        expect(api.zap.openWallet).not.toHaveBeenCalled();
    });
    it('names no wallet when the test invoice does not fit a code', async () => {
        const api = fake({ network: vi.fn(async (): Promise<ZapNetwork> => 'regtest'), invoice: { invoice: 'lnbcrt5u1examplenotreal', qr: null } });
        await open(contact, api);
        await toInvoice();
        const html = mounted!.html();
        expect(html).toContain('<p class="notice">Test invoice. Pay it with the lab script.</p>');
        expect(html).not.toContain(zapTexts.invoice.noQr); expect(html).not.toContain('Open it in a wallet'); expect(html).not.toContain(zapTexts.invoice.how);
        expect(html).not.toContain('<svg');
        expect(mounted!.button('Open in wallet')).toBeUndefined(); expect(mounted!.button('Copy invoice')).toBeDefined();
        // Control: a normal build keeps its own no-code line and the wallet action, as before.
        reset();
        await open(contact, fake({ invoice: { qr: null } }));
        await toInvoice();
        expect(mounted!.html()).toContain(`<p class="notice">${zapTexts.invoice.noQr}</p><div><p>${zapTexts.invoice.how}</p><div class="actions"><button class="btn">Open in wallet</button><button class="btn">Copy invoice</button></div></div>`);
        expect(mounted!.html()).not.toContain('Test invoice');
    });
    it('says so on every invoice of a split', async () => {
        const api = new MockApi(0);
        vi.spyOn(api.zap, 'network').mockResolvedValue('regtest');
        await open(pack, api);
        await toInvoice('Public zap', '500');
        await step('Next recipient');
        expect(mounted!.html()).toContain(zapTexts.lab.invoice);
        expect(mounted!.button('Open in wallet')).toBeUndefined();
    });
    it('changes nothing in a normal build: no test line, and the wallet action is offered', async () => {
        const api = fake();
        await open(contact, api);
        expect(api.zap.network).toHaveBeenCalledExactlyOnceWith();
        // Before the invoice no step differs between the two networks.
        const before = mounted!.html();
        await toInvoice();
        const html = mounted!.html();
        expect(html).toContain(`<div><p>${zapTexts.invoice.how}</p><div class="actions"><button class="btn">Open in wallet</button><button class="btn">Copy invoice</button></div></div>`);
        for (const text of [html, before]) { expect(text).not.toContain('Test invoice'); expect(text).not.toContain('Lab build'); expect(text).not.toContain('regtest'); }
        reset();
        await open(contact, regtest());
        expect(mounted!.html()).toBe(before);
    });
    it('keeps no session and shows no invoice when the network is not known', async () => {
        for (const network of [
            vi.fn(async (): Promise<ZapNetwork> => { throw new Error('unknown command zap_network'); }),
            vi.fn(async (): Promise<ZapNetwork> => { throw new Error('The backend sent a tip result nosblox does not understand.'); }),
            vi.fn((): Promise<ZapNetwork> => { throw new Error('thrown before any promise'); }),
            undefined as unknown as TipApi['network'],
        ]) {
            reset();
            const api = fake({ network });
            await open(contact, api);
            const html = mounted!.html();
            expect(html).toContain(`<p class="error-text" role="alert">${zapTexts.errorOther}</p>`);
            expect(html).not.toContain('zap_network'); expect(html).not.toContain('npub1examplefriend');
            expect(mounted!.button('Continue')).toBeUndefined(); expect(mounted!.button('Confirm and get invoice')).toBeUndefined();
            expect(mounted!.button('Close')).toBeDefined();
            // The session that was opened alongside is ended; nothing later is asked.
            expect(api.zap.close).toHaveBeenCalledExactlyOnceWith('fake-session');
            for (const later of [api.zap.resolve, api.zap.review, api.zap.prepare, api.zap.openWallet, api.zap.status]) expect(later).not.toHaveBeenCalled();
        }
    });
    it('shows the open error first when both fail, and the lab start error as its fixed text', async () => {
        const failing = vi.fn(async (): Promise<ZapNetwork> => { throw new Error('unknown command'); });
        const api = fake({ network: failing, open: vi.fn(async () => { throw new Error('LAB_ENV_REQUIRED: The lab build needs its own data folder and local relays. Start it with the lab script.'); }) });
        await open(contact, api);
        expect(mounted!.html()).toContain('This lab build was started without its own data folder and local relays. Close it and start it with the lab script.');
        expect(api.zap.close).not.toHaveBeenCalled(); expect(api.zap.prepare).not.toHaveBeenCalled();
    });
});

describe('lab build: the banner in the app shell', () => {
    const shell = async (network: TipApi['network']) => {
        const api = fake({ network });
        mounted = mount(() => React.createElement(LabBanner, { api }));
        const first = mounted.html();
        await settle(); mounted.render();
        return { api, first, html: mounted.html() };
    };
    it('shows one fixed line on a test network', async () => {
        const { api, first, html } = await shell(vi.fn(async (): Promise<ZapNetwork> => 'regtest'));
        // Nothing is drawn until the backend answered.
        expect(first).toBe('');
        expect(html).toBe('<p class="lab-banner" role="status">Lab build: Lightning test network (regtest). Coins here have no value.</p>');
        expect(api.zap.network).toHaveBeenCalledExactlyOnceWith();
        // It asks for the network and nothing else.
        for (const other of [api.zap.open, api.zap.resolve, api.zap.prepare, api.zap.history]) expect(other).not.toHaveBeenCalled();
    });
    it('draws nothing in a normal build', async () => {
        expect((await shell(vi.fn(async (): Promise<ZapNetwork> => 'mainnet'))).html).toBe('');
        reset();
        // Mock mode is never a lab build.
        mounted = mount(() => React.createElement(LabBanner, { api: new MockApi(0) }));
        await settle(); mounted.render();
        expect(mounted.html()).toBe('');
    });
    it('draws nothing when the network cannot be read', async () => {
        expect((await shell(vi.fn(async (): Promise<ZapNetwork> => { throw new Error('unknown command zap_network'); }))).html).toBe('');
        reset();
        expect((await shell(vi.fn((): Promise<ZapNetwork> => { throw new Error('thrown before any promise'); }))).html).toBe('');
        reset();
        expect((await shell(undefined as unknown as TipApi['network'])).html).toBe('');
    });
    it('is mounted once in the app shell, outside the scrolling stage and behind no feature gate', () => {
        expect(appSource.match(/<LabBanner /g)).toHaveLength(1);
        expect(appSource).toContain('\n    <LabBanner api={api}/>\n    <SignerApprovalBanner/>\n');
        expect(appSource.indexOf('<LabBanner ')).toBeLessThan(appSource.indexOf('<main id="stage"'));
    });
    it('uses plain fixed texts without dashes', () => {
        expect(zapTexts.lab).toEqual({
            banner: 'Lab build: Lightning test network (regtest). Coins here have no value.',
            invoice: 'Test invoice. A real wallet cannot pay it. Pay it with the lab script.',
            noQr: 'Test invoice. Pay it with the lab script.',
        });
        for (const text of Object.values(zapTexts.lab)) expect(text).not.toMatch(/[\u2013\u2014]/);
    });
});
