import type { Contact, LauncherApi, ZapHistoryEntry } from '../api/types';
import { contactName, untrustedText } from '../api/socialMapping';
import { socialErrorCode } from '../api/socialErrors';
import { MAX_DOMAIN_TEXT, sats, zapErrorCode, zapErrorMessage, zapTexts } from '../api/zap';
import { Status, useLoad } from './shared';
import './zap.css';
// The local list of invoices nosblox showed (docs/design/verification-and-tips.md 3.8, 3.10).
// nosblox never learns whether an invoice was paid, so no row words a payment result.

/** A friend's name when the key is on the friends list, else the start and end of the key. */
export function historyRecipient(entry: Pick<ZapHistoryEntry, 'recipient'>, contacts: readonly Contact[]): string {
    const contact = contacts.find(candidate => candidate.pubkey === entry.recipient);
    return contact ? contactName(contact) : `${entry.recipient.slice(0, 8)}…${entry.recipient.slice(-4)}`;
}
export const historyTime = (seconds: number): string =>
    new Date(seconds * 1000).toLocaleString('en-US', { dateStyle: 'medium', timeStyle: 'short' });

export function ZapHistoryRows({ entries, contacts }: { entries: readonly ZapHistoryEntry[]; contacts: readonly Contact[] }) {
    if (entries.length === 0) return <p>{zapTexts.history.empty}</p>;
    // Newest first.
    return <ul>{[...entries].reverse().map((entry, index) => <li key={`${entry.time}-${entry.paymentHash}-${index}`}>
        <b>{sats(entry.amountSat)} sats</b> to <bdi>{historyRecipient(entry, contacts)}</bdi> · {zapTexts.modes[entry.mode].label} · <bdi>{untrustedText(entry.providerDomain, MAX_DOMAIN_TEXT)}</bdi> · {historyTime(entry.time)}
        {entry.state === 'receipt-seen' && ` · ${zapTexts.history.receipt}`}
    </li>)}</ul>;
}

export function ZapHistory({ api, revision }: { api: Pick<LauncherApi, 'zap' | 'getSocial'>; revision: number }) {
    const [load, retry] = useLoad(async () => {
        try { return { entries: await api.zap.history(), contacts: (await api.getSocial())?.contacts ?? [] }; }
        catch (e) {
            // The history belongs to an identity; without one there is nothing to list.
            if (socialErrorCode(e) === 'IDENTITY_MISSING') return { entries: [], contacts: [] };
            // A code this build knows keeps its fixed text; anything else gets the list's own sentence, never the raw error.
            throw new Error(zapErrorCode(e) || socialErrorCode(e) ? zapErrorMessage(e) : zapTexts.history.unavailable);
        }
    }, revision);
    return <div className="panel zap-history"><h2>{zapTexts.history.title}</h2><p className="hint">{zapTexts.history.lead}</p>
        <Status state={load} retry={retry}/>
        {load.status === 'ready' && <ZapHistoryRows entries={load.data.entries} contacts={load.data.contacts}/>}
    </div>;
}
