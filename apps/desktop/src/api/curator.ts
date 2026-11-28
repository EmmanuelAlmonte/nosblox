import { untrustedText } from './socialMapping';
import type { ReviewRecord, RevocationRecord, ReportRecord, ProvenanceRecord, RebuildRecord } from '../components/checks/checkFacts';
export type CuratorRecord = ReviewRecord | RevocationRecord | ReportRecord | ProvenanceRecord | RebuildRecord;
export interface CatalogRecords { records: CuratorRecord[]; unreadable: boolean; }
const obj = (v: unknown): Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v) ? v as Record<string, unknown> : {};
const text = (v: unknown, max = 300): string | null => typeof v === 'string' && v.length > 0 && v.length <= 4096 ? untrustedText(v, max) : null;
const date = (v: unknown): v is string => typeof v === 'string' && /^\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/.test(v);
const hash = (v: unknown): v is string => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);
/** Closed, bounded projection. A malformed revocation retains its blocking meaning. */
export function readCatalogRecords(value: unknown, known: ReadonlySet<string>): CatalogRecords {
    const root = obj(value);
    if (new TextEncoder().encode(JSON.stringify(value) ?? '').length > 256 * 1024) throw new Error('CATALOG_RECORDS_BOUND');
    const records: CuratorRecord[] = [];
    const artifacts = obj(root.current_pin).artifacts;
    for (const a of (Array.isArray(artifacts) ? artifacts : []).slice(0, 32)) {
        const artifact = obj(a); if (!hash(artifact.sha256) || !known.has(artifact.sha256)) continue;
        const sha256 = artifact.sha256;
        const groups = obj(artifact.records);
        for (const field of ['reviews', 'revocations', 'reports', 'provenance', 'rebuilds'] as const) {
            const raw = groups[field];
            const list = Array.isArray(raw) ? raw.slice(0, 8) : [];
            if (field === 'revocations' && raw !== undefined && !Array.isArray(raw)) records.push({ kind: 'revocation', sha256, reason: '', date: '', unprojectable: true });
            for (const v of list) {
                const r = obj(v); const curator = text(r.curator, 64); const on = date(r.on) ? r.on : null;
                if (field === 'revocations') {
                    const reason = text(r.reason);
                    records.push({ kind: 'revocation', sha256, reason: reason ?? '', date: on ?? '', unprojectable: !curator || !on || !reason });
                } else if (curator && on) {
                    if (field === 'reviews') records.push({ kind: 'review', sha256, curator, date: on, read: Array.isArray(r.read) ? r.read.filter((s): s is string => typeof s === 'string').slice(0, 7) : [] });
                    if (field === 'reports' && (r.type === 'malware' || r.type === 'other') && typeof r.text === 'string') records.push({ kind: 'report', sha256, curator, date: on, reportType: r.type, text: untrustedText(r.text, 300) });
                    const repo = text(r.repo); const commit = typeof r.commit === 'string' && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(r.commit) ? r.commit : null;
                    if (repo && commit) {
                        const workflow = text(r.workflow, 256);
                        if (field === 'provenance' && workflow) records.push({ kind: 'provenance', sha256, curator, date: on, repo, commit, workflow });
                        if (field === 'rebuilds') records.push({ kind: 'rebuilt', sha256, curator, date: on, repo, commit });
                    }
                }
            }
        }
    }
    return { records, unreadable: obj(root.records_state).imported === 'unreadable' };
}
