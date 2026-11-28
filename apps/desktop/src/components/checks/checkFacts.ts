import { reportViews, type ReportView } from '../../api/reports';
import { untrustedText } from '../../api/socialMapping';
import type { InstallPlan, LauncherPackage, PortStatus } from '../../api/types';
// The badge set of docs/design/hub-redesign.md 4.4: each badge names a check, never a conclusion.
// Facts come only from data the window already has. A fact with no data is "not recorded";
// nothing here fills a source, a date, a reviewer or a reason the data does not carry.

/** The sentence every checks panel shows once (4.4). It is the only fixed string allowed the word "safe". */
export const HONESTY_LINE = 'These checks show where a file came from and what it can do. They are not a promise that it is safe.';

/**
 * Every fixed string of the badges, the checks panel and the "How checks work" page, in one table.
 * A test checks each one against the verdict words of VA17; `honesty` is the one named exclusion.
 */
export const checkTexts = {
    honesty: HONESTY_LINE,
    panelTitle: 'What nosblox checked',
    chipsLabel: 'Checks for this package',
    howButton: 'How checks work',
    detailsSummary: 'Details',
    notRecorded: 'Not recorded',
    detail: {
        sha256: 'SHA-256',
        source: 'Recorded from',
        checkedOn: 'Recorded on',
        repository: 'Repository',
        notices: 'Notices',
        commit: 'Commit',
        /** HX16: the CLI's own sentences about the pinned commit's and tag's signatures. */
        signature: 'Signature',
    },
    hash: {
        matches: { label: 'Hash pinned', description: 'Every file nosblox compared matches the SHA-256 recorded for it.' },
        notChecked: { label: 'Hash pinned · not compared yet', description: 'A SHA-256 is recorded for this package. nosblox has not compared the file on this PC yet.' },
        mismatch: { label: 'Hash does not match', description: 'A file does not match the SHA-256 recorded for it.' },
        none: { label: 'Hash pin not recorded', description: 'nosblox has no recorded SHA-256 for this package here.' },
        componentMatches: (name: string) => `${name}: matches its pinned hash on this PC`,
        componentMissing: (name: string) => `${name}: no file matching its pin on this PC yet`,
    },
    source: {
        label: 'Official source',
        description: (url: string) => `The pin was recorded from the project's own release page: ${url}`,
    },
    licence: {
        label: (licence: string) => `Licence: ${licence}`,
        description: "The licence named in the package's manifest.",
        none: { label: 'Licence not recorded', description: "The package's manifest names no licence." },
    },
    build: {
        label: 'Built from pinned commit',
        description: 'nosblox built these files on this PC from the pinned commit. This says how they were built, not what the code does.',
    },
    capabilities: {
        label: (parts: string) => `Capabilities: ${parts}`,
        separator: ' · ',
        noneFound: 'Capabilities: none of the listed ones',
        notRead: { label: 'Capabilities: not read yet', description: 'nosblox has not read the files of this package yet.' },
        description: 'What the code of this package can do, as nosblox read it. A neutral list, not a judgement.',
        incomplete: 'nosblox could not read every file, so this list may be incomplete.',
        notReadYet: 'nosblox has not read the files yet, so this is only what the package says about itself.',
        noneFoundDescription: 'None of the listed capabilities found in what nosblox read. This is not a safety result.',
        parts: {
            'network': 'network',
            'process-start': 'runs programs',
            'process-injection': "changes other programs' memory",
            'credential-store': 'reads saved passwords',
            'service-control': 'controls Windows services',
            'registry-write': 'changes the registry',
            'dynamic-code': 'loads code while running',
            'native-library': 'loads native libraries',
        },
        runtimeDownloads: 'downloads at run time',
    },
    approval: {
        present: { label: 'You approved this version', description: 'You approved these exact file hashes on this PC. A new version needs your approval again. Approval is your consent, not a safety check.' },
        missing: { label: 'Needs your approval', description: 'nosblox will not run this native code until you approve these exact file hashes.' },
        notNeeded: { label: 'No native file to approve', description: 'This package has no native file that needs your approval.' },
    },
    blocklist: {
        listed: { label: 'On your own blocklist or revoked', description: 'A file of this package is on your own blocklist or revoked. It blocks install and launch; uninstall still works.' },
        notListed: { label: 'Not on your blocklist', description: 'nosblox checks your own blocklist before install, before replay and before every launch.' },
        unreadable: { label: 'Blocklist could not be read', description: 'Your blocklist or the curator records could not be read, so nosblox could not check it.' },
        none: { label: 'Blocklist not checked yet', description: 'nosblox has no blocklist record for this package on this PC yet.' },
    },
    review: {
        reviewed: (curator: string, date: string) => `Reviewed by ${curator}, ${date}`,
        reviewedDescription: 'A person looked at this exact file and recorded what they read. An opinion, not a guarantee.',
        none: { label: 'Not reviewed', description: 'No person has reviewed this exact file yet.' },
    },
    records: {
        type: 'Type', observation: 'Observation', readLabel: 'Read',
        unreadable: 'Curator records on this PC could not be read.',
        read: { 'upstream-identity': 'Upstream identity', 'maintainer-signals': 'Maintainer signals', 'install-scripts': 'Install scripts', 'build-scripts': 'Build scripts', 'capability-report': 'Capability report', 'diff-since-last-review': 'Diff since last review', licence: 'Licence' },
    },
    report: { label: (curator: string, date: string) => `Reported by ${curator}, ${date}`, description: 'A dated observation about this exact file. It does not block install; a revocation does.' },
    provenance: { label: 'Build provenance', description: (signer = 'Not recorded', workflow = 'Not recorded', repo = 'Not recorded', commit = 'Not recorded') => `${signer} signed a record that says ${workflow} in ${repo} built this file at ${commit}. It says how it was built, not whether it is harmless.` },
    rebuilt: { label: 'Rebuilt and matched', description: (signer = 'Not recorded', date = 'Not recorded', commit = 'Not recorded') => `${signer} signed a record on ${date} that says they rebuilt ${commit} and got identical bytes. It says the bytes match that source, not what the code does.` },
    revoked: {
        label: (reason: string) => `Revoked: ${reason}`,
        unprojectable: 'Revoked (details could not be shown)',
        description: 'Blocks install and launch; uninstall still works.',
    },
    how: {
        title: 'How checks work',
        back: 'Back',
        intro: 'Before you install or play something, nosblox checks a few facts about its files. Each badge names one check and what it found. You decide what to do with them.',
        checksTitle: 'The checks',
        whatShows: 'What it shows',
        whatNot: 'What it does not show',
        checks: [
            { name: 'Revoked', shows: 'A curator withdrew this exact file. Install and launch are blocked; uninstall and restore stay available.', not: 'An expiry or later record never lifts a revocation.' },
            { name: 'Reported by', shows: 'A curator recorded a dated observation about this exact file.', not: 'A verdict. A report does not block install.' },
            { name: 'Build provenance', shows: 'A signer recorded the repository, commit and workflow that built this file.', not: 'nosblox checking an upstream attestation itself.' },
            { name: 'Rebuilt and matched', shows: 'A signer recorded a rebuild with identical bytes.', not: 'What the code does, or a rebuild by nosblox.' },
            { name: 'Hash pinned', shows: 'The file on your PC is the exact file recorded from its official page. Its SHA-256, a fingerprint of every byte, matches the recorded one.', not: 'What the file does. A file can match its fingerprint and still do things you do not want.' },
            { name: 'Official source', shows: "The file's fingerprint was recorded from the project's own release page, not from a mirror or a re-upload.", not: 'Who wrote the code or what it does.' },
            { name: 'Licence', shows: "The licence the package's manifest names, and where its source code lives.", not: 'Whether the licence fits what you want to do with it.' },
            { name: 'Built from pinned commit', shows: 'For ports that nosblox builds on your PC: the files were built from the exact commit recorded for them.', not: 'What that code does.' },
            { name: 'Capabilities', shows: 'What the code can do, read from the files: use the network, run other programs, load more code, and more. The list is neutral.', not: 'Code that is downloaded later. A package that downloads at run time says so, and nosblox cannot read what comes later.' },
            { name: 'Your approval', shows: 'You approved these exact file hashes on this PC. nosblox never runs native code you have not approved.', not: 'Anything about the code itself. Approval is your consent.' },
            { name: 'Reviewed by', shows: 'A person read the scripts and capability report for this exact file, on the date shown. Until that happens the badge says Not reviewed.', not: 'A guarantee. A review is one person’s opinion.' },
        ],
        verdictTitle: 'Why nosblox never gives a verdict',
        verdict: [
            'No check, signature, scan or review proves that code will do no harm. A file can come from the right place, match its fingerprint and still do things you do not want.',
            'So nosblox names each check and what it found. It never sums them up as a promise about the file. The decision stays yours.',
        ],
        versionTitle: 'Every new version needs your approval again',
        version: 'Your approval belongs to the exact file hashes you saw. When a package updates, its files change and so do their hashes. nosblox asks again and shows what each new file can do, and what it can do now that the version you approved before could not.',
        blocklistTitle: 'What your blocklist does',
        blocklist: [
            'Your blocklist is a list of file hashes on this PC. nosblox checks it before install, before replay and before every launch, even for a version you approved before.',
            'A listed file cannot be approved, installed or launched. Uninstall still works, so you can always put your game folder back the way it was.',
            'A revoked file works the same way, with the reason shown on its badge.',
        ],
        notRunTitle: 'What nosblox does not do',
        notRun: 'nosblox does not run outside scanning tools, does not rebuild other projects to compare them, and does not look files up online. A check it did not run is shown as not run, never as a result.',
    },
} as const;

/** Every string in a fixed-text table, arrays included, with function entries called on a placeholder (for the VA17 word test). */
export function checkStrings(table: unknown): string[] {
    if (typeof table === 'string') return [table];
    if (typeof table === 'function') return checkStrings((table as (...values: string[]) => unknown)('x', 'x', 'x', 'x'));
    if (Array.isArray(table)) return table.flatMap(checkStrings);
    if (typeof table === 'object' && table !== null) return Object.values(table).flatMap(checkStrings);
    return [];
}

export type CheckKind = 'hash' | 'source' | 'licence' | 'build' | 'capabilities' | 'approval' | 'blocklist' | 'review' | 'revoked' | 'report' | 'provenance' | 'rebuilt';
/** `recorded`: a fact with data; `missing`: no data ("not recorded"); `notice`: needs you; `danger`: blocks use. No tone is a verdict. */
export type CheckTone = 'recorded' | 'missing' | 'notice' | 'danger';
export interface CheckDetail { label: string; value: string; code: boolean; }
export interface CheckFact {
    kind: CheckKind;
    tone: CheckTone;
    /** Badge text (4.4). */
    label: string;
    /** Plain description, shown in the panel and read out for each chip. */
    description: string;
    /** Exact values behind the badge (hash, source, date); a missing one reads "Not recorded". */
    details: CheckDetail[];
    /** The fact blocks install and launch (blocklist or revocation). Uninstall still works. */
    blocks: boolean;
}
/** A dated curator review of one exact file (4.2). No data source provides one yet. */
export interface ReviewRecord { kind: 'review'; sha256: string; curator: string; date: string; read?: string[]; }
/** A revocation: a record with a reason that blocks install and launch (4.2). No data source provides one yet. */
export interface RevocationRecord { kind: 'revocation'; sha256: string; reason: string; date: string; unprojectable?: boolean; }
/** The release-host check of 4.1 item 2. No data source provides it yet; the badge appears only when given. */
export interface OfficialSourceRecord { url: string; checkedOn: string | null; }
export interface ReportRecord { kind: 'report'; sha256: string; curator: string; date: string; reportType: 'malware' | 'other'; text: string; }
export interface ProvenanceRecord { kind: 'provenance'; sha256: string; curator: string; date: string; repo: string; commit: string; workflow: string; }
export interface RebuildRecord { kind: 'rebuilt'; sha256: string; curator: string; date: string; repo: string; commit: string; }
export interface CheckInput {
    pkg: Pick<LauncherPackage, 'kind' | 'sha256' | 'licence' | 'repo' | 'runtimeDownloads' | 'evidence' | 'trust' | 'trustApprovalPending' | 'components'>;
    /** The install plan, once read: download pins (hash and source URL) and capability reports. */
    plan?: InstallPlan | null;
    /** A port's status: built outputs, their approval, reports and evidence. */
    port?: PortStatus | null;
    officialSource?: OfficialSourceRecord | null;
    records?: readonly (ReviewRecord | RevocationRecord | ReportRecord | ProvenanceRecord | RebuildRecord)[];
    recordsUnreadable?: boolean;
    recordsKnownHashes?: readonly string[];
}

const MAX_TEXT = 300;
const MAX_SHORT = 64;
const MAX_CHECKS = 32;
const isHash = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);
const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

/** Raw outcome codes of the CLI's evidence (verification-and-tips.md 2.4), bounded; anything malformed gives none. */
export function evidenceOutcomes(evidence: unknown): { level: 'blocked' | 'unverified'; outcomes: Map<string, string> } | null {
    if (!isRecord(evidence) || typeof evidence.level !== 'string' || !Array.isArray(evidence.checks) || evidence.checks.length > MAX_CHECKS) return null;
    const outcomes = new Map<string, string>();
    for (const item of evidence.checks) {
        if (!isRecord(item) || typeof item.id !== 'string' || typeof item.outcome !== 'string') return null;
        if (!outcomes.has(item.id)) outcomes.set(item.id, item.outcome);
    }
    return { level: evidence.level === 'blocked' ? 'blocked' : 'unverified', outcomes };
}

/** The port's source signature sentences (HX16), bounded; anything that is not a short string is dropped. */
export function sourceSignatureLines(port: { runtime: { sourceSignature?: unknown } } | null | undefined): string[] {
    const lines = port?.runtime.sourceSignature;
    // Like the backend: a list longer than two, or a non-list, gives none.
    if (!Array.isArray(lines) || lines.length > 2) return [];
    return lines.slice(0, 2).filter((line): line is string => typeof line === 'string' && line.length > 0).map(line => untrustedText(line, MAX_TEXT));
}
const detail = (label: string, value: string | null | undefined, code = false): CheckDetail =>
    value ? { label, value, code } : { label, value: checkTexts.notRecorded, code: false };

function hashFact(input: CheckInput, outcome: string | undefined): CheckFact {
    const texts = checkTexts.hash;
    const pins = new Map<string, string | null>();
    if (isHash(input.pkg.sha256)) pins.set(input.pkg.sha256, null);
    for (const download of input.plan?.downloads ?? []) {
        if (isHash(download.sha256)) pins.set(download.sha256, typeof download.source_url === 'string' && download.source_url ? untrustedText(download.source_url, MAX_TEXT) : pins.get(download.sha256) ?? null);
    }
    const details: CheckDetail[] = [];
    for (const [sha256, source] of [...pins].slice(0, 8)) details.push(detail(checkTexts.detail.sha256, sha256, true), detail(checkTexts.detail.source, source, true));
    if (pins.size > 0) details.push(detail(checkTexts.detail.checkedOn, null));
    for (const component of input.pkg.components.slice(0, 16)) {
        const name = untrustedText(component.name ?? component.title, MAX_SHORT);
        details.push({ label: name, value: component.verified ? texts.componentMatches(name) : texts.componentMissing(name), code: false });
    }
    const known = pins.size > 0 || input.pkg.components.length > 0 || (input.port?.runtime.outputs.length ?? 0) > 0;
    const make = (tone: CheckTone, text: { label: string; description: string }): CheckFact => ({ kind: 'hash', tone, ...text, details, blocks: false });
    if (outcome === 'mismatch') return make('danger', texts.mismatch);
    if (outcome === 'matches') return make('recorded', texts.matches);
    return known ? make('missing', texts.notChecked) : make('missing', texts.none);
}

function capabilityViews(input: CheckInput): ReportView[] | null {
    if (input.port && input.port.runtime.outputs.length > 0) {
        const runtime = input.port.runtime;
        return reportViews(runtime.outputs.map(o => ({ name: o.path, sha256: o.sha256 })), runtime.reports, runtime.diffs, runtime.unavailable);
    }
    if (input.plan && (input.plan.reportFiles?.length ?? 0) > 0)
        return reportViews(input.plan.reportFiles ?? [], input.plan.capabilityReports, input.plan.capabilityDiffs, input.plan.capabilityUnavailable);
    return null;
}

function capabilitiesFact(input: CheckInput): CheckFact {
    const texts = checkTexts.capabilities;
    const views = capabilityViews(input);
    const parts: string[] = [];
    for (const view of views ?? []) for (const capability of view.capabilities) {
        const part = Object.hasOwn(texts.parts, capability.id) ? texts.parts[capability.id as keyof typeof texts.parts] : untrustedText(capability.id, MAX_SHORT);
        if (!parts.includes(part)) parts.push(part);
    }
    if (input.pkg.runtimeDownloads) parts.push(texts.runtimeDownloads);
    const base = { kind: 'capabilities' as const, details: [], blocks: false };
    if (!views) {
        if (!input.pkg.runtimeDownloads) return { ...base, tone: 'missing', ...texts.notRead };
        return { ...base, tone: 'recorded', label: texts.label(parts.join(texts.separator)), description: `${texts.description} ${texts.notReadYet}` };
    }
    const complete = views.length > 0 && views.every(view => view.state === 'full' || view.state === 'full-none');
    if (parts.length === 0) {
        return complete ? { ...base, tone: 'recorded', label: texts.noneFound, description: texts.noneFoundDescription }
            : { ...base, tone: 'missing', label: texts.notRead.label, description: texts.incomplete };
    }
    return { ...base, tone: 'recorded', label: texts.label(parts.join(texts.separator)), description: complete ? texts.description : `${texts.description} ${texts.incomplete}` };
}

function approvalFact(input: CheckInput, outcome: string | undefined): CheckFact | null {
    const texts = checkTexts.approval;
    const make = (tone: CheckTone, text: { label: string; description: string }): CheckFact => ({ kind: 'approval', tone, ...text, details: [], blocks: false });
    if (input.port) {
        // The port card's own approval flag is fixed; only port-status says whether the built files are approved.
        if (!input.port.runtime.built || input.port.runtime.outputs.length === 0) return null;
        return input.port.runtime.approved ? make('recorded', texts.present) : make('notice', texts.missing);
    }
    if (outcome === 'present') return make('recorded', texts.present);
    if (outcome === 'missing') return make('notice', texts.missing);
    if (outcome === 'not-needed') return make('recorded', texts.notNeeded);
    // Without evidence the flag can only say approval is still needed; it never claims an approval.
    if (input.pkg.kind === 'passthrough' && outcome === undefined && input.pkg.trustApprovalPending) return make('notice', texts.missing);
    return null;
}

function blocklistFact(input: CheckInput, outcome: string | undefined, level: 'blocked' | 'unverified' | null): CheckFact {
    const texts = checkTexts.blocklist;
    const make = (tone: CheckTone, text: { label: string; description: string }, blocks = false): CheckFact => ({ kind: 'blocklist', tone, ...text, details: [], blocks });
    // Fails closed: any source that says blocked shows the block.
    if (outcome === 'listed' || level === 'blocked' || input.pkg.trust === 'Blocked') return make('danger', texts.listed, true);
    if (outcome === 'not-listed') return make('recorded', texts.notListed);
    if (outcome === 'unreadable') return make('notice', texts.unreadable);
    return make('missing', texts.none);
}

/** The hashes a review or revocation may name: the package pin, the plan's downloads and the port's outputs. */
function knownHashes(input: CheckInput): Set<string> {
    const hashes = new Set<string>((input.recordsKnownHashes ?? []).filter(isHash));
    if (isHash(input.pkg.sha256)) hashes.add(input.pkg.sha256);
    for (const download of input.plan?.downloads ?? []) if (isHash(download.sha256)) hashes.add(download.sha256);
    for (const output of input.port?.runtime.outputs ?? []) if (isHash(output.sha256)) hashes.add(output.sha256);
    return hashes;
}

/**
 * The ordered check facts for one package: facts that block use first, then the 4.4 order.
 * Nothing is invented: a check without data is omitted or shown as not recorded.
 */
export function deriveCheckFacts(input: CheckInput): CheckFact[] {
    const evidence = evidenceOutcomes(input.port?.evidence ?? input.pkg.evidence);
    const outcome = (id: string) => evidence?.outcomes.get(id);
    const hashes = knownHashes(input);
    const records = (input.records ?? []).filter(record => isHash(record.sha256) && hashes.has(record.sha256));
    const facts: CheckFact[] = [];

    for (const record of records) if (record.kind === 'revocation') facts.push({
        kind: 'revoked', tone: 'danger', label: record.unprojectable ? checkTexts.revoked.unprojectable : checkTexts.revoked.label(untrustedText(record.reason, MAX_SHORT)), description: checkTexts.revoked.description,
        details: [detail(checkTexts.detail.sha256, record.sha256, true), detail(checkTexts.detail.checkedOn, untrustedText(record.date, MAX_SHORT))], blocks: true,
    });
    facts.push(hashFact(input, outcome('hash-pin')));
    if (input.officialSource?.url) facts.push({
        kind: 'source', tone: 'recorded', label: checkTexts.source.label, description: checkTexts.source.description(untrustedText(input.officialSource.url, MAX_TEXT)),
        details: [detail(checkTexts.detail.source, untrustedText(input.officialSource.url, MAX_TEXT), true), detail(checkTexts.detail.checkedOn, input.officialSource.checkedOn && untrustedText(input.officialSource.checkedOn, MAX_SHORT))], blocks: false,
    });
    const licence = input.pkg.licence?.trim();
    const repo = input.pkg.repo ? untrustedText(input.pkg.repo, MAX_SHORT) : null;
    facts.push(licence && licence !== 'Not provided'
        ? { kind: 'licence', tone: 'recorded', label: checkTexts.licence.label(untrustedText(licence, MAX_SHORT)), description: checkTexts.licence.description,
            details: [detail(checkTexts.detail.repository, repo), detail(checkTexts.detail.notices, null)], blocks: false }
        : { kind: 'licence', tone: 'missing', ...checkTexts.licence.none, details: [detail(checkTexts.detail.repository, repo)], blocks: false });
    if (outcome('built-from-pinned-source') === 'recorded') facts.push({
        kind: 'build', tone: 'recorded', label: checkTexts.build.label, description: checkTexts.build.description,
        details: [
            detail(checkTexts.detail.commit, input.port?.runtime.rev ? untrustedText(input.port.runtime.rev, MAX_SHORT) : null, true),
            // HX16: shown as the CLI wrote them (at most two); a fact, never a check.
            ...sourceSignatureLines(input.port).map(line => detail(checkTexts.detail.signature, line)),
        ], blocks: false,
    });
    facts.push(capabilitiesFact(input));
    const approval = approvalFact(input, outcome('local-approval'));
    if (approval) facts.push(approval);
    facts.push(blocklistFact(input, outcome('blocklist'), evidence?.level ?? null));
    const reviews = records.filter(record => record.kind === 'review');
    if (reviews.length > 0) for (const review of reviews) facts.push({
        kind: 'review', tone: 'recorded', label: checkTexts.review.reviewed(untrustedText(review.curator, MAX_SHORT), untrustedText(review.date, MAX_SHORT)),
        description: checkTexts.review.reviewedDescription, details: [detail(checkTexts.detail.sha256, review.sha256, true), ...(review.read ?? []).filter((id): id is keyof typeof checkTexts.records.read => Object.hasOwn(checkTexts.records.read, id)).map(id => detail(checkTexts.records.readLabel, checkTexts.records.read[id]))], blocks: false,
    });
    else facts.push({ kind: 'review', tone: 'missing', ...checkTexts.review.none, details: [], blocks: false });

    for (const record of records) {
        if (record.kind === 'report') facts.push({ kind: 'report', tone: 'notice', label: checkTexts.report.label(untrustedText(record.curator, MAX_SHORT), untrustedText(record.date, MAX_SHORT)), description: checkTexts.report.description, details: [detail(checkTexts.records.type, record.reportType, true), detail(checkTexts.records.observation, untrustedText(record.text, MAX_TEXT)), detail(checkTexts.detail.sha256, record.sha256, true)], blocks: false });
        if (record.kind === 'provenance') facts.push({ kind: 'provenance', tone: 'recorded', label: checkTexts.provenance.label, description: checkTexts.provenance.description(untrustedText(record.curator, MAX_SHORT), untrustedText(record.workflow, MAX_TEXT), untrustedText(record.repo, MAX_TEXT), untrustedText(record.commit, MAX_SHORT)), details: [detail(checkTexts.detail.sha256, record.sha256, true)], blocks: false });
        if (record.kind === 'rebuilt') facts.push({ kind: 'rebuilt', tone: 'recorded', label: checkTexts.rebuilt.label, description: checkTexts.rebuilt.description(untrustedText(record.curator, MAX_SHORT), untrustedText(record.date, MAX_SHORT), untrustedText(record.commit, MAX_SHORT)), details: [detail(checkTexts.detail.sha256, record.sha256, true)], blocks: false });
    }
    if (input.recordsUnreadable) facts.push({ kind: 'review', tone: 'notice', label: checkTexts.records.unreadable, description: checkTexts.records.unreadable, details: [], blocks: false });
    // Stable: blocking facts first, the rest keep their order.
    return [...facts.filter(fact => fact.blocks || fact.tone === 'danger'), ...facts.filter(fact => !fact.blocks && fact.tone !== 'danger')];
}

/** Whether any fact blocks install and launch. Uninstall is never blocked by a check. */
export const checksBlock = (facts: readonly CheckFact[]): boolean => facts.some(fact => fact.blocks);

/** The facts a compact chip row shows: everything with data, plus the review state, which is always shown plainly. */
export const chipFacts = (facts: readonly CheckFact[]): CheckFact[] => facts.filter(fact => fact.tone !== 'missing' || fact.kind === 'review');
