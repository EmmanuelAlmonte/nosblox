import { splitTip } from './policy';
import { contactName } from './socialMapping';
import { MAX_COMMENT, MAX_RECIPIENTS, MAX_TIP_SATS } from './zap';
import type { Contact, Identity, QrMatrix, TipApi, TipRecipient, ZapHistoryEntry, ZapInvoice, ZapMode, ZapNetwork, ZapRange, ZapReceiptState, ZapRecipient, ZapResolved, ZapReview, ZapReviewInput, ZapSession, ZapTarget } from './types';
// EXAMPLE DATA: the mock tip flow. It contacts nothing, signs nothing and makes no invoice.
// Every "invoice" is the text EXAMPLE-NOT-AN-INVOICE and every code is seeded noise that no
// wallet can read. Names, npubs, addresses and provider domains are made up (.example.invalid).

const fail = (code: string, message: string): never => { throw new Error(`${code}: ${message}`); };
/** The steps the mock took, in order, so tests can check that nothing is contacted early. */
export type MockZapCall = 'open' | 'resolve' | 'review' | 'prepare' | 'openWallet' | 'status' | 'close' | 'history';
interface Session {
    id: string; target: ZapTarget; recipients: ZapRecipient[]; ranges: ZapRange[] | null; modes: ZapMode[];
    review: (ZapReviewInput & { shares: number[] }) | null; prepared: number; prepares: number[];
}
interface Shown { zapId: string; sessionId: string; state: ZapReceiptState; polls: number; entry: ZapHistoryEntry; }

/** Seeded noise in the shape of a QR matrix (version 4). Not a QR code: it has no finder patterns and encodes nothing. */
export function exampleMatrix(seed: string): QrMatrix {
    let state = [...seed].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 7);
    const next = () => { state = (Math.imul(state, 1664525) + 1013904223) >>> 0; return state / 4294967296; };
    const size = 33;
    return { size, rows: Array.from({ length: size }, () => Array.from({ length: size }, () => next() > .5 ? '1' : '0').join('')) };
}

export class MockZap implements TipApi {
    readonly calls: MockZapCall[] = [];
    private session: Session | null = null;
    private shown = new Map<string, Shown>();
    private entries: ZapHistoryEntry[] = [];
    private counter = 0;
    constructor(private readonly source: {
        wait: () => Promise<void>;
        now: () => number;
        identity: () => Promise<Identity | null>;
        contacts: () => Promise<Contact[]>;
        /** The package's example tip recipients; throws for an unknown package. */
        recipients: (packageId: string) => TipRecipient[];
    }) {}
    /** Ends every session and forgets the example history (a new mock scenario). */
    reset(): void { this.session = null; this.shown.clear(); this.entries = []; }
    private live(sessionId: string): Session {
        const session = this.session;
        return session && session.id === sessionId ? session : fail('ZAP_SESSION_EXPIRED', 'no live tip session');
    }
    async open(target: ZapTarget): Promise<ZapSession> {
        this.calls.push('open');
        await this.source.wait();
        let recipients: ZapRecipient[];
        if (target.kind === 'contact') {
            const contact = (await this.source.contacts()).find(entry => entry.pubkey === target.pubkey);
            if (!contact) return fail('ZAP_TARGET_REFUSED', 'this person is not on your friends list');
            recipients = [{ pubkey: contact.pubkey, npub: contact.npub, name: contactName(contact), role: '', weight: 1, address: 'friend@wallet.example.invalid', providerDomain: 'wallet.example.invalid' }];
        }
        else {
            const listed = this.source.recipients(target.packageId);
            if (listed.length === 0) return fail('ZAP_NO_RECIPIENTS', 'this package lists no tip recipients');
            if (listed.length > MAX_RECIPIENTS) return fail('ZAP_RECIPIENTS_INVALID', 'too many tip recipients');
            recipients = listed.map((recipient, index) => ({
                pubkey: (index + 1).toString(16).padStart(2, '0').repeat(32), npub: recipient.npub, name: recipient.name, role: recipient.role, weight: recipient.weight,
                address: `tips@${recipient.providerDomain}`, providerDomain: recipient.providerDomain,
            }));
        }
        // One session at a time: a second open ends the first.
        this.session = { id: `example-tip-${++this.counter}`, target, recipients, ranges: null, modes: [], review: null, prepared: 0, prepares: recipients.map(() => 0) };
        return structuredClone({ sessionId: this.session.id, recipients });
    }
    async resolve(sessionId: string): Promise<ZapResolved> {
        this.calls.push('resolve');
        const session = this.live(sessionId);
        await this.source.wait();
        const identity = await this.source.identity();
        session.ranges = session.recipients.map(() => ({ canZap: true, minSat: 1, maxSat: MAX_TIP_SATS, commentMax: 140, callbackDomain: 'pay.wallet.example.invalid' }));
        // A watch-only identity cannot sign a public zap; the one-time key and the private tip remain.
        session.modes = identity && identity.kind !== 'read-only' ? ['public', 'anonymous', 'private'] : ['anonymous', 'private'];
        return structuredClone({ recipients: session.ranges, modes: session.modes });
    }
    async review(input: ZapReviewInput): Promise<ZapReview> {
        this.calls.push('review');
        const session = this.live(input.sessionId);
        if (!session.ranges) return fail('ZAP_NOT_RESOLVED', 'continue first');
        if (session.prepared > 0) return fail('ZAP_NOT_REVIEWED', 'an invoice was already created for this review');
        if (!Number.isSafeInteger(input.totalSat) || input.totalSat < 1 || input.totalSat > MAX_TIP_SATS) return fail('ZAP_AMOUNT_RANGE', 'whole sats from 1 to 1,000,000');
        if (!session.modes.includes(input.mode)) return fail('ZAP_MODE_UNAVAILABLE', 'that mode is not offered');
        const limit = input.mode === 'private' ? Math.min(MAX_COMMENT, ...session.ranges.map(range => range.commentMax)) : MAX_COMMENT;
        if ([...input.comment].length > limit) return fail('ZAP_COMMENT_TOO_LONG', 'shorten the comment');
        const shares = splitTip(input.totalSat, session.recipients.map(recipient => ({ name: recipient.name, npub: recipient.npub, providerDomain: recipient.providerDomain, weight: recipient.weight, role: recipient.role }))).map(part => part.amount);
        if (shares.some((share, index) => share < session.ranges![index]!.minSat || share > session.ranges![index]!.maxSat))
            return fail(shares.length === 1 ? 'ZAP_AMOUNT_RANGE' : 'ZAP_SPLIT_INVALID', 'a share is outside its range');
        session.review = { ...input, shares };
        return { shares: shares.map((amountSat, recipientIndex) => ({ recipientIndex, amountSat })) };
    }
    async prepare(sessionId: string, recipientIndex: number): Promise<ZapInvoice> {
        this.calls.push('prepare');
        const session = this.live(sessionId);
        if (!session.ranges) return fail('ZAP_NOT_RESOLVED', 'continue first');
        const review = session.review;
        // In index order only; an earlier recipient may be asked again, up to 3 times.
        if (!review || !Number.isSafeInteger(recipientIndex) || recipientIndex < 0 || recipientIndex > session.prepared || recipientIndex >= session.recipients.length)
            return fail('ZAP_NOT_REVIEWED', 'review the tip first');
        if (session.prepares[recipientIndex]! >= 3) return fail('ZAP_PREPARE_LIMIT', 'three invoices were already asked for');
        session.prepares[recipientIndex]!++;
        await this.source.wait();
        if (this.session !== session) return fail('ZAP_SESSION_EXPIRED', 'the tip session ended');
        session.prepared = Math.max(session.prepared, recipientIndex + 1);
        const amountSat = review.shares[recipientIndex]!;
        const zapId = `example-zap-${++this.counter}`;
        const receiptExpected = review.mode !== 'private';
        const recipient = session.recipients[recipientIndex]!;
        const entry: ZapHistoryEntry = { time: this.source.now(), targetKind: session.target.kind, recipient: recipient.pubkey, amountSat, mode: review.mode,
            providerDomain: recipient.providerDomain, paymentHash: 'e'.repeat(64), state: receiptExpected ? 'waiting' : 'no-receipt-expected' };
        this.entries.push(entry);
        this.shown.set(zapId, { zapId, sessionId, state: entry.state, polls: 0, entry });
        const invoice = `EXAMPLE-NOT-AN-INVOICE-${recipientIndex + 1}-${amountSat}`;
        return { zapId, amountSat, invoice, qr: exampleMatrix(invoice), expiresAt: this.source.now() + 3600, receiptExpected, example: true };
    }
    /** Mock mode opens no program. */
    async openWallet(zapId: string): Promise<void> {
        this.calls.push('openWallet');
        if (!this.shown.has(zapId)) return fail('ZAP_SESSION_EXPIRED', 'no such invoice');
    }
    /** The example receipt "arrives" on the second check, so both texts can be reviewed. */
    async status(zapId: string): Promise<ZapReceiptState> {
        this.calls.push('status');
        const shown = this.shown.get(zapId);
        if (!shown) return fail('ZAP_SESSION_EXPIRED', 'no such invoice');
        if (shown.state === 'waiting' && ++shown.polls >= 2) { shown.state = 'receipt-seen'; shown.entry.state = 'receipt-seen'; }
        return shown.state;
    }
    async close(sessionId: string): Promise<void> {
        this.calls.push('close');
        // History never keeps `waiting`: a closed watch is written as ended.
        for (const shown of this.shown.values()) if (shown.sessionId === sessionId && shown.state === 'waiting') { shown.state = 'watch-ended'; shown.entry.state = 'watch-ended'; }
        if (this.session?.id === sessionId) this.session = null;
    }
    async history(): Promise<ZapHistoryEntry[]> {
        this.calls.push('history');
        await this.source.wait();
        return structuredClone(this.entries.map(entry => entry.state === 'waiting' ? { ...entry, state: 'watch-ended' as const } : entry));
    }
    /** Mock mode is never a lab build. Not a step of a tip, so it is not listed in `calls`. */
    async network(): Promise<ZapNetwork> { return 'mainnet'; }
}
