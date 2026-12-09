/**
 * The window's diagnostics (docs/design/diagnostics.md 4.8): `ui.nav`, `ui.action`, `ui.toast`,
 * `ui.state` and `ui.error` records, batched to the backend's `diag_ui` command, which writes them
 * into `desktop.jsonl` next to the backend's own records.
 *
 * Each player action gets its own op (`ui-…`); the action passes it to the backend command as
 * `diagOp`, so the backend's and the CLI's records of that action carry the same op.
 *
 * Records are flat maps of strings. Field names that look secret are dropped and text that looks
 * secret (private keys, signer URIs, invoices, 64-hex runs) is redacted before it leaves the
 * window; the backend checks again. Nothing here ever throws into the caller.
 */
import { rememberSupportEvent, resetSupportActivity } from './supportActivity';

export type DiagRecord = Record<string, string>;
export type DiagSink = (records: DiagRecord[]) => unknown;
export type DiagLevel = 'error' | 'warn' | 'info' | 'debug' | 'trace';

/** Records are sent after this long, or at once when a batch is full. */
export const DIAG_FLUSH_MS = 1_000;
/** Records per batch (the backend admits at most 64). */
export const DIAG_BATCH = 32;
/** Records kept while no sink is set or a batch waits; the oldest drop. */
export const DIAG_QUEUE = 256;
/** Longest value kept, as the backend's own records. */
export const DIAG_TEXT = 400;

const SECRET_KEY = /secret|nsec|password|passphrase|token|invoice|preimage|mnemonic|seed|bunker|private/i;
const SECRET_WORD = /^(?:.*?)(nsec1|ncryptsec1|bunker:\/\/|nostrconnect:\/\/|nostr\+walletconnect:\/\/|lnbc|lntb)/i;
const ERROR_CODE = /^[A-Z][A-Z0-9_]{2,63}$/;

/** Text with secret-looking words replaced, control characters removed, at most DIAG_TEXT characters. */
export function redactText(text: string): string {
    const words = String(text).split(/(\s+|["',;()<>])/);
    const out = words.map(word => {
        const secret = SECRET_WORD.exec(word);
        if (secret) return `${word.slice(0, secret.index + secret[0].length - secret[1]!.length)}[redacted]`;
        return word.replace(/[0-9a-fA-F]{64,}/g, '[hex]');
    }).join('');
    // eslint-disable-next-line no-control-regex
    const clean = out.replace(/[\u0000-\u001f\u007f]/g, ' ');
    return clean.length > DIAG_TEXT ? `${clean.slice(0, DIAG_TEXT)}…` : clean;
}

let sink: DiagSink | null = null;
let queue: DiagRecord[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;
let counter = 0;
const session = Math.floor(Math.random() * 0xffffff).toString(16);

/** A new op for one player action: `ui-<ms hex>-<window hex>-<n>`. */
export function newOp(): string {
    counter += 1;
    return `ui-${Date.now().toString(16)}-${session}-${counter}`;
}

/** Where batches go: the backend in the desktop app; nothing in mock mode or tests unless set. */
export function setDiagSink(next: DiagSink | null): void {
    sink = next;
    if (sink && queue.length) schedule();
}

function schedule(): void {
    if (timer !== null || !sink) return;
    timer = setTimeout(() => { timer = null; flushDiag(); }, DIAG_FLUSH_MS);
}

/** Sends what is queued now (in batches). */
export function flushDiag(): void {
    if (timer !== null) { clearTimeout(timer); timer = null; }
    if (!sink) return;
    while (queue.length) {
        const batch = queue.slice(0, DIAG_BATCH);
        queue = queue.slice(DIAG_BATCH);
        try { void Promise.resolve(sink(batch)).catch(() => undefined); }
        catch { /* Diagnostics never fail the window. */ }
    }
}

/** The records waiting to be sent (tests). */
export function pendingDiag(): readonly DiagRecord[] { return queue; }
/** Forgets everything queued and the sink (tests). */
export function resetDiag(): void {
    if (timer !== null) clearTimeout(timer);
    timer = null; queue = []; sink = null;
    resetSupportActivity();
}

type Fields = Record<string, string | number | boolean | null | undefined>;

/** Queues one record. Secret-looking keys are dropped; `code` is kept only as an error code. */
export function record(ev: `ui.${'nav' | 'action' | 'toast' | 'state' | 'error'}`, fields: Fields, options: { op?: string; corr?: string; lvl?: DiagLevel } = {}): void {
    try {
        rememberSupportEvent(ev, options.lvl, fields.code);
        const entry: DiagRecord = { ev };
        if (options.lvl) entry.lvl = options.lvl;
        if (options.op) entry.op = options.op;
        if (options.corr && /^[A-Za-z0-9-]{1,64}$/.test(options.corr)) entry.corr = options.corr;
        for (const [key, value] of Object.entries(fields)) {
            if (value === undefined || value === null || !/^[a-z0-9_]{1,32}$/.test(key) || SECRET_KEY.test(key)) continue;
            const text = String(value);
            if (key === 'code' && !ERROR_CODE.test(text)) continue;
            entry[key] = redactText(text);
        }
        queue.push(entry);
        if (queue.length > DIAG_QUEUE) queue = queue.slice(-DIAG_QUEUE);
        // An error goes at once: the window may not live through the next second.
        if (queue.length >= DIAG_BATCH || ev === 'ui.error') flushDiag(); else schedule();
    } catch { /* Diagnostics never fail the window. */ }
}

/** The leading CODE of a message (`CODE: text`), if any. */
export function errorCode(message: string): string | undefined {
    const match = /^([A-Z][A-Z0-9_]{2,63}):/.exec(message);
    return match?.[1];
}

/**
 * `ui.action` for a button the player pressed: returns the new op, which the caller passes to the
 * backend command as `diagOp`. `context` names the page and, for an invite, its ID (`corr`).
 */
export function action(name: string, context: { page?: string; corr?: string; [key: string]: string | number | boolean | undefined } = {}): string {
    const op = newOp();
    const { corr, ...rest } = context;
    record('ui.action', { name, ...rest }, { op, corr });
    return op;
}
export function nav(from: string, to: string, extra: Fields = {}): void { record('ui.nav', { from, to, ...extra }); }
/** An error shown inline on a page (not a toast), once per new text; `place` names where. */
export function inlineError(place: string, text: string): void {
    if (text) record('ui.toast', { text, kind: 'inline-error', place, code: errorCode(text) }, { lvl: 'warn' });
}
export function toast(text: string, kind: string): void {
    record('ui.toast', { text, kind, code: errorCode(text) }, { lvl: kind === 'error' ? 'warn' : 'info' });
}
export function state(fields: Fields, op?: string): void { record('ui.state', fields, { op }); }
export function uiError(message: string, extra: Fields = {}): void { record('ui.error', { message, ...extra }, { lvl: 'error' }); }

/** `window.onerror` and unhandled promise rejections as `ui.error` records. */
export function watchErrors(target: Pick<Window, 'addEventListener'> | undefined): void {
    if (typeof target?.addEventListener !== 'function') return;
    target.addEventListener('error', event => {
        const error = event as ErrorEvent;
        uiError(error.message || 'error', { source: 'window.onerror', file: error.filename?.split(/[\\/]/).pop(), line: error.lineno, column: error.colno });
    });
    target.addEventListener('unhandledrejection', event => {
        const reason = (event as PromiseRejectionEvent).reason;
        uiError(reason instanceof Error ? reason.message : String(reason), { source: 'unhandledrejection' });
    });
}
