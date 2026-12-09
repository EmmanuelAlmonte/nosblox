// Zap tips, the window's side of the contract (docs/design/verification-and-tips.md 3.9, 3.10, 3.13):
// the exact IPC command names and arguments, results refused when their shape is unexpected,
// fixed error texts, and the mock's order rules. No test contacts anything: the host is a fake.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';
import { exampleMatrix } from '../src/api/mockZap';
import { socialErrorMessage } from '../src/api/socialErrors';
import { amountProblem, commentLimit, readHistory, readInvoice, readNetwork, readReceiptState, readResolved, readReview, readSession, validMatrix, zapErrorCode, zapErrorMessage, zapTexts } from '../src/api/zap';
import { socialErrorCode } from '../src/api/socialErrors';
import type { ZapRange } from '../src/api/types';

function setup(handler: (command: string, args?: Record<string, unknown>) => unknown = () => null) {
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => handler(command, args));
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} } } });
    return { api: new TauriApi(), invoke };
}
afterEach(() => vi.unstubAllGlobals());

const key = 'ab'.repeat(32);
const recipient = { pubkey: key, npub: 'npub1examplefriend', name: 'Ann', role: '', weight: 1, address: 'ann@wallet.test', providerDomain: 'wallet.test' };
const session = { sessionId: 'session-1', recipients: [recipient] };
const range = { canZap: true, minSat: 1, maxSat: 1000000, commentMax: 140, callbackDomain: 'wallet.test' };
const resolved = { recipients: [range], modes: ['public', 'anonymous', 'private'] };
const matrix = { size: 21, rows: Array.from({ length: 21 }, (_, y) => Array.from({ length: 21 }, (_, x) => (x + y) % 2 ? '1' : '0').join('')) };
const invoice = { zapId: 'zap-1', amountSat: 500, invoice: 'lnbc5u1examplenotreal', qr: matrix, expiresAt: 1790000000, receiptExpected: true };
const entry = { time: 1790000000, targetKind: 'contact', recipient: key, amountSat: 500, mode: 'public', providerDomain: 'wallet.test', paymentHash: 'cd'.repeat(32), state: 'receipt-seen' };

describe('zap IPC: command names and arguments', () => {
    it('sends each step as its own command with only ids, a total, a comment and a mode', async () => {
        const answers: Record<string, unknown> = { zap_open: session, zap_resolve: resolved, zap_review: { shares: [{ recipientIndex: 0, amountSat: 500 }] }, zap_prepare: invoice, zap_open_wallet: null, zap_status: { state: 'waiting' }, zap_close: null, zap_history: [entry] };
        const { api, invoke } = setup(command => answers[command]);
        expect(await api.zap.open({ kind: 'contact', pubkey: key })).toEqual(session);
        await api.zap.open({ kind: 'package', packageId: 'skycraft' });
        expect(await api.zap.resolve('session-1')).toEqual(resolved);
        expect(await api.zap.review({ sessionId: 'session-1', totalSat: 500, comment: 'Thanks', mode: 'public' })).toEqual({ shares: [{ recipientIndex: 0, amountSat: 500 }] });
        expect(await api.zap.prepare('session-1', 0)).toEqual(invoice);
        await api.zap.openWallet('zap-1');
        expect(await api.zap.status('zap-1')).toBe('waiting');
        await api.zap.close('session-1');
        expect(await api.zap.history()).toEqual([entry]);
        expect(invoke.mock.calls).toEqual([
            ['zap_open', { target: { kind: 'contact', pubkey: key } }],
            ['zap_open', { target: { kind: 'package', packageId: 'skycraft' } }],
            ['zap_resolve', { sessionId: 'session-1' }],
            ['zap_review', { sessionId: 'session-1', totalSat: 500, comment: 'Thanks', mode: 'public' }],
            ['zap_prepare', { sessionId: 'session-1', recipientIndex: 0 }],
            ['zap_open_wallet', { zapId: 'zap-1' }],
            ['zap_status', { zapId: 'zap-1' }],
            ['zap_close', { sessionId: 'session-1' }],
            ['zap_history', undefined],
        ]);
    });
    it('copies only the target fields, even when a caller attaches a URL, an address or a share', async () => {
        const { api, invoke } = setup(command => command === 'zap_open' ? session : { shares: [{ recipientIndex: 0, amountSat: 1 }] });
        await api.zap.open({ kind: 'contact', pubkey: key, address: 'evil@host.test', callback: 'host.test' } as never);
        await api.zap.review({ sessionId: 's', totalSat: 1, comment: '', mode: 'private', shares: [{ recipientIndex: 0, amountSat: 999 }], invoice: 'lnbc1' } as never);
        expect(invoke.mock.calls[0]).toEqual(['zap_open', { target: { kind: 'contact', pubkey: key } }]);
        expect(invoke.mock.calls[1]).toEqual(['zap_review', { sessionId: 's', totalSat: 1, comment: '', mode: 'private' }]);
        expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/evil|callback|shares|lnbc/);
    });
    it('keeps the old tip trio as stubs: the real API has no NWC, phone or routing', async () => {
        const { api, invoke } = setup();
        expect(await api.resolveTipRecipients('skycraft')).toEqual([]);
        await expect(api.payTip('qr')).rejects.toThrow('no real backend');
        expect(invoke).not.toHaveBeenCalled();
    });
});

describe('zap results are refused when their shape is unexpected', () => {
    it('reads a session and refuses bad keys, npubs, counts and missing fields', () => {
        expect(readSession(session)).toEqual(session);
        for (const bad of [null, {}, { ...session, sessionId: '' }, { ...session, recipients: [] }, { ...session, recipients: Array.from({ length: 9 }, () => recipient) },
            { ...session, recipients: [{ ...recipient, pubkey: key.toUpperCase() }] }, { ...session, recipients: [{ ...recipient, npub: 'nsec1secret' }] },
            { ...session, recipients: [{ ...recipient, weight: 0 }] }, { ...session, recipients: [{ ...recipient, address: '' }] }, { ...session, recipients: [{ ...recipient, providerDomain: 7 }] }])
            expect(() => readSession(bad), JSON.stringify(bad)).toThrow('does not understand');
        // A profile with no name and a friend with no role may arrive as null or be left out; any other type is refused.
        const bare = { pubkey: recipient.pubkey, npub: recipient.npub, weight: 1, address: recipient.address, providerDomain: recipient.providerDomain };
        expect(readSession({ ...session, recipients: [{ ...recipient, name: null, role: null }] }).recipients[0]).toMatchObject({ name: '', role: '' });
        expect(readSession({ ...session, recipients: [bare] }).recipients[0]).toMatchObject({ name: '', role: '' });
        for (const bad of [{ ...recipient, name: 7 }, { ...recipient, role: ['author'] }])
            expect(() => readSession({ ...session, recipients: [bad] }), JSON.stringify(bad)).toThrow('does not understand');
        // Control: 8 recipients are accepted.
        expect(readSession({ ...session, recipients: Array.from({ length: 8 }, () => recipient) }).recipients).toHaveLength(8);
    });
    it('reads ranges and modes and refuses an empty range, a range over the limit or an unknown mode', () => {
        expect(readResolved(resolved)).toEqual(resolved);
        expect(readResolved({ recipients: [range], modes: ['private', 'anonymous'] }).modes).toEqual(['anonymous', 'private']);
        // A provider's comment limit can be any size; the window keeps it at 280 or less.
        expect(readResolved({ ...resolved, recipients: [{ ...range, commentMax: 1e30 }] }).recipients[0]!.commentMax).toBe(280);
        expect(readResolved({ ...resolved, recipients: [{ ...range, commentMax: 0 }] }).recipients[0]!.commentMax).toBe(0);
        for (const commentMax of [null, '140', Number.NaN]) expect(() => readResolved({ ...resolved, recipients: [{ ...range, commentMax }] }), String(commentMax)).toThrow('does not understand');
        for (const bad of [{ ...resolved, modes: ['nwc'] }, { ...resolved, recipients: [{ ...range, minSat: 0 }] }, { ...resolved, recipients: [{ ...range, minSat: 10, maxSat: 9 }] },
            { ...resolved, recipients: [{ ...range, maxSat: 1000001 }] }, { ...resolved, recipients: [{ ...range, canZap: 'yes' }] }, { ...resolved, recipients: [{ ...range, commentMax: -1 }] }, { modes: [] }])
            expect(() => readResolved(bad), JSON.stringify(bad)).toThrow('does not understand');
    });
    it('needs one share for every recipient index and puts them in order', () => {
        expect(readReview({ shares: [{ recipientIndex: 1, amountSat: 100 }, { recipientIndex: 0, amountSat: 400 }] }).shares.map(s => s.amountSat)).toEqual([400, 100]);
        for (const bad of [{ shares: [] }, { shares: [{ recipientIndex: 0, amountSat: 0 }] }, { shares: [{ recipientIndex: 0, amountSat: 1 }, { recipientIndex: 0, amountSat: 1 }] }, { shares: [{ recipientIndex: 1, amountSat: 1 }] }])
            expect(() => readReview(bad), JSON.stringify(bad)).toThrow('does not understand');
    });
    it('shows only a lower-case invoice of bounded length, and drops a QR matrix it cannot draw', () => {
        expect(readInvoice(invoice)).toEqual(invoice);
        expect(readInvoice({ ...invoice, qr: null }).qr).toBeNull();
        expect(readInvoice({ ...invoice, qr: { size: 21, rows: ['x'] } }).qr).toBeNull();
        for (const bad of [{ ...invoice, invoice: 'LNBC5U1EXAMPLE' }, { ...invoice, invoice: 'lightning:lnbc5u1example' }, { ...invoice, invoice: 'a'.repeat(4097) }, { ...invoice, invoice: '' },
            { ...invoice, amountSat: 0 }, { ...invoice, expiresAt: 0 }, { ...invoice, receiptExpected: undefined }, { ...invoice, zapId: '' }])
            expect(() => readInvoice(bad), JSON.stringify(bad)).toThrow('does not understand');
    });
    it('accepts only the five receipt states and never a payment word', () => {
        for (const state of ['waiting', 'receipt-seen', 'watch-ended', 'invoice-expired', 'no-receipt-expected']) expect(readReceiptState({ state })).toBe(state);
        for (const state of ['paid', 'sent', 'receipt', 'expired', '', null]) expect(() => readReceiptState({ state })).toThrow('does not understand');
    });
    it('reads history entries, leaves out malformed ones and never keeps waiting', () => {
        expect(readHistory([entry])).toEqual([entry]);
        expect(readHistory([{ ...entry, state: 'waiting' }])[0]!.state).toBe('watch-ended');
        expect(readHistory([{ ...entry, state: 'paid' }, { ...entry, recipient: 'npub1x' }, { ...entry, mode: 'nwc' }, { ...entry, targetKind: 'event' }, 'text', null])).toEqual([]);
        expect(readHistory({ entries: [entry] })).toEqual([]);
        expect(readHistory(Array.from({ length: 600 }, () => entry))).toHaveLength(500);
    });
    it('accepts a QR matrix only at a real QR size with rows of 0 and 1', () => {
        expect(validMatrix(matrix)).toEqual(matrix);
        expect(validMatrix(exampleMatrix('seed'))).not.toBeNull();
        const rows = (size: number, fill = '0') => Array.from({ length: size }, () => fill.repeat(size));
        expect(validMatrix({ size: 177, rows: rows(177) })).not.toBeNull();
        for (const bad of [null, { size: 20, rows: rows(20) }, { size: 22, rows: rows(22) }, { size: 181, rows: rows(181) }, { size: 21, rows: rows(20) },
            { size: 21, rows: rows(21, '2') }, { size: 21, rows: [...rows(20), '0'.repeat(20)] }, { size: 21, rows: [...rows(20), 7] }, { size: '21', rows: rows(21) }])
            expect(validMatrix(bad)).toBeNull();
    });
});

// The Rust backend's own result bodies. `apps/desktop/src-tauri/src/zap_tests.rs` compares the real
// bodies of a private tip with these six literals (the two ids stand in for the random ones) and
// checks that this file holds each one byte for byte. A change on either side fails one of the two.
const backendBodies = {
    open: '{"sessionId":"0123456789abcdef0123456789abcdef","recipients":[{"pubkey":"f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9","npub":"npub1lycg5qvjtrp3qjf5f7zl382j9x6nrjz9sdhenvyxq8c3808qxmus6gq266","name":"Friend","role":null,"weight":1,"address":"friend@pay.example.test","providerDomain":"pay.example.test"}]}',
    resolve: '{"recipients":[{"canZap":true,"minSat":1,"maxSat":1000000,"commentMax":100,"callbackDomain":"pay.example.test"}],"modes":["public","anonymous","private"]}',
    review: '{"shares":[{"recipientIndex":0,"amountSat":250000}]}',
    invoice: '{"zapId":"fedcba9876543210fedcba9876543210","amountSat":250000,"invoice":"lnbc2500u1pvjluezsp5zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygspp5qqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqqqsyqcyq5rqwzqfqypqdq5xysxxatsyp3k7enxv4jsxqzpu9qrsgquk0rl77nj30yxdy8j9vdx85fkpmdla2087ne0xh8nhedh8w27kyke0lp53ut353s06fv3qfegext0eh0ymjpf39tuven09sam30g4vgpfna3rh","qr":null,"expiresAt":1496314718,"receiptExpected":false}',
    status: '{"state":"no-receipt-expected"}',
    history: '[{"time":1496314628,"targetKind":"contact","recipient":"f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9","amountSat":250000,"mode":"private","providerDomain":"pay.example.test","paymentHash":"0001020304050607080900010203040506070809000102030405060708090102","state":"no-receipt-expected"}]',
};
describe('zap results as the Rust backend sends them', () => {
    it('reads every pinned body whole, changing only what the readers say they change', () => {
        const open = JSON.parse(backendBodies.open);
        // A friend has no role: the backend sends null and the window shows none.
        expect(readSession(open)).toEqual({ sessionId: open.sessionId, recipients: [{ ...open.recipients[0], role: '' }] });
        expect(readResolved(JSON.parse(backendBodies.resolve))).toEqual(JSON.parse(backendBodies.resolve));
        expect(readReview(JSON.parse(backendBodies.review))).toEqual(JSON.parse(backendBodies.review));
        expect(readInvoice(JSON.parse(backendBodies.invoice))).toEqual(JSON.parse(backendBodies.invoice));
        expect(readReceiptState(JSON.parse(backendBodies.status))).toBe('no-receipt-expected');
        expect(readHistory(JSON.parse(backendBodies.history))).toEqual(JSON.parse(backendBodies.history));
    });
    it('reads a package recipient role and the backend ids, and a QR matrix by the same rules as the backend test', () => {
        const open = JSON.parse(backendBodies.open);
        open.recipients[0].role = 'author';
        expect(readSession(open).recipients[0]!.role).toBe('author');
        // Session and zap ids are 32 lower-case hex characters.
        expect(JSON.parse(backendBodies.open).sessionId).toMatch(/^[0-9a-f]{32}$/);
        expect(JSON.parse(backendBodies.invoice).zapId).toMatch(/^[0-9a-f]{32}$/);
        // The backend test checks: size 21 to 177 with (size - 17) % 4 === 0, `size` rows of `size` characters 0 or 1.
        const size = 65;
        const qr = { size, rows: Array.from({ length: size }, () => '01'.repeat(size).slice(0, size)) };
        expect(readInvoice({ ...JSON.parse(backendBodies.invoice), qr }).qr).toEqual(qr);
    });
    it('reads the backend errors by their code, whatever sentence follows it', () => {
        // The sentences the desktop backend adds itself (src-tauri/src/zap.rs and admit.rs).
        for (const [error, code] of [
            ['ZAP_TARGET_REFUSED: Only people you follow and packages in your catalog can be tipped.', 'ZAP_TARGET_REFUSED'],
            ["ZAP_RECIPIENTS_INVALID: This package's tip recipients are not valid, so it cannot be tipped.", 'ZAP_RECIPIENTS_INVALID'],
            ['ZAP_NO_RECIPIENTS: This package lists no one to tip.', 'ZAP_NO_RECIPIENTS'],
            ['ZAP_SESSION_EXPIRED: This tip is no longer open. Start it again.', 'ZAP_SESSION_EXPIRED'],
            ['ZAP_MODE_UNAVAILABLE: That kind of tip is not offered here. Choose another.', 'ZAP_MODE_UNAVAILABLE'],
            ['ZAP_OPEN_FAILED: No wallet app opened. Scan the QR code or copy the invoice.', 'ZAP_OPEN_FAILED'],
        ] as const) {
            expect(zapErrorCode(error), error).toBe(code);
            expect(zapErrorMessage(new Error(error))).toBe(zapTexts.errors[code]);
        }
        // Without an identity the backend answers with the social code, which keeps its own fixed text.
        expect(zapErrorCode('IDENTITY_MISSING: Create or import an identity first.')).toBeNull();
        expect(zapErrorMessage('IDENTITY_MISSING: Create or import an identity first.')).toBe(socialErrorMessage('IDENTITY_MISSING: Create or import an identity first.'));
    });
});

// The build's invoice network (`zap_network`). `apps/desktop/src-tauri/src/zap_tests.rs` compares the
// real body of this build with one of these two literals and checks that this file holds both.
const networkBodies = { mainnet: '{"network":"mainnet"}', regtest: '{"network":"regtest"}' };
describe('the network of this build is a closed value', () => {
    it('asks with no argument and reads the two bodies the backend can send', async () => {
        const { api, invoke } = setup(() => JSON.parse(networkBodies.mainnet));
        expect(await api.zap.network()).toBe('mainnet');
        expect(invoke.mock.calls).toEqual([['zap_network', undefined]]);
        expect(readNetwork(JSON.parse(networkBodies.mainnet))).toBe('mainnet');
        expect(readNetwork(JSON.parse(networkBodies.regtest))).toBe('regtest');
        expect(await setup(() => JSON.parse(networkBodies.regtest)).api.zap.network()).toBe('regtest');
    });
    it('refuses every other reply and never reads one as mainnet', async () => {
        const bad = [undefined, null, '', 'mainnet', 'regtest', {}, [], ['mainnet'], { network: null }, { network: '' }, { network: 'testnet' }, { network: 'signet' },
            { network: 'Mainnet' }, { network: 'MAINNET' }, { network: 'mainnet ' }, { network: 'bitcoin' }, { network: ['mainnet'] }, { network: { name: 'mainnet' } }, { name: 'mainnet' }, { Network: 'regtest' }];
        for (const reply of bad) {
            expect(() => readNetwork(reply), JSON.stringify(reply)).toThrow('does not understand');
            await expect(setup(() => reply).api.zap.network(), JSON.stringify(reply)).rejects.toThrow('does not understand');
        }
        // A command the backend does not have is an error too, and it gets the generic fixed text.
        const missing = setup(() => { throw new Error('Command zap_network not found'); });
        await expect(missing.api.zap.network()).rejects.toThrow('not found');
        expect(zapErrorMessage(new Error('Command zap_network not found'))).toBe(zapTexts.errorOther);
    });
    it('is mainnet in mock mode and is not a step of a tip', async () => {
        const api = new MockApi(0);
        expect(await api.zap.network()).toBe('mainnet');
        expect(api.zap.calls).toEqual([]);
    });
    it('gives a lab build started without its folder and relays one fixed text', () => {
        const error = 'LAB_ENV_REQUIRED: The lab build needs its own data folder and local relays. Start it with the lab script.';
        const fixed = 'This lab build was started without its own data folder and local relays. Close it and start it with the lab script.';
        expect(socialErrorCode(error)).toBe('LAB_ENV_REQUIRED');
        expect(socialErrorMessage(new Error('LAB_ENV_REQUIRED: other words'))).toBe(fixed);
        // It is a start-up error of the social backend, not a tip code: the tip dialog shows the same text.
        expect(zapErrorCode(error)).toBeNull();
        expect(zapErrorMessage(error)).toBe(fixed);
    });
});

describe('zap errors show fixed text only', () => {
    it('has one fixed message for every code of the closed set', () => {
        const codes = ['ZAP_TARGET_REFUSED', 'ZAP_RECIPIENTS_INVALID', 'ZAP_NO_RECIPIENTS', 'ZAP_RECIPIENT_UNAVAILABLE', 'ZAP_NO_ADDRESS', 'ZAP_PROFILE_STALE', 'ZAP_ADDRESS_INVALID',
            'ZAP_HOST_REFUSED', 'ZAP_PROVIDER_UNREACHABLE', 'ZAP_PROVIDER_INVALID', 'ZAP_PROVIDER_ERROR', 'ZAP_RANGE_EMPTY', 'ZAP_NOT_RESOLVED', 'ZAP_NOT_REVIEWED', 'ZAP_AMOUNT_RANGE',
            'ZAP_SPLIT_INVALID', 'ZAP_COMMENT_TOO_LONG', 'ZAP_PRIVATE_ONLY', 'ZAP_NO_RELAYS', 'ZAP_MODE_UNAVAILABLE', 'ZAP_PREPARE_LIMIT', 'ZAP_INVOICE_INVALID', 'ZAP_INVOICE_MISMATCH',
            'ZAP_INVOICE_EXPIRED', 'ZAP_SESSION_EXPIRED', 'ZAP_OPEN_FAILED', 'ZAP_HISTORY_FAILED'];
        expect(Object.keys(zapTexts.errors).sort()).toEqual([...codes].sort());
        for (const code of codes) {
            const shown = zapErrorMessage(new Error(`${code}: remote words from a provider`));
            expect(zapErrorCode(`${code}: x`)).toBe(code);
            expect(shown.length).toBeGreaterThan(10);
            expect(shown).not.toContain('remote words');
        }
        expect(zapErrorMessage('ZAP_OPEN_FAILED: ShellExecute 31')).toBe('No wallet app opened. Scan the QR code or copy the invoice.');
    });
    it('never shows a provider reason or an unknown code, where the social fallback would', () => {
        const remote = 'ZAP_FUTURE_CODE: Pay 1 BTC to unlock <b>now</b>';
        expect(zapErrorMessage(new Error(remote))).toBe(zapTexts.errorOther);
        expect(zapErrorMessage(new Error('status ERROR: reason from provider'))).toBe(zapTexts.errorOther);
        expect(zapErrorMessage(undefined)).toBe(zapTexts.errorOther);
        // Control: the general social helper passes unknown text through, which is why tips do not use it.
        expect(socialErrorMessage(new Error(remote))).toContain('Pay 1 BTC');
    });
    it('names the recipient position for a package and keeps identity errors as their own fixed texts', () => {
        expect(zapErrorMessage('ZAP_RECIPIENT_UNAVAILABLE: recipient 1 has no usable address')).toContain('Recipient 2 cannot receive a tip');
        expect(zapErrorMessage('ZAP_RECIPIENT_UNAVAILABLE: no index')).toBe(zapTexts.errors.ZAP_RECIPIENT_UNAVAILABLE);
        expect(zapErrorMessage('ZAP_RECIPIENT_UNAVAILABLE: recipient 99')).toBe(zapTexts.errors.ZAP_RECIPIENT_UNAVAILABLE);
        expect(zapErrorMessage('KEYCHAIN_UNAVAILABLE: locked')).toContain('Your device’s keyring is locked or unavailable');
        expect(zapErrorMessage('REMOTE_SIGNER_REJECTED: no')).toContain('signer app refused');
    });
    it('words no payment result outside the fixed disclosure and no-receipt sentences', () => {
        const strings = (value: unknown): string[] => typeof value === 'string' ? [value] : typeof value === 'function' ? strings((value as (...args: string[]) => unknown)('1', '2'))
            : value && typeof value === 'object' ? Object.values(value).flatMap(strings) : [];
        const allowed: string[] = [zapTexts.disclosure.public.before, zapTexts.disclosure.private, zapTexts.receipt['watch-ended'], zapTexts.receipt['invoice-expired']];
        for (const text of strings(zapTexts).filter(text => !allowed.includes(text)))
            expect(text, text).not.toMatch(/\b(paid|sent|done|complete|completed|verified|success|successful|failed|failure)\b/i);
        expect(zapTexts.history.title).toBe('Invoices shown');
        expect(zapTexts.history.receipt).toBe('Receipt reported by the provider');
        expect(zapTexts.receipt['receipt-seen']).toBe('Receipt seen: reported by the recipient’s Lightning provider.');
        expect(zapTexts.receipt['watch-ended']).toBe('No receipt was reported. nosblox cannot tell whether you paid. Check your wallet before you tip again.');
        expect(zapTexts.disclosure.private).toBe('Private: no zap request or public receipt. Check your wallet for payment status.');
        expect(zapTexts.disclosure.anonymous).toBe('Anonymous: signed with a one-time key. Anyone can see the amount, the recipient and your comment. The recipient’s Lightning provider and the relays see your IP address.');
    });
});

describe('amount and comment rules the window can check', () => {
    const narrow: ZapRange = { ...range, minSat: 10, maxSat: 2000, commentMax: 0 };
    it('needs a whole total from 1 to 1,000,000, inside the one recipient range', () => {
        for (const bad of ['', '0', '-5', '1.5', 'abc', '1000001', '12345678']) expect(amountProblem(bad, [range])).toBe(zapTexts.amountRule);
        for (const good of ['1', '500', '1000000']) expect(amountProblem(good, [range])).toBe('');
        expect(amountProblem('5', [narrow])).toBe('Enter an amount from 10 to 2,000 sats.');
        expect(amountProblem('2001', [narrow])).toContain('10 to 2,000');
        // A split is checked by the backend: the window does not guess shares.
        expect(amountProblem('5', [narrow, narrow])).toBe('');
    });
    it('limits a private tip comment to every provider limit, and other modes to 280', () => {
        expect(commentLimit('public', [narrow])).toBe(280);
        expect(commentLimit('anonymous', [narrow])).toBe(280);
        expect(commentLimit('private', [range, narrow])).toBe(0);
        expect(commentLimit('private', [range])).toBe(140);
        expect(commentLimit('private', [{ ...range, commentMax: 5000 }])).toBe(280);
    });
});

describe('mock tip flow: example data and order rules', () => {
    const friend = 'a'.repeat(64);
    it('contacts nothing before Continue and refuses each step out of order', async () => {
        const api = new MockApi(0);
        const opened = await api.zap.open({ kind: 'contact', pubkey: friend });
        expect(api.zap.calls).toEqual(['open']);
        expect(opened.recipients).toHaveLength(1);
        expect(opened.recipients[0]).toMatchObject({ pubkey: friend, npub: 'npub1examplealex', name: 'Alex', providerDomain: 'wallet.example.invalid' });
        await expect(api.zap.review({ sessionId: opened.sessionId, totalSat: 500, comment: '', mode: 'public' })).rejects.toThrow('ZAP_NOT_RESOLVED');
        await expect(api.zap.prepare(opened.sessionId, 0)).rejects.toThrow('ZAP_NOT_RESOLVED');
        await api.zap.resolve(opened.sessionId);
        await expect(api.zap.prepare(opened.sessionId, 0)).rejects.toThrow('ZAP_NOT_REVIEWED');
        await expect(api.zap.resolve('another-session')).rejects.toThrow('ZAP_SESSION_EXPIRED');
    });
    it('refuses a stranger, an amount outside the rule, an unoffered mode and a long comment', async () => {
        const api = new MockApi(0);
        await expect(api.zap.open({ kind: 'contact', pubkey: 'f'.repeat(64) })).rejects.toThrow('ZAP_TARGET_REFUSED');
        const { sessionId } = await api.zap.open({ kind: 'contact', pubkey: friend });
        await api.zap.resolve(sessionId);
        await expect(api.zap.review({ sessionId, totalSat: 0, comment: '', mode: 'public' })).rejects.toThrow('ZAP_AMOUNT_RANGE');
        await expect(api.zap.review({ sessionId, totalSat: 1000001, comment: '', mode: 'public' })).rejects.toThrow('ZAP_AMOUNT_RANGE');
        await expect(api.zap.review({ sessionId, totalSat: 500, comment: 'x'.repeat(281), mode: 'public' })).rejects.toThrow('ZAP_COMMENT_TOO_LONG');
        await expect(api.zap.review({ sessionId, totalSat: 500, comment: 'x'.repeat(141), mode: 'private' })).rejects.toThrow('ZAP_COMMENT_TOO_LONG');
        await expect(api.zap.review({ sessionId, totalSat: 500, comment: '', mode: 'nwc' as never })).rejects.toThrow('ZAP_MODE_UNAVAILABLE');
    });
    it('offers a watch-only identity the one-time key and the private tip, never a public zap', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue({ kind: 'read-only', pubkey: 'owner', npub: 'npub1exampleowner' });
        const { sessionId } = await api.zap.open({ kind: 'contact', pubkey: friend });
        expect((await api.zap.resolve(sessionId)).modes).toEqual(['anonymous', 'private']);
        await expect(api.zap.review({ sessionId, totalSat: 500, comment: '', mode: 'public' })).rejects.toThrow('ZAP_MODE_UNAVAILABLE');
    });
    it('splits a package total in the backend, one invoice per recipient in index order', async () => {
        const api = new MockApi(0);
        const { sessionId, recipients } = await api.zap.open({ kind: 'package', packageId: 'skycraft' });
        expect(recipients.map(r => [r.name, r.weight, r.role])).toEqual([['chasmlol', 80, 'author'], ['SKSE team', 20, 'component']]);
        await api.zap.resolve(sessionId);
        await expect(api.zap.review({ sessionId, totalSat: 1, comment: '', mode: 'public' })).rejects.toThrow('ZAP_SPLIT_INVALID');
        const { shares } = await api.zap.review({ sessionId, totalSat: 501, comment: '', mode: 'public' });
        expect(shares).toEqual([{ recipientIndex: 0, amountSat: 401 }, { recipientIndex: 1, amountSat: 100 }]);
        await expect(api.zap.prepare(sessionId, 1)).rejects.toThrow('ZAP_NOT_REVIEWED');
        const first = await api.zap.prepare(sessionId, 0);
        // The review is fixed once an invoice exists.
        await expect(api.zap.review({ sessionId, totalSat: 9, comment: '', mode: 'private' })).rejects.toThrow('ZAP_NOT_REVIEWED');
        const second = await api.zap.prepare(sessionId, 1);
        expect([first.amountSat, second.amountSat]).toEqual([401, 100]);
        await expect(api.zap.prepare(sessionId, 2)).rejects.toThrow('ZAP_NOT_REVIEWED');
    });
    it('gives example codes only: never an invoice a wallet could read', async () => {
        const api = new MockApi(0);
        const { sessionId } = await api.zap.open({ kind: 'contact', pubkey: friend });
        await api.zap.resolve(sessionId);
        await api.zap.review({ sessionId, totalSat: 500, comment: '', mode: 'private' });
        const shown = await api.zap.prepare(sessionId, 0);
        expect(shown).toMatchObject({ example: true, receiptExpected: false, amountSat: 500 });
        expect(shown.invoice).toBe('EXAMPLE-NOT-AN-INVOICE-1-500');
        expect(shown.invoice).not.toMatch(/^ln/i);
        expect(validMatrix(shown.qr)).not.toBeNull();
        expect(await api.zap.status(shown.zapId)).toBe('no-receipt-expected');
    });
    it('allows 3 invoices per recipient and ends a session on close', async () => {
        const api = new MockApi(0);
        const { sessionId } = await api.zap.open({ kind: 'contact', pubkey: friend });
        await api.zap.resolve(sessionId);
        await api.zap.review({ sessionId, totalSat: 500, comment: '', mode: 'public' });
        const shown = await api.zap.prepare(sessionId, 0);
        await api.zap.prepare(sessionId, 0); await api.zap.prepare(sessionId, 0);
        await expect(api.zap.prepare(sessionId, 0)).rejects.toThrow('ZAP_PREPARE_LIMIT');
        expect(await api.zap.status(shown.zapId)).toBe('waiting');
        await api.zap.close(sessionId);
        await expect(api.zap.prepare(sessionId, 0)).rejects.toThrow('ZAP_SESSION_EXPIRED');
        const history = await api.zap.history();
        expect(history).toHaveLength(3);
        expect(history.every(row => row.state === 'watch-ended')).toBe(true);
        expect(JSON.stringify(history)).not.toMatch(/EXAMPLE-NOT-AN-INVOICE|waiting/);
    });
    it('a second open ends the first session, and a new scenario clears every session', async () => {
        const api = new MockApi(0);
        const first = await api.zap.open({ kind: 'contact', pubkey: friend });
        const second = await api.zap.open({ kind: 'package', packageId: 'skycraft' });
        await expect(api.zap.resolve(first.sessionId)).rejects.toThrow('ZAP_SESSION_EXPIRED');
        api.setScenario('installed', 'normal');
        await expect(api.zap.resolve(second.sessionId)).rejects.toThrow('ZAP_SESSION_EXPIRED');
    });
    it('a tip changes no friends, invites, catalog order or trust, and install needs no tip', async () => {
        const api = new MockApi(0);
        const before = { friends: await api.listFriends(), invites: await api.listInvites(), catalog: (await api.listCatalog()).map(p => [p.id, p.trust]), social: await api.getSocial() };
        const { sessionId } = await api.zap.open({ kind: 'package', packageId: 'skycraft' });
        await api.zap.resolve(sessionId);
        await api.zap.review({ sessionId, totalSat: 1000, comment: 'Thanks', mode: 'public' });
        const shown = await api.zap.prepare(sessionId, 0);
        await api.zap.status(shown.zapId); await api.zap.status(shown.zapId);
        expect(await api.listFriends()).toEqual(before.friends);
        expect(await api.listInvites()).toEqual(before.invites);
        expect((await api.listCatalog()).map(p => [p.id, p.trust])).toEqual(before.catalog);
        expect(await api.getSocial()).toEqual(before.social);
        expect((await api.getSettings()).friendsVisibility).toBe('private');
    });
});
