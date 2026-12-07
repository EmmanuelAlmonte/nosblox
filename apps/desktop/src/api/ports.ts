import type { PortFolders, PortPrepared, PortSession, PortStatus, PortTask, PortTaskKind } from './types';
// Shared by TauriApi and MockApi for the BO2Rust page (docs/design/ports-m4.md, slices 1 and 2).

/** The only port nosblox can build and run. */
export const PORT_ID = 'bo2rust';
export const hasPortPage = (id: string): boolean => id === PORT_ID;

/**
 * A folder as people write it: Windows canonical paths come back from the CLI in their
 * verbatim form (`\\?\C:\…`, `\\?\UNC\server\…`). Display only; the value itself is kept.
 */
export function plainPath(path: string): string {
    if (/^\\\\\?\\[A-Za-z]:\\/.test(path)) return path.slice(4);
    if (/^\\\\\?\\UNC\\/i.test(path)) return '\\' + path.slice(7);
    return path;
}

/** "CODE: message (CLI exit 1)" from the host, split into its code and plain text. */
export function portError(error: unknown): { code: string | null; text: string } {
    const raw = (error instanceof Error ? error.message : typeof error === 'string' ? error : '').trim();
    if (!raw) return { code: null, text: 'The action could not finish. Try again.' };
    const withoutExit = raw.replace(/\s*\(CLI exit -?\d+\)$/, '');
    const match = /^([A-Z][A-Z0-9_]{2,63}):\s*([\s\S]*)$/.exec(withoutExit);
    if (!match) return { code: null, text: withoutExit };
    const text = match[2]!.trim();
    return { code: match[1]!, text: text ? text.charAt(0).toUpperCase() + text.slice(1) : match[1]! };
}

/**
 * Long port actions (a build can take many minutes) keep running when the page closes.
 * The page reads the running action, or the last one's failure, when it opens again.
 */
export class PortTasks {
    private tasks = new Map<string, PortTask>();
    private listeners = new Set<(id: string, task: PortTask) => void>();
    current(id: string): PortTask | null { return this.tasks.get(id) ?? null; }
    clear(id: string): void { if (!this.tasks.get(id)?.running) this.tasks.delete(id); }
    /** Forgets every action; listeners stay (MockApi scenarios). */
    reset(): void { this.tasks.clear(); }
    /** Calls `listener` when an action starts, so an open page also sees one it did not start (a join from Invites). */
    onStart(listener: (id: string, task: PortTask) => void): () => void {
        this.listeners.add(listener);
        return () => { this.listeners.delete(listener); };
    }
    run<T>(id: string, kind: PortTaskKind, work: () => Promise<T>): Promise<T> {
        const current = this.tasks.get(id);
        // Stop may always run; everything else waits for the running action.
        if (current?.running && kind !== 'stopping')
            return Promise.reject(new Error('PORT_BUSY: BO2Rust is still busy. Wait for it to finish.'));
        let finish!: () => void;
        const task: PortTask = { kind, running: true, error: null, done: new Promise<void>(resolve => { finish = resolve; }) };
        this.tasks.set(id, task);
        for (const listener of this.listeners) listener(id, task);
        const result = (async () => work())();
        result.then(() => { if (this.tasks.get(id) === task) this.tasks.delete(id); }, error => {
            task.error = error instanceof Error ? error.message : String(error);
        }).finally(() => { task.running = false; finish(); });
        return result;
    }
}

/** Actions a join waits for instead of refusing: a Play still opening, or a window already moving (ports-m4.md SD13). */
const opening: ReadonlySet<PortTaskKind> = new Set<PortTaskKind>(['hosting', 'switching']);

/**
 * SD13 (2026-11-30): a join never closes this PC's game; its window moves into the friend's
 * lobby. A Play whose lobby is still opening is waited for, then the join moves its window. A
 * build, import, removal or Stop is never waited for: the join then reports PORT_BUSY as before.
 */
export function afterOpening(tasks: PortTasks): Promise<void> | null {
    const current = tasks.current(PORT_ID);
    // Null when nothing opens: the join then starts at once (the page sees it at once).
    return current?.running && opening.has(current.kind) ? current.done : null;
}

// EXAMPLE DATA for mock mode only: the pinned rev is real (manifests/bo2rust.json), the
// sizes, hashes, folders and session ids are made up.
export const exampleRev = '5211c776e89616b8694ce2e3301f390d29bb899d';
export const exampleOutputs = [
    { path: 'release/t6-session.exe', size: 18_432_512, sha256: '5e1f0c3a9b7d2e4f6a8c0b1d3e5f7a9c2b4d6e8f0a1c3e5b7d9f2a4c6e8b0d1f' },
    { path: 'release/t6-client.exe', size: 41_287_680, sha256: '9a2c4e6f8b0d1f3a5c7e9b2d4f6a8c0e1b3d5f7a9c2e4b6d8f0a3c5e7b9d1f2a' },
];
export const examplePortFolders: PortFolders = { source: null, gameDir: null, assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };
export const exampleGameDir = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops II';
export const exampleSource = 'C:\\Users\\you\\Documents\\BO2Rust';
export function emptyPortStatus(): PortStatus {
    return {
        package: PORT_ID,
        content: { gameDir: null, missing: ['zone/all/common_mp.ff', 'zone/all/mp_raid.ff'] },
        runtime: { rev: exampleRev, built: false, approved: false, outputs: [], reports: {}, diffs: {} },
        prepared: noPrepared(),
        session: idleSession(),
        evidence: null,
    };
}
/**
 * EXAMPLE DATA: capability reports, diffs and evidence for the example outputs, in the shape
 * `port-status --json` sends (verification-and-tips.md 2.1, 2.3, 2.4). Nothing was read.
 */
export const examplePortReports = (): Record<string, unknown> => ({
    [exampleOutputs[0]!.sha256]: { schema_version: 1, analyzer: 1, sha256: exampleOutputs[0]!.sha256, size: exampleOutputs[0]!.size, format: 'pe', analysis: 'full', reason: null,
        pe: { machine: 'x64', kind: 'exe', imported_dlls: 9, imported_functions: 212 },
        capabilities: [{ id: 'network', count: 6, evidence: ['ws2_32.dll!bind', 'ws2_32.dll!recvfrom', 'ws2_32.dll!sendto'] }], notes: ['loads-libraries-at-runtime'], members: null },
    [exampleOutputs[1]!.sha256]: { schema_version: 1, analyzer: 1, sha256: exampleOutputs[1]!.sha256, size: exampleOutputs[1]!.size, format: 'pe', analysis: 'full', reason: null,
        pe: { machine: 'x64', kind: 'exe', imported_dlls: 14, imported_functions: 388 }, capabilities: [], notes: ['loads-libraries-at-runtime'], members: null },
});
export const examplePortDiffs = (): Record<string, unknown> => Object.fromEntries(exampleOutputs.map(output =>
    [output.sha256, { baseline_sha256: null, reason: 'no-baseline', added: [], removed: [], notes_added: [], notes_removed: [] }]));
export const examplePortEvidence = (approved: boolean): Record<string, unknown> => ({ level: 'unverified', checks: [
    { id: 'hash-pin', outcome: 'matches' }, { id: 'local-approval', outcome: approved ? 'present' : 'missing' }, { id: 'blocklist', outcome: 'not-listed' },
    { id: 'capability-report', outcome: 'ran' }, { id: 'built-from-pinned-source', outcome: 'recorded' },
    { id: 'antivirus', outcome: 'not-run' }, { id: 'dependency-scan', outcome: 'not-run' }, { id: 'reproducible-build', outcome: 'not-run' },
    { id: 'curator-attestation', outcome: 'none' },
] });
/** EXAMPLE DATA: a seeded prepared folder's receipt summary; the digest is made up. */
export const examplePrepared = (): PortPrepared => ({ imported: true, complete: true, seeded: true, digest: 'c'.repeat(64), dropped: ['client.skate_board'] });
export const noPrepared = (): PortPrepared => ({ imported: false, complete: false, seeded: false, digest: null, dropped: [] });
export const idleSession = (): PortSession => ({ running: false, id: null, kind: null, address: null, join: null, connection: null });

/** Plain text for each join failure ID (JF3) and each check before a join or a host (SD7). */
const joinFailures: Record<string, string> = {
    INVITE_INVALID: "This invite's join details are damaged. Ask your friend for a new invite.",
    PREPARED_MISMATCH: "Your prepared BO2Rust folder differs from your friend's. Import the same folder.",
    PREPARED_VERIFY_FAILED: "Your prepared folder doesn't match your Black Ops 2 files. Import it again or check the Black Ops 2 folder.",
    PREPARED_INCOMPLETE: 'Your prepared folder is incomplete. Import a complete one.',
    HOST_NOT_RUNNING: "Your friend's game isn't running any more.",
    HOST_UNREACHABLE: "Can't reach your friend's lobby. It may have closed: ask your friend for a new invite. Otherwise, use the same network; the host may need to allow BO2Rust in Windows Firewall.",
    BAD_CODE: "Your friend's game refused this invite. It may be out of date; ask for a new one.",
    LOCKED_OUT: 'Too many failed joins from this PC. Your friend must host again.',
    FULL: 'The lobby is full (2 players).',
    // The game window's own codes when it moves between lobbies (bo2rust-client-control/v1).
    JOIN_CODE_REJECTED: "Your friend's game refused this invite. It may be out of date; ask for a new one.",
    LOBBY_FULL: "Your friend's lobby is full.",
    BASELINE_MISMATCH: "Your friend's lobby runs another map, mode or game setup than yours. Use the same BO2Rust and prepared folder.",
    GAME_ENDED: 'The game ended before your window could move.',
    CODE_FILE_UNREADABLE: 'Your game window could not read the join details. Try Join again.',
    BAD_COMMAND: 'Your BO2Rust game window cannot change lobbies. Use the same BO2Rust version as your friend.',
    // nosblox's own code, macOS only: the window logged "No route to host" at once (control.rs).
    LOCAL_NETWORK_BLOCKED: "macOS blocked your game from reaching your friend's lobby. If you reopened nosblox while the game was running, press Stop, then Play, and join again. Otherwise open System Settings > Privacy & Security > Local Network and turn on nosblox.",
    SWITCH_TIMEOUT: "Your game window didn't move in time. Check that it's still open, then try again.",
    SWITCH_SUPERSEDED: 'A newer Join or Back to my lobby replaced this one.',
    SWITCH_UNSUPPORTED: 'The test windows on this PC cannot change lobbies. Stop the test, then Join again.',
    SESSION_ENDED: 'Your game window closed before it could move.',
    OWN_LOBBY: 'This invite is for your own lobby.',
    INTERNAL: 'Your game window could not change lobbies. The session log has the details.',
    HOST_LEFT: 'Your friend closed the game while you were joining.',
    CANCELLED: 'The game window closed before joining.',
    OTHER: 'Joining failed. The session log has the details.',
    NO_LAN_ADDRESS: "This PC has no home-network address, so friends can't reach it.",
};
/** The visible part of an ID's argument: at most 64 printable ASCII characters, else nothing. */
const shown = (arg: string): string => /^[\x20-\x7e]{1,64}$/.test(arg) ? arg : '';
/**
 * `failure` is `<ID>[:<arg>]` from port-status or a CLI error code. `revs` fills REV_MISMATCH.
 * Unknown IDs read as OTHER, so a new host build never shows raw text.
 */
export function joinFailureText(failure: string, revs?: { host: string; local: string }): string {
    const colon = failure.indexOf(':');
    const id = colon < 0 ? failure : failure.slice(0, colon);
    const arg = colon < 0 ? '' : shown(failure.slice(colon + 1).trim());
    if (id === 'REV_MISMATCH') return revs
        ? `Your friend runs BO2Rust ${revs.host.slice(0, 8)}; you have ${revs.local.slice(0, 8)}. Use the same BO2Rust version.`
        : "Your BO2Rust version differs from your friend's. Use the same BO2Rust version.";
    if (id === 'DIFFERENT_BUILD') return arg.startsWith('protocol')
        ? "Your BO2Rust uses a different network version than your friend's. Use the same version."
        : `Your game files differ from the host's${arg ? ` (${arg})` : ''}.`;
    // IDs come from another PC's game; never let one name an Object.prototype member.
    return Object.hasOwn(joinFailures, id) ? joinFailures[id]! : joinFailures.OTHER!;
}
