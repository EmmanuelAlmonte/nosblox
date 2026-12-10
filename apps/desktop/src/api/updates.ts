import { untrustedText } from './socialMapping';
import type { ItemFlow } from '../router';
import { updateStatuses, type UpdateArtifactPin, type UpdateItem, type UpdateStatus, type UpdateStep, type UpdatesReport } from './types';
// HX14: `nosblox updates --json` read for the window (hub-redesign.md 3.3, 5.7). The CLI reads
// only; so does this view. Every step that changes something runs in the existing flows (the
// item page, its setup stepper and the consent screen), never from here.

/** The longest text taken from one field of the CLI's JSON. */
const MAX_FIELD_TEXT = 300;
const MAX_ITEMS = 256;
const MAX_STEPS = 8;
const MAX_ARTIFACTS = 32;
const object = (value: unknown): Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
const text = (value: unknown, max = MAX_FIELD_TEXT): string | null => typeof value === 'string' && value !== '' ? untrustedText(value, max) : null;
const array = (value: unknown): unknown[] => Array.isArray(value) ? value : [];
const isStatus = (value: unknown): value is UpdateStatus => (updateStatuses as readonly unknown[]).includes(value);
const isHash = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);

function readArtifactPins(value: unknown): UpdateArtifactPin[] {
    const seen = new Set<string>();
    return array(value).slice(0, MAX_ARTIFACTS).flatMap(entry => {
        const { id, filename, previous_sha256, sha256 } = object(entry);
        if (typeof id !== 'string' || !/^[a-z0-9][a-z0-9_.-]{0,63}$/.test(id)
            || !isHash(sha256) || sha256 === previous_sha256 || seen.has(id)) return [];
        seen.add(id);
        return [{
            id, sha256, previousSha256: isHash(previous_sha256) ? previous_sha256 : null,
            filename: typeof filename === 'string' && !/[:/\\]/.test(filename) ? text(filename, 120) : null,
        }];
    });
}

function readStep(value: unknown, index: number): UpdateStep {
    const step = object(value);
    return {
        order: typeof step.order === 'number' ? step.order : index + 1,
        command: text(step.command, 40) ?? '',
        args: array(step.args).filter((arg): arg is string => typeof arg === 'string').map(arg => untrustedText(arg, 120)),
        what: text(step.what) ?? '',
    };
}
function readItem(value: unknown): UpdateItem | null {
    const item = object(value);
    const entry = text(item.entry, 64);
    if (!entry) return null;
    const installed = object(item.installed);
    const current = item.current_pin === null ? {} : object(item.current_pin);
    const revocation = item.revocation === null ? {} : object(item.revocation);
    const revoked = item.status === 'installed-pin-revoked' && Object.keys(revocation).length > 0;
    const sha256 = revocation.sha256;
    const revocationScope: UpdateItem['revocationScope'] = !revoked ? undefined
        : isHash(sha256) && array(installed.sha256).includes(sha256)
            ? { kind: 'hash', sha256 }
            : sha256 === null && installed.pin_state === 'revoked' ? { kind: 'release' } : undefined;
    return {
        entry,
        title: text(item.title, 64),
        // A status this build does not know is never shown as up to date.
        status: isStatus(item.status) ? item.status : 'installed-pin-unknown',
        message: text(item.message) ?? '',
        interrupted: item.interrupted === true,
        installedVersion: text(installed.version, 64) ?? text(installed.source_rev, 64),
        listedVersion: text(current.version, 64),
        pendingVersions: array(item.pending_updates).map(pending => text(object(pending).version, 64)).filter((version): version is string => version !== null),
        changedArtifacts: item.status === 'update-available' ? readArtifactPins(item.changed_artifacts) : [],
        revocationReason: revoked ? text(revocation.reason) ?? updateTexts.noReason : null,
        ...(revocationScope ? { revocationScope } : {}),
        steps: array(item.steps).slice(0, MAX_STEPS).map(readStep).sort((a, b) => a.order - b.order),
        release: installed.source === 'pinned-release',
    };
}
/** Reads the CLI's `nosblox-updates/v1` JSON; anything else is an error, never an empty list. */
export function readUpdates(value: unknown): UpdatesReport {
    const report = object(value);
    if (report.schema !== 'nosblox-updates/v1' || !Array.isArray(report.items)) throw new Error('UPDATES_JSON: nosblox could not read the list of updates.');
    return {
        catalog: report.catalog === true,
        items: report.items.slice(0, MAX_ITEMS).map(readItem).filter((item): item is UpdateItem => item !== null),
    };
}

/**
 * Every fixed string of the Updates view. Like the check strings (hub-redesign.md 4.3, 4.4) each
 * names what nosblox compared, never a verdict; a test runs them through the VA17 word list.
 */
export const updateTexts = {
    title: 'Updates',
    open: 'Updates',
    intro: 'Each row compares what is on this PC with the version the nosblox catalog lists now. nosblox does not ask any project for new releases.',
    route: 'An update runs on the game page, with the same review and consent screen as a first setup. This page changes nothing.',
    empty: 'Nothing from the catalog is installed on this PC.',
    noCatalog: 'No catalog was found on this PC, so nothing can be compared.',
    installed: 'Installed',
    listed: 'Listed now',
    notReviewed: 'Not reviewed',
    none: 'Not recorded',
    noReason: 'no reason recorded',
    artifactPins: 'Candidate artifact pins',
    artifactScope: 'Catalog records only, not a list of installed files or settings this update will change.',
    previousPin: 'Previous pin SHA-256',
    nextPin: 'Candidate pin SHA-256',
    revokedReason: (reason: string) => `Reason: ${reason}`,
    revokedHash: 'Revoked file SHA-256',
    revokedRelease: 'This revocation applies to the installed version.',
    stepsTitle: 'Steps',
    interrupted: 'A change was interrupted. Repair it first.',
    openEntry: (title: string) => `Open ${title}`,
    noFlow: 'This app cannot do these steps yet.',
    someNoFlow: 'The game page cannot do every step here yet.',
    /** The one button of a row with steps: it opens the game page at the first step, which asks first. */
    flows: {
        update: 'Review update',
        remove: 'Review removal',
        approve: 'Review and approve',
        repair: 'Review the repair',
    },
    flowNote: 'This opens the game page at the first step. Each step shows what it changes and asks you first.',
    status: {
        'up-to-date': { label: 'Matches the listed version', description: 'What is installed is the version the catalog lists now.' },
        'update-available': { label: 'Newer version listed', description: 'The catalog lists a newer version. Its new files need your approval before they run.' },
        'update-pending-review': { label: 'Newer release not reviewed', description: 'A newer release exists. nosblox does not offer it until a curator reviews and lists it.' },
        'installed-pin-revoked': { label: 'Revoked', description: 'The catalog revoked this version. Install and launch are blocked; removing it still works.' },
        'installed-pin-unknown': { label: 'Not a listed version', description: 'nosblox cannot compare this with the catalog.' },
    } satisfies Record<UpdateStatus, { label: string; description: string }>,
    /** Plain names of the CLI steps (hub.rs `update_steps` and its release and removal steps). */
    steps: {
        repair: 'Repair the interrupted change',
        uninstall: 'Remove the installed version (the game folder is restored exactly)',
        remove: 'Remove the installed build (saves stay)',
        plan: 'Review the changes on the consent screen',
        install: 'Agree and set up the new version',
        prepare: 'Build the new version after you agree',
        'port-assets': 'Import your game files again',
        'release setup': 'Get and unpack the listed release after you agree',
        'release plan': 'Review the files to approve',
        'release approve': 'Approve the new files',
        'release remove': 'Remove the release folder (files the program wrote inside it go too; your own files stay)',
    } as Record<string, string>,
} as const;
export const updateBadgeKind: Record<UpdateStatus, 'ok' | 'warn' | 'bad' | 'plain'> = {
    'up-to-date': 'ok', 'update-available': 'warn', 'update-pending-review': 'plain', 'installed-pin-revoked': 'bad', 'installed-pin-unknown': 'plain',
};
/** Every CLI step the item page has a flow for (HX14): its stepper, consent screen or a confirmation. */
const windowSteps = new Set(['repair', 'uninstall', 'plan', 'install', 'remove', 'prepare', 'port-assets', 'release setup', 'release plan', 'release approve', 'release remove']);
const stepKey = (step: UpdateStep): string => step.command === 'release' ? `release ${step.args[0] ?? ''}` : step.command;
/** Whether the item page has a flow for this step; a command this build does not know has none. */
export const hasWindowFlow = (step: UpdateStep): boolean => windowSteps.has(stepKey(step));
/**
 * The item page step a row's one button opens, from the CLI's steps: a repair first, an update's
 * first step (remove, or a release set-up), a revoked pin's removal, or a release approval.
 */
export function rowFlow(item: UpdateItem): ItemFlow | null {
    const first = item.steps[0];
    if (!first || !hasWindowFlow(first)) return null;
    if (item.interrupted || first.command === 'repair') return 'repair';
    if (item.status === 'update-available') return 'update';
    if (item.status === 'installed-pin-revoked') return 'remove';
    if (stepKey(first) === 'release approve') return 'approve';
    return null;
}
/** The plain name of one step; a command this build does not know shows the CLI's own sentence. */
export function stepLabel(step: UpdateStep): string {
    const key = stepKey(step);
    return Object.hasOwn(updateTexts.steps, key) ? updateTexts.steps[key]! : step.what || step.command;
}
