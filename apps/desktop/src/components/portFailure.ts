import { joinFailureText } from '../api/ports';
import type { PortTaskKind } from '../api/types';
import { failureTexts } from './setup/setupTexts';
// Which prerequisite of a BO2Rust Play, Join or Test failed, and the one step on the page that
// fixes it (Prism Launcher's idea of a launch as ordered, named steps; no code or text taken).
// The checks follow the CLI's own launch order (nosblox-core ports/session.rs): game files, the
// built runtime, its approval, the imported game data, then the network and the game start.
// Only codes read in the crates or the desktop host are listed; any other code is not
// diagnosed, so the page shows it as before.

export type PortCheckId = 'files' | 'built' | 'approved' | 'prepared' | 'network' | 'start';
/** The setup step an action opens. */
export type PortFixStep = 'files' | 'built' | 'approved' | 'prepared';
export interface PortDiagnosis {
    /** The prerequisite that failed. */
    check: PortCheckId;
    /** One plain sentence: why. */
    why: string;
    /** The one step that fixes it, or null when the page has nothing to offer. */
    fix: PortFixStep | null;
}

/** The ordered prerequisites, for display. */
export const portChecks: readonly PortCheckId[] = ['files', 'built', 'approved', 'prepared', 'network', 'start'];

/** The task kinds that end with a launch failure; a failed build, approval or import keeps its own text. */
export const launchKinds: ReadonlySet<PortTaskKind> = new Set<PortTaskKind>(['hosting', 'joining', 'starting']);

type Entry = { check: PortCheckId; fix: PortFixStep | null; why?: string };
const w = failureTexts.why;
/** CLI and host codes → check and fix. `why` is absent where the join texts of api/ports.ts already say it. */
const entries: Record<string, Entry> = {
    // Game files (session.rs checked_game_dir, content check; desktop folder check).
    GAME_MISSING: { check: 'files', fix: 'files', why: w.gameMissing },
    CONTENT_MISSING: { check: 'files', fix: 'files', why: w.contentMissing },
    FOLDER_MISSING: { check: 'files', fix: 'files', why: w.folderMissing },
    // Runtime built (read_runtime, verify_outputs; the join's rev lock).
    RUNTIME_MISSING: { check: 'built', fix: 'built', why: w.runtimeMissing },
    RUNTIME_INVALID: { check: 'built', fix: 'built', why: w.runtimeInvalid },
    RUNTIME_CHANGED: { check: 'built', fix: 'built', why: w.runtimeChanged },
    REV_MISMATCH: { check: 'built', fix: null },
    PROTOCOL_PROBE_FAILED: { check: 'built', fix: null, why: w.protocolProbe },
    // Runtime approved (check_approved; the blocklist).
    NATIVE_APPROVAL_REQUIRED: { check: 'approved', fix: 'approved', why: w.approvalRequired },
    APPROVAL_MISMATCH: { check: 'approved', fix: null, why: w.approvalMismatch },
    REVOKED_HASH: { check: 'approved', fix: null, why: w.revoked },
    // Game data imported and checked (read_imported, prepare-verify, the receipt cross-check, the join's digest lock).
    PREPARED_MISSING: { check: 'prepared', fix: 'prepared', why: w.preparedMissing },
    PREPARED_INCOMPLETE: { check: 'prepared', fix: 'prepared' },
    PREPARED_INVALID: { check: 'prepared', fix: 'prepared', why: w.preparedInvalid },
    PREPARED_CHANGED: { check: 'prepared', fix: 'prepared', why: w.preparedChanged },
    PREPARED_VERIFY_FAILED: { check: 'prepared', fix: 'prepared' },
    PREPARED_MISMATCH: { check: 'prepared', fix: 'prepared' },
    PORT_CONTRACT_DRIFT: { check: 'prepared', fix: 'prepared', why: w.contractDrift },
    // Network (desktop LAN address; the invite; the joiner's closed failure IDs).
    NO_LAN_ADDRESS: { check: 'network', fix: null },
    INVITE_INVALID: { check: 'network', fix: null },
    HOST_NOT_RUNNING: { check: 'network', fix: null },
    HOST_UNREACHABLE: { check: 'network', fix: null },
    LOCAL_NETWORK_BLOCKED: { check: 'network', fix: null },
    BAD_CODE: { check: 'network', fix: null },
    LOCKED_OUT: { check: 'network', fix: null },
    FULL: { check: 'network', fix: null },
    HOST_LEFT: { check: 'network', fix: null },
    // Game start (the supervisor and the session's readiness and identity steps).
    ELEVATED_LAUNCH: { check: 'start', fix: null, why: w.elevated },
    SESSION_RUNNING: { check: 'start', fix: null, why: w.sessionRunning },
    SERVER_EXITED: { check: 'start', fix: null, why: w.serverExited },
    PROCESS_START: { check: 'start', fix: null, why: w.processStart },
    SESSION_FAILED: { check: 'start', fix: null, why: w.started },
    IDENTITY_TIMEOUT: { check: 'start', fix: null, why: w.started },
    IDENTITY_FAILED: { check: 'start', fix: null, why: w.started },
    IDENTITY_MALFORMED: { check: 'start', fix: null, why: w.started },
    CANCELLED: { check: 'start', fix: null },
};
const readiness = /^READINESS_[A-Z_]+$/;

/**
 * `failure` is a CLI code or a join failure `<ID>[:<arg>]` from port-status. Null for an unknown
 * code: the page then shows the message as it always did.
 */
export function portDiagnosis(failure: string | null): PortDiagnosis | null {
    if (!failure) return null;
    const colon = failure.indexOf(':');
    const id = (colon < 0 ? failure : failure.slice(0, colon)).trim();
    const arg = colon < 0 ? '' : failure.slice(colon + 1).trim();
    if (id === 'DIFFERENT_BUILD') return arg.startsWith('protocol')
        ? { check: 'built', fix: null, why: joinFailureText(failure) }
        : { check: 'prepared', fix: null, why: joinFailureText(failure) };
    if (readiness.test(id)) return { check: 'start', fix: null, why: w.started };
    // Codes come from the CLI or another PC's game; never let one name an Object.prototype member.
    if (!Object.hasOwn(entries, id)) return null;
    const entry = entries[id]!;
    return { check: entry.check, fix: entry.fix, why: entry.why ?? joinFailureText(failure) };
}
