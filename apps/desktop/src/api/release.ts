import { untrustedText } from './socialMapping';
import type { LauncherPackage, PortRemoveResult, ReleaseApproval, ReleaseApproveResult, ReleaseObtain, ReleasePlan, ReleaseRemoval, ReleaseRemoveResult, ReleaseSetupResult, ReleaseStage, ReleaseUnpack, ReleaseUserFile } from './types';
// HX14: the JSON of `nosblox release plan|setup|approve|remove` and `nosblox remove`, as the desktop
// host projects it, read for the window. Every text field is bounded and escaped (manifest text and
// file names come from the catalog and from archives); anything malformed is an error, never a plan
// with fewer files to approve.

const MAX_TEXT = 300;
const MAX_PATH = 1024;
const MAX_LIST = 4096;
const object = (value: unknown): Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
const array = (value: unknown): unknown[] => Array.isArray(value) ? value.slice(0, MAX_LIST) : [];
const text = (value: unknown, max = MAX_TEXT): string => typeof value === 'string' ? untrustedText(value, max) : '';
const optional = (value: unknown, max = MAX_TEXT): string | null => typeof value === 'string' && value !== '' ? untrustedText(value, max) : null;
const count = (value: unknown): number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : 0;
const strings = (value: unknown, max = MAX_PATH): string[] => array(value).filter((item): item is string => typeof item === 'string').map(item => untrustedText(item, max));
const stages: readonly ReleaseStage[] = ['obtain', 'setup', 'approve', 'ready', 'running'];
const SHA256 = /^[0-9a-f]{64}$/;

function fail(): never { throw new Error('RELEASE_JSON: nosblox could not read the release plan.'); }

function readObtain(value: unknown): ReleaseObtain {
    const item = object(value);
    return {
        id: text(item.id, 64), filename: text(item.filename), size: count(item.size), sha256: typeof item.sha256 === 'string' && SHA256.test(item.sha256) ? item.sha256 : '',
        sourceUrl: text(item.sourceUrl, MAX_PATH), checkedOn: text(item.checkedOn, 32), acquiredBy: text(item.acquiredBy), acquisition: text(item.acquisition, 32),
        format: text(item.format, 16), cached: item.cached === true, steps: optional(item.steps, 2000),
    };
}
function readUnpack(value: unknown): ReleaseUnpack {
    const item = object(value);
    return { artifact: text(item.artifact, 64), sha256: text(item.sha256, 64), into: text(item.into, MAX_PATH), unpacked: item.unpacked === true,
        files: typeof item.files === 'number' ? count(item.files) : null, bytes: typeof item.bytes === 'number' ? count(item.bytes) : null };
}
function readUserFile(value: unknown): ReleaseUserFile {
    const item = object(value);
    return { id: text(item.id, 64), label: text(item.label), argument: text(item.argument, 120), verified: item.verified === true, problem: optional(item.problem) };
}
function readApproval(value: unknown): ReleaseApproval {
    const item = object(value);
    // A file to approve without a hash cannot be approved by hash: the whole plan is refused.
    if (typeof item.sha256 !== 'string' || !SHA256.test(item.sha256)) fail();
    const approved = item.approved === true;
    const approvedAt = approved && typeof item.size === 'number' && Number.isSafeInteger(item.size) && item.size > 0
        && typeof item.approvedAt === 'number' && Number.isSafeInteger(item.approvedAt)
        && item.approvedAt >= 0 && item.approvedAt <= 8_640_000_000_000 ? item.approvedAt : null;
    return { name: text(item.name, MAX_PATH), size: count(item.size), sha256: item.sha256, source: text(item.source, MAX_PATH), format: text(item.format, 32),
        reasons: strings(item.reasons, 32), approved, approvedAt, capabilities: strings(item.capabilities, 64) };
}
function readRemoval(value: unknown): ReleaseRemoval | null {
    if (value === null || value === undefined) return null;
    const item = object(value);
    return { path: text(item.path, MAX_PATH), files: count(item.files), bytes: count(item.bytes), unrecorded: strings(item.unrecorded) };
}

/** `release plan --json` (host view). Unknown stages, a missing package or a bad digest are errors. */
export function readReleasePlan(value: unknown): ReleasePlan {
    const plan = object(value);
    if (typeof plan.package !== 'string' || plan.package === '' || !stages.includes(plan.stage as ReleaseStage)) fail();
    if (plan.digest !== null && (typeof plan.digest !== 'string' || !SHA256.test(plan.digest))) fail();
    const run = object(plan.run);
    const downloads = object(plan.runtimeDownloads);
    const remove = object(plan.remove);
    return {
        package: text(plan.package, 80), version: text(plan.version, 64), title: optional(plan.title, 80), entryKind: optional(plan.entryKind, 32),
        licenceSpdx: optional(plan.licenceSpdx, 64), repo: text(plan.repo, MAX_PATH), stage: plan.stage as ReleaseStage,
        obtain: array(plan.obtain).map(readObtain), unpack: array(plan.unpack).map(readUnpack),
        run: { exe: text(run.exe, MAX_PATH), args: strings(run.args, 200), userFiles: array(run.userFiles).map(readUserFile) },
        approvalsKnown: plan.approvalsKnown === true,
        approvals: array(plan.approvals).map(readApproval),
        writes: strings(plan.writes), keeps: strings(plan.keeps, MAX_TEXT),
        runtimeDownloads: { declared: downloads.declared === true, description: text(downloads.description, 2000), sources: strings(downloads.sources) },
        setupReplaces: strings(plan.setupReplaces),
        digest: typeof plan.digest === 'string' ? plan.digest : null,
        remove: { remove: readRemoval(remove.remove), keep: strings(remove.keep, MAX_TEXT) },
    };
}
export function readReleaseSetup(value: unknown): ReleaseSetupResult {
    const result = object(value);
    const setup = object(result.setup);
    return {
        package: text(result.package, 80),
        unpacked: array(setup.unpacked).map(item => { const entry = object(item); return { artifact: text(entry.artifact, 64), files: count(entry.files), bytes: count(entry.bytes), reused: entry.reused === true }; }),
        replaced: strings(setup.replaced),
        plan: readReleasePlan(result.plan),
    };
}
export function readReleaseApprove(value: unknown): ReleaseApproveResult {
    const result = object(value);
    return { package: text(result.package, 80), digest: text(result.digest, 64), approved: array(result.approved).length };
}
export function readReleaseRemove(value: unknown): ReleaseRemoveResult {
    const result = object(value);
    return { package: text(result.package, 80), removed: readRemoval(result.removed), keep: strings(result.keep, MAX_TEXT), leftovers: array(result.leftovers).length };
}
export function readPortRemove(value: unknown): PortRemoveResult {
    const result = object(value);
    return {
        package: text(result.package, 80),
        removed: array(result.removed).map(item => { const entry = object(item); return { name: text(entry.name, 80), path: text(entry.path, MAX_PATH), files: count(entry.files), bytes: count(entry.bytes) }; }),
        kept: strings(result.kept), leftovers: strings(result.leftovers),
    };
}

/** Whether the plan's next step downloads: a `direct` pin that is not cached yet. */
export const needsDownload = (plan: ReleasePlan): boolean => plan.obtain.some(item => !item.cached && item.acquisition === 'direct');
/** Pins the player brings by hand (`manual`) that are not cached yet. */
export const manualFiles = (plan: ReleasePlan): ReleaseObtain[] => plan.obtain.filter(item => !item.cached && item.acquisition !== 'direct');
/** The unpacked files still waiting for approval. */
export const toApprove = (plan: ReleasePlan): ReleaseApproval[] => plan.approvals.filter(item => !item.approved);
/** Set up is done once the files are unpacked; approval once every file is approved. */
export const releaseSetUp = (plan: ReleasePlan): boolean => plan.stage === 'approve' || plan.stage === 'ready' || plan.stage === 'running';
export const releaseApproved = (plan: ReleasePlan): boolean => plan.stage === 'ready' || plan.stage === 'running';

/** The item page's card of a pinned release, from its plan: no install plan, no game folder. */
export function releasePackage(plan: ReleasePlan): LauncherPackage {
    const title = plan.title ?? plan.package;
    const repo = plan.repo.split('/').filter(Boolean).at(-1)?.replace(/\.git$/, '') ?? null;
    return {
        id: plan.package, title, displayTitle: title, kind: 'port', repo, author: repo ?? plan.package, maturity: null, featured: false, addedAt: '', lastPlayedAt: null,
        version: plan.version, licence: plan.licenceSpdx ?? 'Not provided', sha256: null, description: '', games: [], ownedGameIds: [], missingGameIds: [],
        readiness: 'Set up on its page', trustApprovalPending: !releaseApproved(plan), ready: releaseApproved(plan), gamePresent: true, multiplayer: false,
        trust: 'Unverified', example: false, isLocal: false, state: releaseApproved(plan) ? 'installed' : 'fresh', components: [],
        runtimeDownloads: plan.runtimeDownloads.declared, tipRecipientCount: 0, release: true,
        ...(plan.runtimeDownloads.declared && plan.runtimeDownloads.description ? { runtimeDownloadDescription: plan.runtimeDownloads.description } : {}),
    };
}
