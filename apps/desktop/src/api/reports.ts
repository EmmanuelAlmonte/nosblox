import { untrustedText } from './socialMapping';
import type { ReportFile, Trust } from './types';
// Capability reports, diffs and evidence (docs/design/verification-and-tips.md 2.1 to 2.7).
// A report says what code can do. It is never a verdict: no text here ranks, scores or clears a file.
// The members arrive as the CLI wrote them (serde snake_case) and are untrusted until read here:
// a member that is absent or malformed is "not available", never an empty capability list.

/**
 * Every fixed string the desktop shows for reports, diffs and evidence, in one table (VA17).
 * A test checks each one against the banned verdict words.
 */
export const reportTexts = {
    capabilities: {
        'network': 'use the network',
        'process-start': 'start other programs',
        'process-injection': "read or change another program's memory",
        'keychain-read': 'read saved passwords and keys from the macOS keychain',
        'credential-store': 'read saved Windows passwords and protected data',
        'service-control': 'install or control Windows services',
        'registry-write': 'change Windows registry settings (one way a program can start with Windows)',
        'dynamic-code': 'load more code while running',
        'native-library': 'load native libraries',
    },
    notes: {
        'loads-libraries-at-runtime': 'loads libraries while running, so the import list is not the whole picture',
        'delay-imports': 'loads some imports only when first used',
        'ordinal-imports': 'imports some functions by number, which nosblox cannot name',
        'no-imports': 'lists no imports, which does not show what it can do',
        'high-entropy-section': 'has code that looks compressed or encrypted',
        'packer-section': 'has a section name that packers use',
        'signature-block-present': 'has a signature block, which nosblox does not check',
        'managed-code-not-analysed': 'holds .NET code, which nosblox does not read yet',
        'uses-reflection': 'uses reflection, so the reference list is not the whole picture',
        'members-skipped': 'some files inside could not be read',
        'nested-too-deep': 'an archive nested too deep was not opened',
        'duplicate-member-names': 'files inside share a name and not all were read',
        'archive-appended': 'another archive is attached to this file and was read too',
        'archive-unreadable': 'an attached or nested archive could not be read',
        'truncated': 'nosblox stopped at its size limit',
    },
    /** Why a report is `partial` or `none`. */
    reasons: {
        'format-not-analysed': 'a kind of file nosblox does not read yet',
        'malformed': 'its layout is damaged or unexpected',
        'bounds': 'it is over a nosblox limit',
        'too-large': 'it is too large',
        'empty': 'it is empty',
    },
    formats: {
        'pe': 'Windows program',
        'class': 'Java class',
        'macho': 'macOS program',
        'elf': 'Linux program',
        'sevenz': '7z archive',
        'zip': 'ZIP archive',
        'unknown': 'unknown kind',
    },
    /** Why a file has no report: the text after "No capability report: ". */
    unavailable: {
        'archive-not-cached': 'the archive is not downloaded yet',
        'runtime-not-built': 'the port is not built yet',
        'file-missing': 'the file is not there',
        'hash-mismatch': 'the file does not match its recorded hash',
        'too-large': 'the file is too large to read',
        'unreadable': 'the file could not be read',
    },
    unavailableOther: 'it is not available',
    reasonOther: 'another reason',
    state: {
        canLead: 'This file can:',
        fullNone: 'None of the listed capabilities found in what nosblox read. This is not a safety result.',
        partial: (reason: string) => `Only part of this file could be read (${reason}). The list may be incomplete.`,
        noneFormat: (format: string) => `nosblox cannot read this kind of file yet (${format}). No capability list.`,
        noneOther: (reason: string) => `nosblox could not read this file (${reason}). No capability list.`,
        missing: (reason: string) => `No capability report: ${reason}.`,
        notesLead: 'Notes:',
        evidenceLead: 'Where nosblox found it',
        pending: 'Reading the files again…',
    },
    diff: {
        canNow: (capabilities: string) => `Compared with the version you approved before, this file can now: ${capabilities}.`,
        noneAdded: 'No listed capability was added since the version you approved before. This is not a safety result.',
        incomplete: 'nosblox could not read all of one version. This comparison may be incomplete.',
        notCompared: 'nosblox could not compare this file with the version you approved before.',
        noBaseline: 'No earlier approved version of this file to compare with.',
        newNotes: (notes: string) => `New notes since the version you approved before: ${notes}.`,
    },
    runtimeDownloads: 'This package says it downloads more code when it runs.',
    runtimeDownloadsLimit: 'nosblox cannot read code that is downloaded later.',
    ownWords: 'In the package’s own words:',
    downloadFirst: 'nosblox cannot say what this code can do until the files are on this PC. Download them first, then read the list before you approve.',
    downloadNotDone: 'The download did not finish. Try again.',
    downloadButton: 'Download first',
    downloading: 'Downloading…',
    panel: {
        lead: 'nosblox reads each file of this package and lists what its code can do. A list says what code can do. It is not a safety result.',
        show: 'Show capability reports',
        reading: 'Reading the files…',
        approveHeading: 'Native code to approve',
        otherHeading: 'Other files in this plan that nosblox read',
        exampleHeading: 'What these files can do',
        checksHeading: 'Checks for this plan',
        consentOff: 'The approval box turns on when what each file can do is shown above.',
    },
    evidence: {
        title: 'What nosblox checked on this PC. These are local records, not a safety result.',
        none: 'nosblox has no records for this package on this PC yet. They appear in the install plan and after you install.',
        levels: { unverified: 'Unverified', blocked: 'Blocked' },
        blockedNotice: 'A file of this build is on your own blocklist or revoked. It cannot be approved or run.',
        outcomeOther: 'Not reported',
    },
    checks: {
        'hash-pin': { name: 'Pinned hash', outcomes: {
            'mismatch': 'A file does not match its pinned hash',
            'not-checked': 'Not compared on this PC yet',
            'matches': 'Every file matches its pinned hash',
        } },
        'local-approval': { name: 'Your approval on this PC', outcomes: {
            'missing': 'Not every native file is approved',
            'present': 'You approved these exact file hashes',
            'not-needed': 'No native file to approve',
        } },
        'blocklist': { name: 'Your blocklist and revocations', outcomes: {
            'listed': 'On your own blocklist or revoked',
            'unreadable': 'Your blocklist or the curator records could not be read',
            'not-listed': 'Not on your own blocklist',
        } },
        'capability-report': { name: 'Capability report', outcomes: {
            'not-available': 'A report is missing',
            'not-analysed': 'nosblox cannot read at least one file',
            'partial': 'At least one file was read only in part',
            'ran': 'Every file was read',
        } },
        'built-from-pinned-source': { name: 'Built on this PC from the pinned commit', outcomes: {
            'recorded': 'Recorded by nosblox',
            'not-applicable': 'Does not apply',
        } },
        'antivirus': { name: 'Antivirus scan', outcomes: { 'not-run': 'Not run' } },
        'dependency-scan': { name: 'Dependency scan', outcomes: { 'not-run': 'Not run' } },
        'reproducible-build': { name: 'Independent rebuild', outcomes: { 'not-run': 'Not run', recorded: 'A signed record says a rebuild matched every pinned file' } },
        'curator-attestation': { name: 'Reviewer statement', outcomes: { 'none': 'None', recorded: 'A curator review is recorded for every pinned file of this package' } },
    },
} as const;

/** Display limits for strings that come from a file or from the CLI's closed sets. */
export const MAX_EVIDENCE_TEXT = 300;
export const MAX_ID_TEXT = 64;
export const MAX_NAME_TEXT = 300;
const MAX_CAPABILITIES = 64;
const MAX_EVIDENCE = 8;
const MAX_NOTES = 64;
const MAX_CHECKS = 32;
const MAX_UNAVAILABLE = 256;

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const isHash = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);
const strings = (value: unknown, max: number): string[] | null =>
    Array.isArray(value) && value.length <= max && value.every(item => typeof item === 'string') ? value as string[] : null;
/** A closed-set id: its fixed text when known, else the id itself, bounded and escaped. Never dropped. */
function known(table: Record<string, string>, id: string): string {
    return Object.hasOwn(table, id) ? table[id]! : untrustedText(id, MAX_ID_TEXT);
}

export type Analysis = 'full' | 'partial' | 'none';
export interface Capability { id: string; count: number; evidence: string[]; }
/** The parts of a report the desktop shows (2.1 "Report"). */
export interface CapabilityReport {
    sha256: string; format: string; analysis: Analysis; reason: string | null;
    capabilities: Capability[]; notes: string[];
}
/** Reads one report as the CLI wrote it. Anything unexpected gives null, shown as "not available". */
export function readReport(value: unknown, sha256: string): CapabilityReport | null {
    if (!isRecord(value) || value.sha256 !== sha256) return null;
    const { analysis, format, reason } = value;
    if (analysis !== 'full' && analysis !== 'partial' && analysis !== 'none') return null;
    if (typeof format !== 'string' || (reason !== null && reason !== undefined && typeof reason !== 'string')) return null;
    const notes = strings(value.notes, MAX_NOTES);
    if (!notes || !Array.isArray(value.capabilities) || value.capabilities.length > MAX_CAPABILITIES) return null;
    const capabilities: Capability[] = [];
    for (const item of value.capabilities) {
        if (!isRecord(item) || typeof item.id !== 'string' || !Number.isSafeInteger(item.count) || (item.count as number) < 0) return null;
        const evidence = strings(item.evidence, MAX_EVIDENCE);
        if (!evidence) return null;
        capabilities.push({ id: item.id, count: item.count as number, evidence });
    }
    return { sha256, format, analysis, reason: typeof reason === 'string' ? reason : null, capabilities, notes };
}

export interface CapabilityDiff { reason: string | null; added: string[]; notesAdded: string[]; }
/** Reads one diff (2.3). `removed` and `notes_removed` stay in the JSON only. */
export function readDiff(value: unknown): CapabilityDiff | null {
    if (!isRecord(value)) return null;
    const { reason } = value;
    if (reason !== null && typeof reason !== 'string') return null;
    const added = strings(value.added, MAX_CAPABILITIES);
    const notesAdded = strings(value.notes_added, MAX_NOTES);
    return added && notesAdded ? { reason, added, notesAdded } : null;
}

/** The reason code of each file that has no report, by SHA-256 and by name. */
function readUnavailable(value: unknown): { byHash: Map<string, string>; byName: Map<string, string> } {
    const byHash = new Map<string, string>();
    const byName = new Map<string, string>();
    if (Array.isArray(value) && value.length <= MAX_UNAVAILABLE) {
        for (const item of value) {
            if (!isRecord(item) || typeof item.reason !== 'string') continue;
            if (isHash(item.sha256)) byHash.set(item.sha256, item.reason);
            if (typeof item.name === 'string') byName.set(item.name, item.reason);
        }
    }
    return { byHash, byName };
}
/** Files listed as having no report (`{ name, sha256, reason }`), for a list of everything the plan covers. */
export function unavailableFiles(value: unknown): ReportFile[] {
    if (!Array.isArray(value) || value.length > MAX_UNAVAILABLE) return [];
    return value.flatMap(item => isRecord(item) && typeof item.name === 'string' && isHash(item.sha256) ? [{ name: item.name, sha256: item.sha256 }] : []);
}

export interface CapabilityView { id: string; text: string; count: number; evidence: string[]; }
export type ReportState = 'full' | 'full-none' | 'partial' | 'none' | 'missing';
/** What the window shows for one file. `lead` or `sentence` is never empty: a file is never shown blank. */
export interface ReportView {
    name: string; sha256: string; state: ReportState;
    /** "This file can:" when a capability list follows, else ''. */
    lead: string;
    capabilities: CapabilityView[];
    /** Fixed note texts: limits of the analysis, not capabilities. */
    notes: string[];
    /** The fixed state sentence of 2.5; '' only for a `full` report that has capabilities. */
    sentence: string;
    /** The fixed diff texts of 2.3, against the version approved before. */
    diff: string[];
    /**
     * No report because the archive is not on this PC yet: the CLI says so, or it sent neither a
     * report nor a reason for this file. While the plan still lists a download, the download
     * step is offered first.
     */
    needsDownload: boolean;
}

function diffTexts(diff: CapabilityDiff | null): string[] {
    const texts = reportTexts.diff;
    if (!diff) return [texts.notCompared];
    const added = diff.added.map(id => known(reportTexts.capabilities, id)).join(', ');
    const lines: string[] = [];
    if (diff.reason === null) lines.push(added ? texts.canNow(added) : texts.noneAdded);
    else if (diff.reason === 'not-fully-analysed') { if (added) lines.push(texts.canNow(added)); lines.push(texts.incomplete); }
    else if (diff.reason === 'no-baseline') lines.push(texts.noBaseline);
    // not-analysed, analyzer-changed, baseline-report-missing, lineage-unreadable, and any reason this build does not know.
    else return [texts.notCompared];
    if (diff.notesAdded.length) lines.push(texts.newNotes(diff.notesAdded.map(id => known(reportTexts.notes, id)).join('; ')));
    return lines;
}

function view(file: ReportFile, report: CapabilityReport | null, diff: CapabilityDiff | null, unavailable: string | undefined, absent: boolean): ReportView {
    const base = { name: file.name, sha256: file.sha256 };
    const texts = reportTexts.state;
    if (!report) {
        const reason = unavailable !== undefined && Object.hasOwn(reportTexts.unavailable, unavailable)
            ? reportTexts.unavailable[unavailable as keyof typeof reportTexts.unavailable] : reportTexts.unavailableOther;
        return { ...base, state: 'missing', lead: '', capabilities: [], notes: [], sentence: texts.missing(reason), diff: [], needsDownload: unavailable === 'archive-not-cached' || (unavailable === undefined && absent) };
    }
    const reason = report.reason === null ? reportTexts.reasonOther : known(reportTexts.reasons, report.reason);
    if (report.analysis === 'none') {
        // Never an empty capability list: a file nosblox could not read has no list at all.
        const sentence = report.reason === 'format-not-analysed' ? texts.noneFormat(known(reportTexts.formats, report.format)) : texts.noneOther(reason);
        return { ...base, state: 'none', lead: '', capabilities: [], notes: [], sentence, diff: diffTexts(diff), needsDownload: false };
    }
    const capabilities = report.capabilities.map(c => ({
        id: c.id, text: known(reportTexts.capabilities, c.id), count: c.count,
        evidence: c.evidence.map(entry => untrustedText(entry, MAX_EVIDENCE_TEXT)),
    }));
    const notes = report.notes.map(id => known(reportTexts.notes, id));
    const lead = capabilities.length ? texts.canLead : '';
    if (report.analysis === 'partial')
        return { ...base, state: 'partial', lead, capabilities, notes, sentence: texts.partial(reason), diff: diffTexts(diff), needsDownload: false };
    return { ...base, state: capabilities.length ? 'full' : 'full-none', lead, capabilities, notes, sentence: capabilities.length ? '' : texts.fullNone, diff: diffTexts(diff), needsDownload: false };
}

/**
 * One view per file, in order. A file whose hash is not 64 lower-case hex gets no view:
 * nothing can be bound to its exact bytes, so consent for it stays off (`consentShown`).
 */
export function reportViews(files: readonly ReportFile[], reports: unknown, diffs: unknown, unavailable?: unknown): ReportView[] {
    const reportMap = isRecord(reports) ? reports : {};
    const diffMap = isRecord(diffs) ? diffs : {};
    const missing = readUnavailable(unavailable);
    return files.filter(file => isHash(file.sha256)).map(file => {
        const sent = Object.hasOwn(reportMap, file.sha256);
        const report = sent ? readReport(reportMap[file.sha256], file.sha256) : null;
        const diff = report && Object.hasOwn(diffMap, file.sha256) ? readDiff(diffMap[file.sha256]) : null;
        return view(file, report, diff, missing.byHash.get(file.sha256) ?? missing.byName.get(file.name), !sent);
    });
}

/**
 * Whether the consent box may be ticked: every file to approve has its state on screen (a
 * capability list or one of the fixed sentences). With no file, or one file without a state, it stays off.
 */
export function consentShown(files: readonly ReportFile[], views: readonly ReportView[]): boolean {
    return files.length > 0 && files.every(file => views.some(v => v.sha256 === file.sha256 && v.name === file.name && (v.lead !== '' || v.sentence !== '')));
}

export interface EvidenceRow { id: string; name: string; outcome: string; }
export interface EvidenceView { level: 'unverified' | 'blocked'; rows: EvidenceRow[]; }
/**
 * Reads `evidence` (2.4). The only levels this slice reaches are `unverified` and `blocked`;
 * any other level text reads as `unverified`, so no member can raise a package above it.
 */
export function readEvidence(value: unknown): EvidenceView | null {
    if (!isRecord(value) || typeof value.level !== 'string' || !Array.isArray(value.checks) || value.checks.length > MAX_CHECKS) return null;
    const rows: EvidenceRow[] = [];
    for (const item of value.checks) {
        if (!isRecord(item) || typeof item.id !== 'string' || typeof item.outcome !== 'string') return null;
        const check = Object.hasOwn(reportTexts.checks, item.id) ? reportTexts.checks[item.id as keyof typeof reportTexts.checks] : null;
        rows.push({
            id: item.id, name: check ? check.name : untrustedText(item.id, MAX_ID_TEXT),
            outcome: check ? known(check.outcomes, item.outcome) : untrustedText(item.outcome, MAX_ID_TEXT),
        });
    }
    return { level: value.level === 'blocked' ? 'blocked' : 'unverified', rows };
}
/** The badge level: `Blocked` when the evidence says so, else the level the caller already has. */
export function evidenceTrust(evidence: unknown, fallback: Trust): Trust {
    return readEvidence(evidence)?.level === 'blocked' ? 'Blocked' : fallback;
}

/** Every string in a fixed-text table, with function entries called on a placeholder (for the wording test). */
export function fixedStrings(table: unknown): string[] {
    if (typeof table === 'string') return [table];
    if (typeof table === 'function') return fixedStrings((table as (value: string) => unknown)('x'));
    if (isRecord(table)) return Object.values(table).flatMap(fixedStrings);
    return [];
}
