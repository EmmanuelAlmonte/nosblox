import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, ZapInvoice, ZapMode, ZapNetwork, ZapRange, ZapReceiptState, ZapRecipient, ZapResolved, ZapSession, ZapShare, ZapTarget } from '../api/types';
import { shortNpub, untrustedText } from '../api/socialMapping';
import { EXPIRY_TICK_MS, MAX_ADDRESS_TEXT, MAX_COMMENT, MAX_DOMAIN_TEXT, MAX_NAME_TEXT, RECEIPT_POLL_MS, amountProblem, commentLimit, sats, zapErrorCode, zapErrorMessage, zapTexts } from '../api/zap';
import { Dialog } from './shared';
import { QrCode } from './QrCode';
import './zap.css';
// The tip dialog (docs/design/verification-and-tips.md 3.2, 3.10). The player pays from their own
// wallet; nosblox shows a checked invoice and never learns whether it was paid.
//   1. Open: who gets the tip and which provider it goes through. No provider is contacted.
//   2. Continue: only now does the backend ask each provider for its range and modes.
//   3. Review: every share, full npub, Lightning address, provider and the mode's disclosure.
//   4. Confirm: one invoice per recipient, in order, each only when the player asks for it.

/** What a Tip action hands to the dialog. `label` is display text that is already escaped. */
export interface ZapRequest { target: ZapTarget; label: string; }

/** A profile name is remote text; a recipient without one shows as a short npub. */
export const recipientName = (recipient: Pick<ZapRecipient, 'name' | 'npub'>): string =>
    recipient.name.trim() ? untrustedText(recipient.name, MAX_NAME_TEXT) : shortNpub(recipient.npub);
const modeOrder: readonly ZapMode[] = ['public', 'anonymous', 'private'];
const initialState = (invoice: ZapInvoice): ZapReceiptState => invoice.receiptExpected ? 'waiting' : 'no-receipt-expected';

/** "Continuing contacts <domain>. It will see your IP address." with the remote host isolated. */
function ProviderSentence({ domain }: { domain: string }) {
    return <p className="zap-provider">{zapTexts.provider.before}<bdi>{untrustedText(domain, MAX_DOMAIN_TEXT)}</bdi>{zapTexts.provider.after}</p>;
}

/** Every recipient with its full npub, Lightning address and provider; shares and ranges once known. */
function ZapRecipients({ recipients, ranges, shares }: { recipients: ZapRecipient[]; ranges?: ZapRange[]; shares?: ZapShare[] }) {
    return <div className="recipients zap-recipients">{recipients.map((recipient, index) => {
        const range = ranges?.[index];
        const share = shares?.[index];
        return <div className="recip" key={index}><div>
            <b><bdi>{recipientName(recipient)}</bdi></b>
            {recipient.role && <span className="hint"><bdi>{untrustedText(recipient.role, MAX_NAME_TEXT)}</bdi>{recipients.length > 1 && ` · weight ${recipient.weight}`}</span>}
            <span className="mono zap-key">{recipient.npub}</span>
            <span className="hint">Lightning address: <bdi>{untrustedText(recipient.address, MAX_ADDRESS_TEXT)}</bdi></span>
            <span className="hint">Provider: <bdi>{untrustedText(recipient.providerDomain, MAX_DOMAIN_TEXT)}</bdi></span>
            {range && !shares && <span className="hint">{zapTexts.range(sats(range.minSat), sats(range.maxSat))}{!range.canZap && ` ${zapTexts.noZap}`}</span>}
        </div>{share && <span className="mono">{sats(share.amountSat)} sats</span>}</div>;
    })}</div>;
}

/** The disclosure for the chosen mode (3.10). It names no package and makes no friendship claim. */
function Disclosure({ mode, recipients, shares }: { mode: ZapMode; recipients: ZapRecipient[]; shares: ZapShare[] }) {
    const texts = zapTexts.disclosure;
    if (mode === 'private') return <p className="zap-disclosure">{texts.private}</p>;
    if (mode === 'anonymous') return <div className="zap-disclosure"><p>{texts.anonymous}</p><p>{texts.anonymousReceipt}</p></div>;
    return <div className="zap-disclosure">
        {recipients.map((recipient, index) => <p key={index}>{texts.public.before}{sats(shares[index]?.amountSat ?? 0)}{texts.public.middle}<bdi>{recipientName(recipient)}</bdi>{texts.public.after}</p>)}
        <p>{texts.publicReceipt}</p>
    </div>;
}

export function ZapDialog({ api, request, onClose }: {
    api: Pick<LauncherApi, 'zap'>;
    request: ZapRequest;
    onClose: () => void;
}) {
    const [session, setSession] = useState<ZapSession | null>(null);
    /** The build's invoice network. Set together with the session: without it no session is kept. */
    const [network, setNetwork] = useState<ZapNetwork | null>(null);
    const [resolved, setResolved] = useState<ZapResolved | null>(null);
    /** Set when Continue is pressed: from then on a provider may have been contacted, also when the step is refused. */
    const [contacted, setContacted] = useState(false);
    const [amount, setAmount] = useState('500');
    const [comment, setComment] = useState('');
    const [mode, setMode] = useState<ZapMode | null>(null);
    const [checked, setChecked] = useState<{ shares: ZapShare[]; mode: ZapMode; comment: string } | null>(null);
    const shares = checked?.shares ?? null;
    const [invoices, setInvoices] = useState<ZapInvoice[]>([]);
    /** Set by the first invoice request, whatever its result: the backend fixes the review from then on (3.9). */
    const [prepareTried, setPrepareTried] = useState(false);
    const [states, setStates] = useState<Record<string, ZapReceiptState>>({});
    /** Why a split stopped after its first invoice; the rest were not created. */
    const [stopped, setStopped] = useState('');
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [note, setNote] = useState('');
    const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
    const live = useRef(true);
    const sessionId = useRef<string | null>(null);

    // Opening reads profiles from the player's relays only. Closing ends the session and its watches.
    useEffect(() => {
        // `open` belongs to this run of the effect: a session that arrives after it ended is closed, never shown.
        let current = true;
        live.current = true;
        // The build's network is asked along with the session and contacts nothing. Without a known network
        // the session is closed and an error is shown, so no invoice can follow (a lab build is never mistaken for a normal one).
        const asked = (async () => api.zap.network())();
        void Promise.allSettled([api.zap.open(request.target), asked]).then(([opened, found]) => {
            if (opened.status === 'fulfilled' && (!current || found.status === 'rejected')) void api.zap.close(opened.value.sessionId).catch(() => undefined);
            if (!current) return;
            if (opened.status === 'rejected') { setError(zapErrorMessage(opened.reason)); return; }
            if (found.status === 'rejected') { setError(zapErrorMessage(found.reason)); return; }
            sessionId.current = opened.value.sessionId;
            setNetwork(found.value);
            setSession(opened.value);
        });
        return () => {
            current = false;
            live.current = false;
            const id = sessionId.current;
            sessionId.current = null;
            if (id) void api.zap.close(id).catch(() => undefined);
        };
    // One session per dialog; the target never changes while it is open.
    }, []);

    const stateOf = (invoice: ZapInvoice): ZapReceiptState => states[invoice.zapId] ?? initialState(invoice);
    // A slow status call must not overlap another call for the same invoice, even if the split's waiting list changes.
    const checking = useRef(new Set<string>());
    const waiting = invoices.filter(invoice => stateOf(invoice) === 'waiting').map(invoice => invoice.zapId).join('|');
    useEffect(() => {
        if (!waiting) return;
        const ids = waiting.split('|');
        const check = async (zapId: string) => {
            if (checking.current.has(zapId)) return;
            checking.current.add(zapId);
            const finish = (state: ZapReceiptState) => {
                if (!live.current || state === 'waiting') return;
                setStates(old => old[zapId] && old[zapId] !== 'waiting' ? old : { ...old, [zapId]: state });
            };
            try {
                finish(await api.zap.status(zapId));
            } catch (e) {
                // A session that ended has no watch left (3.8). Other failures keep waiting.
                if (zapErrorCode(e) === 'ZAP_SESSION_EXPIRED') finish('watch-ended');
            } finally {
                checking.current.delete(zapId);
            }
        };
        const timer = setInterval(() => { for (const zapId of ids) void check(zapId); }, RECEIPT_POLL_MS);
        return () => clearInterval(timer);
    }, [waiting]);
    const showing = invoices.length > 0;
    useEffect(() => {
        if (!showing) return;
        const timer = setInterval(() => setNow(Math.floor(Date.now() / 1000)), EXPIRY_TICK_MS);
        return () => clearInterval(timer);
    }, [showing]);

    const run = async (work: () => Promise<void>) => {
        if (busy) return;
        setBusy(true); setError(''); setNote('');
        try { await work(); }
        catch (e) { if (live.current) setError(zapErrorMessage(e)); }
        finally { if (live.current) setBusy(false); }
    };
    /** Continue: the first contact with any Lightning provider. */
    const proceed = () => run(async () => {
        if (!session) return;
        setContacted(true);
        const result = await api.zap.resolve(session.sessionId);
        if (result.recipients.length !== session.recipients.length) throw new Error('recipient count changed');
        if (!live.current) return;
        setResolved(result);
        // Nothing is chosen for the player unless only one mode is offered.
        setMode(result.modes.length === 1 ? result.modes[0]! : null);
    });
    const review = () => run(async () => {
        if (!session || !mode) return;
        const submitted = { sessionId: session.sessionId, totalSat: Number(amount), comment, mode };
        const result = await api.zap.review(submitted);
        if (result.shares.length !== session.recipients.length) throw new Error('share count changed');
        if (live.current) setChecked({ shares: result.shares, mode: submitted.mode, comment: submitted.comment });
    });
    /** One invoice for the next recipient in order. A later failure stops the split where it is. */
    const prepare = async () => {
        if (busy || !session || !shares || !network) return;
        const index = invoices.length;
        setBusy(true); setError(''); setNote(''); setPrepareTried(true);
        try {
            const invoice = await api.zap.prepare(session.sessionId, index);
            if (live.current) setInvoices(old => [...old, invoice]);
        }
        catch (e) {
            if (live.current) { if (index > 0) setStopped(zapErrorMessage(e)); else setError(zapErrorMessage(e)); }
        }
        finally { if (live.current) setBusy(false); }
    };
    const openWallet = (zapId: string) => run(async () => {
        await api.zap.openWallet(zapId);
        if (live.current) setNote(zapTexts.invoice.walletAsked);
    });
    const copy = async (text: string) => {
        setError('');
        try { await navigator.clipboard.writeText(text); setNote(zapTexts.invoice.copied); }
        catch { setNote(zapTexts.invoice.copyFailed); }
    };

    const title = request.target.kind === 'contact' ? `Tip ${request.label}` : `Tip ${request.label}’s creators`;
    const recipients = session?.recipients ?? [];
    const ranges = resolved?.recipients ?? [];
    const limit = mode ? commentLimit(mode, ranges) : MAX_COMMENT;
    /** A mode that takes no comment drops the one typed so far, so the box is only ever turned off empty. */
    const chooseMode = (next: ZapMode) => {
        setMode(next);
        if (commentLimit(next, ranges) === 0) setComment('');
    };
    const validation = resolved ? amountProblem(amount, ranges) : '';
    const commentTooLong = [...comment].length > limit;
    const current = invoices.at(-1);
    const currentState = current ? stateOf(current) : null;
    const expired = !!current && (now >= current.expiresAt || currentState === 'invoice-expired');
    const domains = [...new Set(recipients.map(recipient => recipient.providerDomain))];
    const callbacks = [...new Set(ranges.map((range, index) => range.callbackDomain !== recipients[index]?.providerDomain ? range.callbackDomain : '').filter(Boolean))];
    const count = recipients.length;
    /** A regtest lab build: the invoice is test money. Its own fixed lines stand in for the wallet lines, and no wallet app is asked to open it. */
    const lab = network === 'regtest';

    return <Dialog title={title} onClose={onClose}>
        {!session && !error && <div className="state-box" role="status"><span className="loading-dot"/>Looking up who gets this tip…</div>}
        {!session && <div className="actions"><button className="btn" onClick={onClose}>{error ? 'Close' : 'Cancel'}</button></div>}

        {session && !resolved && <>
            <p>{contacted ? zapTexts.providersCheck : zapTexts.providersLead}</p>
            <ZapRecipients recipients={recipients}/>
            {domains.map(domain => <ProviderSentence key={domain} domain={domain}/>)}
            <div className="actions"><button className="btn btn-zap-solid" disabled={busy} onClick={() => void proceed()}>{busy ? 'Contacting…' : 'Continue'}</button><button className="btn" onClick={onClose}>Cancel</button></div>
        </>}

        {session && resolved && !shares && <>
            <ZapRecipients recipients={recipients} ranges={ranges}/>
            <fieldset disabled={busy}><legend>{count > 1 ? 'Total in sats, split by weight' : 'Amount in sats'}</legend>
                <div className="amounts">{[100, 500, 1000, 5000].map(n => <button key={n} aria-pressed={amount === String(n)} onClick={() => setAmount(String(n))}>{sats(n)}</button>)}</div>
                <label className="field">Custom amount<input inputMode="numeric" value={amount} onChange={e => setAmount(e.target.value)} aria-invalid={!!validation} aria-describedby="zap-amount-error"/></label>
                <span id="zap-amount-error" className="error-text">{validation}</span>
            </fieldset>
            <label className="field">Comment <span className="hint">Optional · {limit} characters</span><textarea value={comment} maxLength={MAX_COMMENT} rows={2} disabled={busy || limit === 0} aria-invalid={commentTooLong} onChange={e => setComment(e.target.value)}/></label>
            {mode === 'private' && limit === 0 && <p className="hint">{zapTexts.commentOff}</p>}
            {mode === 'private' && limit > 0 && limit < MAX_COMMENT && <p className="hint">{zapTexts.commentLimit(String(limit))}</p>}
            {commentTooLong && <p className="error-text">{zapTexts.errors.ZAP_COMMENT_TOO_LONG}</p>}
            <fieldset disabled={busy}><legend>How it is recorded</legend>
                <div className="seg">{modeOrder.map(m => <button key={m} disabled={!resolved.modes.includes(m)} aria-pressed={mode === m} onClick={() => chooseMode(m)}>{zapTexts.modes[m].label}<span>{zapTexts.modes[m].hint}</span></button>)}</div>
            </fieldset>
            {resolved.modes.length < modeOrder.length && <p className="hint">{zapTexts.modeOff}</p>}
            <div className="actions"><button className="btn btn-zap-solid" disabled={busy || !!validation || commentTooLong || !mode} onClick={() => void review()}>{busy ? 'Checking…' : 'Review tip'}</button><button className="btn" onClick={onClose}>Cancel</button></div>
        </>}

        {session && resolved && checked && !current && <>
            <h3>Check this tip</h3>
            <ZapRecipients recipients={recipients} ranges={ranges} shares={checked.shares}/>
            <div className="confirm-box">
                <div>Total: <b>{sats(checked.shares.reduce((sum, share) => sum + share.amountSat, 0))} sats</b>{count > 1 && ` to ${count} recipients, one invoice each`}</div>
                <div>Recorded as: {zapTexts.modes[checked.mode].label}</div>
                <div>Comment: {checked.comment ? <bdi>{checked.comment}</bdi> : 'No comment'}</div>
                <Disclosure mode={checked.mode} recipients={recipients} shares={checked.shares}/>
                {callbacks.map(domain => <ProviderSentence key={domain} domain={domain}/>)}
            </div>
            <div className="actions"><button className="btn btn-zap-solid" disabled={busy} onClick={() => void prepare()}>{busy ? 'Getting the invoice…' : 'Confirm and get invoice'}</button>
                {/* Back changes the review, which the backend refuses after the first invoice request. Confirm asks again. */}
                {prepareTried ? <button className="btn" onClick={onClose}>Cancel</button> : <button className="btn" disabled={busy} onClick={() => { setChecked(null); setError(''); }}>Back</button>}
            </div>
        </>}

        {session && shares && current && currentState && <>
            {current.example && <h3>{zapTexts.example}</h3>}
            {count > 1 && <h3>{zapTexts.invoice.heading(String(invoices.length), String(count))}</h3>}
            <p><b><bdi>{recipientName(recipients[invoices.length - 1]!)}</bdi> · {sats(current.amountSat)} sats</b></p>
            {/* Expiry only controls invoice availability. A reported receipt is
                the final display state, not a claim that the wallet settled it. */}
            {currentState === 'receipt-seen' ? null : expired ? <p className="notice">{zapTexts.invoice.expired}</p> : <>
                <div className="qr-wrap zap-pay">
                    {current.qr ? <QrCode matrix={current.qr} label={current.example ? zapTexts.example : zapTexts.invoice.qrLabel} example={current.example === true}/> : <p className="notice">{lab ? zapTexts.lab.noQr : zapTexts.invoice.noQr}</p>}
                    <div><p>{lab ? zapTexts.lab.invoice : zapTexts.invoice.how}</p>
                        <div className="actions">{!lab && <button className="btn" disabled={busy} onClick={() => void openWallet(current.zapId)}>Open in wallet</button>}<button className="btn" onClick={() => void copy(current.invoice)}>Copy invoice</button></div>
                        {note && <p className="hint" role="status">{note}</p>}
                    </div>
                </div>
                <label className="field">Invoice<textarea className="mono zap-invoice" readOnly rows={3} spellCheck={false} value={current.invoice} onFocus={event => event.target.select()}/></label>
            </>}
            <p className="zap-receipt" role="status">{zapTexts.receipt[currentState]}</p>
            {count > 1 && <>
                <ul className="list zap-split">{recipients.map((recipient, index) => {
                    const shown = invoices[index];
                    return <li key={index}><bdi>{recipientName(recipient)}</bdi> · {sats(shares[index]?.amountSat ?? 0)} sats · {shown ? zapTexts.receipt[stateOf(shown)] : zapTexts.split.notCreated}</li>;
                })}</ul>
                <p>{stopped ? zapTexts.split.stopped(String(invoices.length), String(count)) : zapTexts.split.shown(String(invoices.length), String(count))}</p>
                {stopped && <p className="error-text" role="alert">{stopped}</p>}
            </>}
            <div className="actions">
                {invoices.length < count && !stopped && <button className="btn btn-zap-solid" disabled={busy} onClick={() => void prepare()}>{busy ? 'Getting the invoice…' : zapTexts.split.next}</button>}
                <button className="btn" onClick={onClose}>Close</button>
            </div>
        </>}
        {error && <p className="error-text" role="alert">{error}</p>}
    </Dialog>;
}
