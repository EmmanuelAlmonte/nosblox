import type { Component, ComponentDiagnosis, ComponentScan, ComponentSource, FoundComponentFile, LauncherApi } from './types';
// Shared logic for the manual prerequisites: plain error wording, watching the download
// folders, and dropped files. Identity is always the file's hash, checked by the CLI.

/** A refused file: the CLI's stable code, a plain explanation and the CLI's own wording. */
export class ComponentFileError extends Error {
    readonly code: string;
    readonly detail: string;
    constructor(code: string, message: string, detail = '') {
        super(message);
        this.name = 'ComponentFileError';
        this.code = code;
        this.detail = detail;
    }
}

/**
 * Plain wording per refusal code. For the CLI's diagnosis codes its own message is already
 * plain and more specific, so these are only a fallback; host-side refusals always use them.
 */
export const plainMessages: Record<string, string> = {
    WRONG_FILE: 'This is not the file nosblox needs. Check the exact file name in the steps.',
    NOT_AN_ARCHIVE: 'This is not a .7z or .zip archive. Download the archive itself, not an installer or a web page.',
    INCOMPLETE_DOWNLOAD: 'This download has not finished. Wait for your browser to finish, then try again.',
    UNSUPPORTED_RUNTIME: 'This file is for a different Skyrim version.',
    GOG_BUILD: 'This is the GOG version. nosblox needs the Steam version.',
    WRONG_VERSION: 'This is a different version. Check the version in the steps.',
    SPECIAL_EDITION_1_5_97: 'This file is for Skyrim Special Edition 1.5.97, an older version of the game.',
    MODIFIED_COPY: 'This is not the exact file from the official page. Download it again and use it unchanged.',
    FILE_NOT_FOUND: 'That file is not there any more. Choose it again.',
    UNREADABLE_FILE: 'nosblox could not read this file.',
    UNKNOWN_COMPONENT: 'nosblox does not know this component.',
    PATH_REQUIRED: 'Use the full path of the file on this PC, starting with a drive letter such as C:\\. Network shares are not accepted.',
    FOLDER_DROPPED: 'That is a folder. Drop the downloaded .7z or .zip file itself.',
    BUSY: 'nosblox is busy with another task. Try again in a moment.',
};
/** Codes whose CLI message is written for players (nosblox-core setup diagnoses). */
const explained = new Set(['WRONG_FILE', 'NOT_AN_ARCHIVE', 'INCOMPLETE_DOWNLOAD', 'UNSUPPORTED_RUNTIME', 'GOG_BUILD', 'WRONG_VERSION', 'SPECIAL_EDITION_1_5_97', 'MODIFIED_COPY', 'FILE_NOT_FOUND', 'UNREADABLE_FILE', 'UNKNOWN_COMPONENT']);
/** Host-side refusals whose raw text names internals; players see the plain wording. */
const hostSide = new Set(['PATH_REQUIRED', 'FOLDER_DROPPED', 'BUSY']);

const field = (value: unknown): string => typeof value === 'string' ? value.trim() : '';

/**
 * Host errors arrive as "CODE: message (CLI exit 1)"; for file diagnoses the message is the
 * CLI's plain explanation. A "diagnosis: …" line or a JSON object with code, message and
 * diagnosis is also understood.
 */
export function componentError(error: unknown): ComponentFileError {
    if (error instanceof ComponentFileError) return error;
    const text = error instanceof Error ? error.message : typeof error === 'string' ? error : '';
    const body = text.trim().replace(/\s*\(CLI exit [^)]*\)$/, '').trim();
    let code = '';
    let message = body;
    let diagnosis = '';
    let parsed: unknown;
    if (body.startsWith('{')) {
        try { parsed = JSON.parse(body); } catch { parsed = undefined; }
    }
    if (parsed && typeof parsed === 'object') {
        const record = parsed as Record<string, unknown>;
        code = field(record.code) || field(record.error);
        message = field(record.message) || body;
        diagnosis = field(record.diagnosis);
    }
    else {
        const coded = /^([A-Z][A-Z0-9_]{1,63}):\s*([\s\S]*)$/.exec(body);
        if (coded) { code = coded[1]!; message = coded[2]!.trim(); }
        const line = /(?:^|\n)\s*diagnosis:\s*([^\n]+)/i.exec(message);
        if (line) { diagnosis = line[1]!.trim(); message = message.replace(line[0], '').trim(); }
    }
    // Without a plain explanation the CLI's own words stay verbatim, code included.
    const plain = diagnosis || (hostSide.has(code) ? plainMessages[code] : explained.has(code) ? message || plainMessages[code] : '');
    return new ComponentFileError(code || 'FAILED', plain || body || 'The file could not be checked. Try again.', message);
}

export const sourceLabels: Record<ComponentSource, string> = {
    downloads: 'your Downloads folder',
    vortex: 'your Vortex downloads',
    mo2: 'your Mod Organizer 2 downloads',
    dir: 'the folder you added',
};
export const sourceNames: Record<ComponentSource, string> = { downloads: 'Downloads', vortex: 'Vortex', mo2: 'Mod Organizer 2', dir: 'Added folder' };
export const isSource = (value: unknown): value is ComponentSource => typeof value === 'string' && value in sourceLabels;
export const fileName = (path: string): string => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
export const shortName = (component: Pick<Component, 'name' | 'title'>): string => component.name ?? component.title;

export type WatchStatus = 'idle' | 'watching' | 'timeout' | 'failed';
export type Tone = 'ok' | 'warn' | 'bad' | 'wait';
/** One line per component: what nosblox knows now, in plain words. */
export function componentStatus(component: Component, found: FoundComponentFile | null | undefined, wrongFile: ComponentDiagnosis | undefined, watch: WatchStatus): { tone: Tone; symbol: string; text: string } {
    if (component.satisfiedInPlace)
        return { tone: 'ok', symbol: '✓', text: 'Already installed in your Skyrim folder. nosblox uses it as is and never removes it.' };
    if (component.verified)
        return { tone: 'ok', symbol: '✓', text: found ? `Found in ${sourceLabels[found.source]} and checked.` : 'File checked.' };
    if (wrongFile)
        return { tone: 'bad', symbol: '✕', text: 'Found a file, but it is not the right one. See below.' };
    if (watch === 'watching')
        return { tone: 'wait', symbol: '…', text: 'Not found yet. nosblox is watching your download folders.' };
    return { tone: 'warn', symbol: '!', text: 'Needed before you can play.' };
}

export const SCAN_INTERVAL_MS = 3_000;
export const SCAN_LIMIT_MS = 15 * 60_000;
export const SCAN_FAILURE_LIMIT = 3;
export type WatchEnd = 'satisfied' | 'timeout' | 'failed';
export const allSatisfied = (scan: ComponentScan): boolean => scan.components.length > 0 && scan.components.every(c => c.cached || c.satisfiedInPlace);

/**
 * Scans now, then again 3 s after each scan finishes, so scans never overlap. Ends when every
 * component is satisfied, after 15 minutes, or after three failures in a row. stop() drops any
 * result still in flight.
 */
export class ComponentWatch {
    private timer: ReturnType<typeof setTimeout> | undefined;
    private active = false;
    private started = 0;
    private failures = 0;
    constructor(private readonly options: {
        scan: () => Promise<ComponentScan>;
        onScan: (scan: ComponentScan) => void;
        onError: (error: unknown) => void;
        onEnd: (reason: WatchEnd) => void;
        now?: () => number;
        interval?: number;
        limit?: number;
    }) { }
    get running(): boolean { return this.active; }
    start(): void {
        if (this.active) return;
        this.active = true;
        this.started = this.now();
        this.failures = 0;
        void this.tick();
    }
    stop(): void {
        this.active = false;
        if (this.timer !== undefined) clearTimeout(this.timer);
        this.timer = undefined;
    }
    private now(): number { return (this.options.now ?? Date.now)(); }
    private end(reason: WatchEnd): void {
        this.stop();
        this.options.onEnd(reason);
    }
    private async tick(): Promise<void> {
        this.timer = undefined;
        if (!this.active) return;
        try {
            const scan = await this.options.scan();
            if (!this.active) return;
            this.failures = 0;
            this.options.onScan(scan);
            if (allSatisfied(scan)) return this.end('satisfied');
        }
        catch (error) {
            if (!this.active) return;
            this.options.onError(error);
            if (++this.failures >= SCAN_FAILURE_LIMIT) return this.end('failed');
        }
        if (this.now() - this.started >= (this.options.limit ?? SCAN_LIMIT_MS)) return this.end('timeout');
        this.timer = setTimeout(() => void this.tick(), this.options.interval ?? SCAN_INTERVAL_MS);
    }
}

/** At most this many dropped items are checked per drop. */
export const MAX_DROPPED = 8;
/** Paths from a window drop event payload ({ paths, position }); anything else is ignored. */
export function dropPaths(payload: unknown): string[] {
    const paths = payload && typeof payload === 'object' ? (payload as { paths?: unknown }).paths : undefined;
    if (!Array.isArray(paths)) return [];
    return [...new Set(paths.filter((path): path is string => typeof path === 'string' && path.length > 0))].slice(0, MAX_DROPPED);
}

export interface DropOutcome { path: string; component?: Component; scan?: ComponentScan; error?: ComponentFileError; }
/**
 * Checks dropped items one at a time (the CLI holds one lock). A file is identified by its
 * hash; a dropped folder is searched like a download folder instead.
 */
export async function importDropped(api: Pick<LauncherApi, 'importComponentFile' | 'scanComponents'>, paths: string[]): Promise<DropOutcome[]> {
    const outcomes: DropOutcome[] = [];
    for (const path of [...new Set(paths)].slice(0, MAX_DROPPED)) {
        try {
            outcomes.push({ path, component: await api.importComponentFile(path) });
        }
        catch (caught) {
            const error = componentError(caught);
            if (error.code !== 'FOLDER_DROPPED') {
                outcomes.push({ path, error });
                continue;
            }
            try { outcomes.push({ path, scan: await api.scanComponents({ import: true, dirs: [path] }) }); }
            catch (inner) { outcomes.push({ path, error: componentError(inner) }); }
        }
    }
    return outcomes;
}
