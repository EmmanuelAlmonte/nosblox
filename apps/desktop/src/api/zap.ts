import { socialErrorCode, socialErrorMessage } from './socialErrors';
import type { QrMatrix, ZapHistoryEntry, ZapInvoice, ZapMode, ZapNetwork, ZapRange, ZapReceiptState, ZapRecipient, ZapResolved, ZapReview, ZapSession } from './types';
// Zap tips paid from the player's own wallet (docs/design/verification-and-tips.md 3.2, 3.9 to 3.13).
// nosblox resolves the recipient, gets and checks an invoice and shows it. It never pays and never
// learns whether the player paid, so no text here words a payment result.

export const MAX_TIP_SATS = 1_000_000;
export const MAX_COMMENT = 280;
export const MAX_RECIPIENTS = 8;
/** Display limits for remote text: profile names, Lightning addresses and provider hosts. */
export const MAX_NAME_TEXT = 64;
export const MAX_ADDRESS_TEXT = 320;
export const MAX_DOMAIN_TEXT = 253;
export const MAX_INVOICE = 4096;
/** How often the dialog asks the backend whether a receipt arrived. */
export const RECEIPT_POLL_MS = 3_000;
/** How often the dialog checks the invoice's expiry against the PC clock. */
export const EXPIRY_TICK_MS = 5_000;

/** Every fixed string of the tip dialog and history, in one table. */
export const zapTexts = {
    /** Shown before Continue for each distinct provider, and in review for a differing callback host. */
    provider: { before: 'Continuing contacts ', after: '. It will see your IP address.' },
    providersLead: 'nosblox has contacted no Lightning provider yet. Check who gets this tip and where it goes.',
    /** Shown in its place once Continue was pressed: a provider may have been contacted by then. */
    providersCheck: 'Check who gets this tip and where it goes.',
    modes: {
        public: { label: 'Public zap', hint: 'Anyone can see it' },
        anonymous: { label: 'Anonymous zap', hint: 'One-time key' },
        private: { label: 'Private tip', hint: 'No public receipt' },
    },
    modeOff: 'A mode that is off is not offered for this tip. The recipient’s provider, your identity or your relay settings do not allow it.',
    /** 3.10: no package is named, and no friendship is claimed. */
    disclosure: {
        public: { before: 'Public: anyone can see that you sent ', middle: ' sats to ', after: ', along with your comment.' },
        publicReceipt: 'The receipt is published to your relays. The recipient may not see it in their own app.',
        anonymous: 'Anonymous: signed with a one-time key. Anyone can see the amount, the recipient and your comment. The recipient’s Lightning provider and the relays see your IP address.',
        anonymousReceipt: 'The receipt is published to the default relays. The recipient may not see it in their own app.',
        private: 'Private: no zap request or public receipt. Check your wallet for payment status.',
    },
    range: (min: string, max: string) => `Accepts ${min} to ${max} sats.`,
    noZap: 'This provider does not support Nostr zaps. Only a private tip is offered.',
    amountRule: 'Enter a whole amount from 1 to 1,000,000 sats.',
    amountRange: (min: string, max: string) => `Enter an amount from ${min} to ${max} sats.`,
    commentOff: 'This provider takes no comment with a private tip.',
    commentLimit: (max: string) => `A private tip to this provider can carry ${max} characters.`,
    example: 'Example code, not a real invoice',
    invoice: {
        heading: (index: string, count: string) => `Invoice ${index} of ${count}`,
        how: 'Scan the code with a Lightning wallet, or use a wallet app on this PC. nosblox never pays for you.',
        noQr: 'This invoice does not fit a QR code. Open it in a wallet or copy it.',
        expired: 'This invoice has expired, so it is no longer shown.',
        copied: 'Copied.',
        copyFailed: 'Could not copy. Select the invoice text and copy it yourself.',
        walletAsked: 'Asked this PC to open a wallet app. If none opened, scan the code or copy the invoice.',
        qrLabel: 'QR code of the invoice',
    },
    /** 3.7: a receipt is a report by the provider, never proof of payment. */
    receipt: {
        'waiting': 'Waiting for a receipt from the recipient’s Lightning provider.',
        'receipt-seen': 'Receipt seen: reported by the recipient’s Lightning provider.',
        'watch-ended': 'No receipt was reported. nosblox cannot tell whether you paid. Check your wallet before you tip again.',
        'invoice-expired': 'No receipt was reported. nosblox cannot tell whether you paid. Check your wallet before you tip again.',
        'no-receipt-expected': 'Only your wallet shows the result of a private tip.',
    },
    split: {
        shown: (shown: string, count: string) => `${shown} of ${count} invoices shown.`,
        stopped: (shown: string, count: string) => `${shown} of ${count} invoices shown; the rest were not created.`,
        notCreated: 'No invoice created',
        next: 'Next recipient',
    },
    /** A regtest lab build only (`zap_network` answers `regtest`). A normal build shows neither. */
    lab: {
        banner: 'Lab build: Lightning test network (regtest). Coins here have no value.',
        invoice: 'Test invoice. A real wallet cannot pay it. Pay it with the lab script.',
        /** In place of the usual line when the invoice does not fit a QR code. */
        noQr: 'Test invoice. Pay it with the lab script.',
    },
    history: {
        title: 'Invoices shown',
        lead: 'One line for each invoice nosblox showed on this PC. nosblox never learns what happened in your wallet.',
        empty: 'No invoice has been shown yet.',
        unavailable: 'The list of shown invoices could not be loaded. Try again.',
        receipt: 'Receipt reported by the provider',
    },
    errors: {
        ZAP_TARGET_REFUSED: 'Only people on your friends list and packages in your catalog can be tipped.',
        ZAP_RECIPIENTS_INVALID: 'This package’s tip recipients are not valid, so it cannot be tipped.',
        ZAP_NO_RECIPIENTS: 'This package lists no tip recipients.',
        ZAP_RECIPIENT_UNAVAILABLE: 'One recipient cannot receive a tip right now, so nothing was started. A package tip needs every recipient.',
        ZAP_NO_ADDRESS: 'nosblox found no Lightning address for this person on your relays.',
        ZAP_PROFILE_STALE: 'Your relays returned an older profile than the one nosblox already has, so nothing was started. Sync your friends, then try again.',
        ZAP_ADDRESS_INVALID: 'This Lightning address is not valid.',
        ZAP_HOST_REFUSED: 'nosblox does not contact this Lightning provider’s address.',
        ZAP_PROVIDER_UNREACHABLE: 'The Lightning provider did not answer. Try again later.',
        ZAP_PROVIDER_INVALID: 'The Lightning provider’s reply is not one nosblox accepts.',
        ZAP_PROVIDER_ERROR: 'The Lightning provider refused the request.',
        ZAP_RANGE_EMPTY: 'This provider accepts no whole-sat amount that nosblox offers.',
        ZAP_NOT_RESOLVED: 'This step needs Continue first. Close this dialog and start again.',
        ZAP_NOT_REVIEWED: 'This step needs the review first. Close this dialog and start again.',
        ZAP_AMOUNT_RANGE: 'Choose an amount inside the range shown.',
        ZAP_SPLIT_INVALID: 'This amount does not split inside every recipient’s range. Choose another amount.',
        ZAP_COMMENT_TOO_LONG: 'Shorten the comment.',
        ZAP_PRIVATE_ONLY: 'Private-only mode is on, so only a private tip is offered.',
        ZAP_NO_RELAYS: 'This mode needs a public relay to read the receipt from. Choose a private tip, or add a relay in Settings.',
        ZAP_MODE_UNAVAILABLE: 'That mode is not offered for this tip. Choose another.',
        ZAP_PREPARE_LIMIT: 'nosblox asked this provider for an invoice 3 times. Close this dialog and start again.',
        ZAP_INVOICE_INVALID: 'The provider’s invoice did not get through nosblox’s checks, so it is not shown.',
        ZAP_INVOICE_MISMATCH: 'The provider’s invoice does not match this tip, so it is not shown.',
        ZAP_INVOICE_EXPIRED: 'This invoice has expired.',
        ZAP_SESSION_EXPIRED: 'This tip took too long, or your identity changed. Close this dialog and start again.',
        ZAP_OPEN_FAILED: 'No wallet app opened. Scan the QR code or copy the invoice.',
        ZAP_HISTORY_FAILED: 'Your tip history could not be saved, so no invoice is shown. Try again.',
    },
    recipientUnavailable: (position: string) => `Recipient ${position} cannot receive a tip right now, so nothing was started. A package tip needs every recipient.`,
    errorOther: 'The tip could not continue. Close this dialog and try again.',
} as const;
export type ZapErrorCode = keyof typeof zapTexts.errors;

function errorText(error: unknown): string { return typeof error === 'string' ? error : error instanceof Error ? error.message : ''; }
export function zapErrorCode(error: unknown): ZapErrorCode | null {
    const code = /^([A-Z][A-Z0-9_]*)\b/.exec(errorText(error))?.[1];
    return code && Object.hasOwn(zapTexts.errors, code) ? code as ZapErrorCode : null;
}
/**
 * The fixed message for a tip error. A provider's or relay's own words are never shown:
 * a code this build does not know gets one generic message.
 */
export function zapErrorMessage(error: unknown): string {
    const code = zapErrorCode(error);
    if (code === 'ZAP_RECIPIENT_UNAVAILABLE') {
        // The backend names the recipient by its zero-based index; only that number is read.
        const index = /^[A-Z_]+:?\D*(\d{1,2})\b/.exec(errorText(error))?.[1];
        return index !== undefined && Number(index) < MAX_RECIPIENTS ? zapTexts.recipientUnavailable(String(Number(index) + 1)) : zapTexts.errors[code];
    }
    if (code) return zapTexts.errors[code];
    // Identity, signer and relay errors keep their own fixed texts (socialErrors.ts).
    return socialErrorCode(error) ? socialErrorMessage(error) : zapTexts.errorOther;
}

/** Sats with thousands separators, the same on every PC. */
export const sats = (value: number): string => value.toLocaleString('en-US');

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const text = (value: unknown, max: number): value is string => typeof value === 'string' && value.length > 0 && value.length <= max;
const whole = (value: unknown, min: number, max: number): value is number => Number.isSafeInteger(value) && (value as number) >= min && (value as number) <= max;
const modes: readonly ZapMode[] = ['public', 'anonymous', 'private'];
const receiptStates: readonly ZapReceiptState[] = ['waiting', 'receipt-seen', 'watch-ended', 'invoice-expired', 'no-receipt-expected'];
const malformed = (): never => { throw new Error('The backend sent a tip result nosblox does not understand.'); };

/** A QR matrix as the backend sends it: 21 to 177 modules square (QR versions 1 to 40), rows of `0` and `1`. */
export function validMatrix(value: unknown): QrMatrix | null {
    if (!isRecord(value) || !whole(value.size, 21, 177) || (value.size - 17) % 4 !== 0) return null;
    const { size, rows } = value;
    if (!Array.isArray(rows) || rows.length !== size) return null;
    if (!rows.every(row => typeof row === 'string' && row.length === size && /^[01]+$/.test(row))) return null;
    return { size, rows: rows as string[] };
}

// Readers for the `zap_*` results. The backend is ours, but its strings come from profiles and
// providers; a result with an unexpected shape is refused as a whole instead of half shown.
export function readSession(value: unknown): ZapSession {
    if (!isRecord(value) || !text(value.sessionId, 128) || !Array.isArray(value.recipients)) return malformed();
    if (value.recipients.length < 1 || value.recipients.length > MAX_RECIPIENTS) return malformed();
    const recipients = value.recipients.map((item: unknown): ZapRecipient => {
        if (!isRecord(item) || typeof item.pubkey !== 'string' || !/^[0-9a-f]{64}$/.test(item.pubkey)) return malformed();
        if (!text(item.npub, 128) || !/^npub1[0-9a-z]+$/.test(item.npub)) return malformed();
        // A profile without a name, and a friend (who has no role), may arrive as null or be left out.
        const name = item.name ?? ''; const role = item.role ?? '';
        if (typeof name !== 'string' || typeof role !== 'string' || !whole(item.weight, 1, 10_000)) return malformed();
        if (!text(item.address, 4096) || !text(item.providerDomain, 4096)) return malformed();
        return { pubkey: item.pubkey, npub: item.npub, name, role, weight: item.weight, address: item.address, providerDomain: item.providerDomain };
    });
    return { sessionId: value.sessionId, recipients };
}
export function readResolved(value: unknown): ZapResolved {
    if (!isRecord(value) || !Array.isArray(value.recipients) || !Array.isArray(value.modes)) return malformed();
    if (value.recipients.length < 1 || value.recipients.length > MAX_RECIPIENTS) return malformed();
    const recipients = value.recipients.map((item: unknown): ZapRange => {
        if (!isRecord(item) || typeof item.canZap !== 'boolean' || typeof item.callbackDomain !== 'string') return malformed();
        if (!whole(item.minSat, 1, MAX_TIP_SATS) || !whole(item.maxSat, item.minSat, MAX_TIP_SATS)) return malformed();
        // A provider may allow any comment length (LUD-12); nosblox never sends more than 280 characters.
        if (typeof item.commentMax !== 'number' || !(item.commentMax >= 0)) return malformed();
        return { canZap: item.canZap, minSat: item.minSat, maxSat: item.maxSat, commentMax: Math.min(MAX_COMMENT, Math.floor(item.commentMax)), callbackDomain: item.callbackDomain };
    });
    if (!value.modes.every(mode => modes.includes(mode as ZapMode))) return malformed();
    return { recipients, modes: modes.filter(mode => (value.modes as unknown[]).includes(mode)) };
}
/** One share for every recipient, returned in recipient order. */
export function readReview(value: unknown): ZapReview {
    if (!isRecord(value) || !Array.isArray(value.shares) || value.shares.length < 1 || value.shares.length > MAX_RECIPIENTS) return malformed();
    const count = value.shares.length;
    const shares = value.shares.map((item: unknown) => {
        if (!isRecord(item) || !whole(item.recipientIndex, 0, count - 1) || !whole(item.amountSat, 1, MAX_TIP_SATS)) return malformed();
        return { recipientIndex: item.recipientIndex, amountSat: item.amountSat };
    }).sort((a, b) => a.recipientIndex - b.recipientIndex);
    if (shares.some((share, index) => share.recipientIndex !== index)) return malformed();
    return { shares };
}
export function readInvoice(value: unknown): ZapInvoice {
    if (!isRecord(value) || !text(value.zapId, 128) || !whole(value.amountSat, 1, MAX_TIP_SATS)) return malformed();
    // The backend lower-cases the invoice it checked; anything else is not shown.
    if (!text(value.invoice, MAX_INVOICE) || !/^[a-z0-9]+$/.test(value.invoice)) return malformed();
    if (!whole(value.expiresAt, 1, Number.MAX_SAFE_INTEGER) || typeof value.receiptExpected !== 'boolean') return malformed();
    return { zapId: value.zapId, amountSat: value.amountSat, invoice: value.invoice, qr: validMatrix(value.qr), expiresAt: value.expiresAt, receiptExpected: value.receiptExpected };
}
export function readReceiptState(value: unknown): ZapReceiptState {
    const state = isRecord(value) ? value.state : undefined;
    return receiptStates.includes(state as ZapReceiptState) ? state as ZapReceiptState : malformed();
}
const networks: readonly ZapNetwork[] = ['mainnet', 'regtest'];
/** `{ network }` from `zap_network`. Only the two known names pass: an unknown network is never read as mainnet. */
export function readNetwork(value: unknown): ZapNetwork {
    const network = isRecord(value) ? value.network : undefined;
    return networks.includes(network as ZapNetwork) ? network as ZapNetwork : malformed();
}
/** A stored `waiting` reads as `watch-ended` (3.8). An entry with an unexpected shape is left out. */
export function readHistory(value: unknown): ZapHistoryEntry[] {
    if (!Array.isArray(value)) return [];
    return value.slice(-500).flatMap((item: unknown): ZapHistoryEntry[] => {
        if (!isRecord(item) || !whole(item.time, 0, Number.MAX_SAFE_INTEGER) || !whole(item.amountSat, 1, MAX_TIP_SATS)) return [];
        if (item.targetKind !== 'contact' && item.targetKind !== 'package') return [];
        if (typeof item.recipient !== 'string' || !/^[0-9a-f]{64}$/.test(item.recipient) || !modes.includes(item.mode as ZapMode)) return [];
        if (typeof item.providerDomain !== 'string' || typeof item.paymentHash !== 'string' || !receiptStates.includes(item.state as ZapReceiptState)) return [];
        return [{ time: item.time, targetKind: item.targetKind, recipient: item.recipient, amountSat: item.amountSat, mode: item.mode as ZapMode,
            providerDomain: item.providerDomain, paymentHash: item.paymentHash, state: item.state === 'waiting' ? 'watch-ended' : item.state as ZapReceiptState }];
    });
}

/** The comment limit for a mode: 280 characters, and for a private tip each provider's own limit too. */
export function commentLimit(mode: ZapMode, ranges: readonly ZapRange[]): number {
    return mode === 'private' ? Math.min(MAX_COMMENT, ...ranges.map(range => range.commentMax)) : MAX_COMMENT;
}
/**
 * What the window can check before `zap_review`: a whole total from 1 to 1,000,000, inside the
 * one recipient's range. The backend computes and checks every share of a split.
 */
export function amountProblem(amount: string, ranges: readonly ZapRange[]): string {
    if (!/^\d{1,7}$/.test(amount) || Number(amount) < 1 || Number(amount) > MAX_TIP_SATS) return zapTexts.amountRule;
    const only = ranges.length === 1 ? ranges[0]! : null;
    return only && (Number(amount) < only.minSat || Number(amount) > only.maxSat) ? zapTexts.amountRange(sats(only.minSat), sats(only.maxSat)) : '';
}
