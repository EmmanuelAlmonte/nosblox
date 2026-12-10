import { useEffect, useId, useRef, useState } from 'react';
import type { LauncherApi, PortFolderKind, PortFolders, PortOutput, PortSession, PortStatus, PortTask, PortTaskKind } from '../api/types';
import { joinFailureText, plainPath, portError } from '../api/ports';
import { contactName, shortNpub } from '../api/socialMapping';
import { messageOf, type Notify } from './shared';
import { joinedLobby } from './inviteTimes';
import { dataCache, recall, remember } from '../api/cache';
import { readDevMode } from '../devMode';
import { hasFolderPicker, onMac, pathPlaceholder } from '../platform';
import { ReportBlock } from './CapabilityReports';
import { readEvidence, reportTexts, reportViews } from '../api/reports';
import { CheckPanel } from './checks/CheckBadges';
import { checksBlock, type CheckFact } from './checks/checkFacts';
import { SetupStepper, currentStep, type SetupStep } from './setup/SetupStepper';
import { failureTexts, itemTexts, portTexts, stepTexts } from './setup/setupTexts';
import { launchKinds, portDiagnosis, type PortDiagnosis, type PortFixStep } from './portFailure';
import { action as diagAction, state as diagState } from '../diag';
import './ports.css';
// BO2Rust's setup steps and Play (docs/design/ports-m4.md, slices 1 and 2; hub redesign HX5):
// the item page's stepper shows one step at a time, the consent step approves exactly the built
// files shown, and Play opens your lobby (the host command) with one click. The one-PC two-window
// run is a test, shown only in Developer mode. Every fact comes from `nosblox port-status`; every
// action runs one CLI command.

/** `lobbyHost`: the friend whose lobby the running window is in (SD13), when the invite names them. */
export interface PortView { status: PortStatus; folders: PortFolders; lobbyHost?: string | null; }
export type PortStepId = 'files' | 'built' | 'approved' | 'prepared';
export interface PortStep { id: PortStepId; title: string; done: boolean; }
export type PortPhase = PortTaskKind | null;
export type PortProblem = { code: string | null; text: string };

/** Reads `status` only; the tiles call it without folders. */
export function portSteps({ status }: { status: PortStatus; folders?: PortFolders }): PortStep[] {
    return [
        { id: 'files', title: 'Black Ops 2 files found', done: status.content.gameDir !== null && status.content.missing.length === 0 },
        { id: 'built', title: 'Runtime built', done: status.runtime.built },
        { id: 'approved', title: 'Runtime verified', done: status.runtime.built && status.runtime.approved },
        { id: 'prepared', title: 'Prepared folder imported and verified', done: status.prepared.imported && status.prepared.complete },
    ];
}
export const portReady = (view: { status: PortStatus; folders?: PortFolders }): boolean => portSteps(view).every(step => step.done);
/** The checkbox applies to exactly these files; a new build clears it. */
export const outputsKey = (outputs: PortOutput[]): string => outputs.map(o => `${o.path}:${o.size}:${o.sha256}`).join('|');

/** Plain names for the receipt's dropped products; an unknown id is shown as it is. */
const droppedNames: Record<string, string> = {
    'client.skate_board': 'Skate 3 board (not Black Ops 2 content)',
    'server.script_host': 'Black Ops 2 game scripts',
};
export const droppedName = (id: string): string => Object.hasOwn(droppedNames, id) ? droppedNames[id]! : id;

/** The checklist itself shows a finished build, approval, import or start; only Stop needs a word. */
const doneText: Record<PortTaskKind, string> = { building: '', approving: '', importing: 'Imported and verified.', starting: '', hosting: '', joining: '', switching: '', stopping: 'Stopped.', removing: 'Removed.' };
/**
 * CLI codes that are join checks (SD7, JF3) or a moving window's outcome (SD13,
 * `bo2rust-client-control/v1`), shown with the join texts rather than the CLI's own words.
 */
const joinCodes = new Set(['INVITE_INVALID', 'REV_MISMATCH', 'PREPARED_MISMATCH', 'PREPARED_VERIFY_FAILED', 'PREPARED_INCOMPLETE', 'DIFFERENT_BUILD', 'NO_LAN_ADDRESS',
    'HOST_UNREACHABLE', 'JOIN_CODE_REJECTED', 'LOBBY_FULL', 'BASELINE_MISMATCH', 'GAME_ENDED', 'CODE_FILE_UNREADABLE', 'BAD_COMMAND', 'LOCAL_NETWORK_BLOCKED', 'SWITCH_TIMEOUT', 'SWITCH_SUPERSEDED', 'SWITCH_UNSUPPORTED', 'SESSION_ENDED', 'OWN_LOBBY']);
/** Local supervisor results only. No message, path, exit value or log is needed. */
function confirmedStartFailure(code: string | null): string | null {
    if (code === 'SERVER_EXITED') return 'The game server closed before the launcher could finish starting the game.';
    if (code === 'PROCESS_START') return 'The launcher could not start a game process.';
    return null;
}

/** Older launchers may report that the runtime needs to be rebuilt. */
export function portOutcome(kind: PortTaskKind, failure: string | null): { notice: string; problem: PortProblem | null } {
    if (!failure) return { notice: doneText[kind], problem: null };
    const problem = portError(failure);
    if (launchKinds.has(kind)) {
        if (problem.code === 'STOPPED') return { notice: 'Launch stopped before the game was ready.', problem: null };
        const text = confirmedStartFailure(problem.code);
        if (text) return { notice: '', problem: { code: problem.code, text } };
    }
    if (kind === 'building' && problem.code === 'NATIVE_APPROVAL_REQUIRED')
        return { notice: 'Rebuild BO2Rust to verify its files.', problem: null };
    if (problem.code && joinCodes.has(problem.code)) return { notice: '', problem: { code: problem.code, text: joinFailureText(problem.code) } };
    return { notice: '', problem };
}

/** A launch failure the page can name: its check, why, the one fix, and the technical line for Details. */
export interface PortFailure { diagnosis: PortDiagnosis; detail: string; confirmedStart?: true }
/** The CLI's `CODE: message` without its exit suffix, as the diagnosis reads it. */
const failureLine = (failure: string): string => failure.trim().replace(/\s*\(CLI exit -?\d+\)$/, '');
/** A Play, Join or Test that ended with a known code; null for any other action or code. */
export function portFailure(kind: PortTaskKind, failure: string | null): PortFailure | null {
    if (!failure || !launchKinds.has(kind)) return null;
    const line = failureLine(failure);
    const diagnosis = portDiagnosis(line);
    if (!diagnosis) return null;
    const { code } = portError(line);
    const summary = confirmedStartFailure(code);
    if (code && summary) return { diagnosis: { ...diagnosis, why: summary }, detail: code, confirmedStart: true };
    return { diagnosis, detail: line };
}
/** The join that ended last, with a failure ID port-status recorded, when that ID is known. */
export function joinFailure(session: PortSession): PortFailure | null {
    if (session.running || session.kind !== 'join' || session.join?.state !== 'failed') return null;
    const diagnosis = portDiagnosis(session.join.failure);
    // The argument comes from the other PC's game: Details shows the ID alone.
    const colon = session.join.failure.indexOf(':');
    return diagnosis ? { diagnosis, detail: colon < 0 ? session.join.failure : session.join.failure.slice(0, colon) } : null;
}

/**
 * A failed Play, Join or Test: which check failed, why, and the action that opens its step. A
 * failure the page cannot name keeps the plain message, exactly as before.
 */
export function PortFailureNotice({ text, failure, onFix }: { text: string; failure: PortFailure | null; onFix?: (step: PortFixStep) => void }) {
    if (!failure) return <div className="notice error" role="alert"><p>{text}</p></div>;
    const { diagnosis } = failure;
    const fix = diagnosis.fix;
    return <div className="notice error port-failure" role="alert">
        <p><b>{failure.confirmedStart ? 'Last launch failed' : failureTexts.failed(failureTexts.checks[diagnosis.check])}</b></p>
        <p>{diagnosis.why}</p>
        {fix && onFix && <div className="actions"><button className="btn" onClick={() => onFix(fix)}>{failureTexts.actions[fix]}</button></div>}
        <details className="disclosure"><summary>{failureTexts.details}</summary><p><code>{failure.detail}</code></p></details>
    </div>;
}

/**
 * The running session's label: a join reads "Joined:" only once the host admitted it. A lobby
 * host whose window moved (SD13) reads where it is now; `lobbyHost` names the friend.
 */
export function sessionLabel(session: PortSession, lobbyHost?: string | null): string {
    if (session.kind === 'host' && session.connection?.state === 'remote') return `${portTexts.inLobbyOf(lobbyHost ?? null)} ·`;
    if (session.kind === 'host' && session.connection?.state === 'menu') return `${portTexts.onMenu} ·`;
    if (session.kind === 'host') return 'In your lobby ·';
    if (session.kind === 'join') return session.join?.state === 'admitted' ? 'Joined:' : 'Joining:';
    return 'Test running:';
}

/** The roster belongs to the local server, even while this window is away. */
export function LocalLobbyRoster({ session }: { session: PortSession }) {
    const lobby = session.lobby;
    if (!session.running || session.kind !== 'host' || !lobby) return null;
    const ownSeat = session.connection?.state === 'own' ? session.connection.player : null;
    return <p role="status">In your lobby: {lobby.players.map(({ seat, name }, index) => (
        <span key={seat}>{index > 0 ? ', ' : ''}<bdi>{name}</bdi>{seat === ownSeat ? ' (you)' : ''}</span>
    ))}{lobby.players.length > 0 ? ' · ' : ''}{lobby.players.length} of {lobby.max}</p>;
}

/** One line for a running session, or for the join that ended last. */
export function sessionText(session: PortSession): string {
    // The joiner's address is unknown until its session reports it: say nothing rather than "an unknown address".
    const at = session.address ? ` at ${session.address}` : '';
    if (session.kind === 'host' && (session.connection?.state === 'remote' || session.connection?.state === 'menu')) return portTexts.ownStaysOpen;
    if (session.kind === 'host') return 'friends can join with an invite.';
    if (session.kind === 'join') {
        if (session.join?.state === 'admitted') return `Joined your friend's lobby${at}.`;
        if (session.join?.state === 'failed') return joinFailureText(session.join.failure);
        return `Connecting to your friend${at}… Building the world can take 1–2 minutes.`;
    }
    return '1 server and 2 game windows on this PC (Developer mode).';
}

/**
 * A folder the player chooses: "Choose folder…" opens the system picker where the host has one
 * and the typed field stays as the fallback. A picked setup folder is saved at once. Relink waits
 * for a separate confirmation of the current candidate.
 */
export function FolderField({ label, kind, initial, save, pick, relink = false }: {
    label: string; kind: PortFolderKind; initial: string;
    save: (kind: PortFolderKind, path: string) => Promise<void>;
    pick?: (kind: PortFolderKind) => Promise<string | null>;
    relink?: boolean;
}) {
    const [value, setValue] = useState(initial);
    const [saving, setSaving] = useState(false);
    const [error, setError] = useState('');
    const id = useId();
    const current = useRef({ value: initial, open: true, saving: false, revision: 0 });
    useEffect(() => {
        if (!relink) return;
        const state = current.current;
        state.open = true;
        return () => { state.open = false; state.revision++; };
    }, [relink]);
    const update = (path: string) => {
        if (relink) {
            const state = current.current;
            if (!state.open || state.saving) return;
            state.value = path;
            state.revision++;
        }
        setValue(path);
    };
    const submit = async (path: string) => {
        const state = current.current;
        if (relink) {
            if (!state.open || state.saving || state.value !== path || !path.trim()) return;
            state.saving = true;
            state.revision++;
        }
        setSaving(true);
        setError('');
        try { await save(kind, path.trim()); }
        catch (e) { if (!relink || state.open) setError(portError(e).text); }
        finally { state.saving = false; if (!relink || state.open) setSaving(false); }
    };
    const choose = async () => {
        if (!pick) return;
        const state = current.current;
        if (relink && (!state.open || state.saving)) return;
        const revision = ++state.revision;
        const stillCurrent = () => !relink || (state.open && state.revision === revision);
        setError('');
        let picked: string | null;
        try { picked = await pick(kind); }
        catch (e) { if (stillCurrent()) setError(portError(e).text); return; }
        if (!stillCurrent() || picked === null) return;
        update(picked);
        if (!relink) await submit(picked);
    };
    return <form className="port-folder" onSubmit={event => { event.preventDefault(); void submit(value); }}>
        <label className="field" htmlFor={id}>{label}</label>
        {pick && <div className="actions"><button className="btn btn-play" type="button" disabled={saving} onClick={() => void choose()}>Choose folder…</button></div>}
        <div className="port-folder-row"><input id={id} value={value} placeholder={pathPlaceholder()} spellCheck={false} disabled={relink && saving} onChange={e => update(e.target.value)}/><button className="btn" type="submit" disabled={saving || !value.trim()}>{relink ? (saving ? 'Checking…' : 'Check and relink') : (saving ? 'Saving…' : 'Save')}</button></div>
        {relink ? <p className="hint">Checks for the minimum required game files before changing the folder. It doesn’t move files or verify file contents.</p> : pick && <p className="hint">Or type the folder and press Save.</p>}
        {error && <p className="error-text" role="alert">{error}</p>}
    </form>;
}

/** Asks for the prepared folder BO2Rust's t6-prepare made; Import copies and checks it. */
function ImportField({ busy, chosen }: { busy: boolean; chosen: (path: string) => void }) {
    const [value, setValue] = useState('');
    const id = useId();
    return <form className="port-folder" onSubmit={event => { event.preventDefault(); if (value.trim()) chosen(value.trim()); }}>
        <label className="field" htmlFor={id}>Prepared folder</label>
        <div className="port-folder-row"><input id={id} value={value} placeholder="C:\…" spellCheck={false} onChange={e => setValue(e.target.value)}/><button className="btn" type="submit" disabled={busy || !value.trim()}>Import</button></div>
    </form>;
}


/** BO2Rust's steps for the stepper, from port-status alone (`portSteps`), plus Play. */
export type PortStepKey = PortStepId | 'play';
const portTitles: Record<PortStepId, string> = {
    files: stepTexts.titles.portFiles, built: stepTexts.titles.build, approved: 'Verify runtime', prepared: stepTexts.titles.data,
};
export function portSetupSteps(view: PortView): SetupStep<PortStepKey>[] {
    return [...portSteps(view).map(step => ({ id: step.id, title: portTitles[step.id], done: step.done })), { id: 'play' as const, title: stepTexts.titles.play, done: false }];
}

export interface PortActions {
    saveFolder: (kind: PortFolderKind, path: string, verifyRelink?: boolean) => Promise<void>;
    /** The system folder picker (macOS); absent where the host has none. */
    pickFolder?: (kind: PortFolderKind) => Promise<string | null>;
    /** Build confirms the pinned source build and its new outputs. */
    build: () => void;
    /** The Agree click: approves exactly the outputs that were on screen. */
    approve: (outputs: PortOutput[]) => void;
    /** The Import click for this folder. */
    importFolder: (path: string) => void;
    /** Opens your lobby on this PC's network address (the host command). */
    play: () => void;
    /** Developer mode only: 1 server and 2 windows on this PC (the launch command). */
    test: () => void;
    stop: () => void;
    /** SD13: the running window back to this PC's own lobby. */
    home: () => void;
    /** P4.4: deletes the runtime and the prepared folder; saves only when the player chose it. */
    remove: (removeSaves: boolean) => void;
}

/** The Play step and the item page's Play: the running session with Stop, or Play (and the dev test). */
export function PortPlayControls({ view, phase, devMode, blocked = false, play, test, stop, home }: {
    view: PortView; phase: PortPhase; devMode: boolean;
    /** A check blocks use (local blocklist): Play stays off. */
    blocked?: boolean;
} & Pick<PortActions, 'play' | 'test' | 'stop'> & Partial<Pick<PortActions, 'home'>>) {
    const session = view.status.session;
    const ready = portReady(view);
    const busy = phase !== null;
    // SD13: the window is in a friend's lobby or on the menu; this PC's own lobby still runs.
    const away = session.kind === 'host' && (session.connection?.state === 'remote' || session.connection?.state === 'menu');
    if (session.running) return <div className="actions port-actions"><p role="status">{session.hostLost
        ? 'The session host ended. Stop the remaining game before playing again.'
        : phase === 'joining' ? portTexts.joining : <><b>{sessionLabel(session, view.lobbyHost)}</b> {sessionText(session)}</>}</p>
        <LocalLobbyRoster session={session}/>
        {away && home && <button className="btn btn-play" disabled={busy} onClick={home}>{phase === 'switching' ? portTexts.goingHome : portTexts.home}</button>}
        <button className="btn" disabled={phase === 'stopping'} onClick={stop}>{phase === 'stopping' ? 'Stopping…' : 'Stop'}</button></div>;
    return <div className="port-play">
        <div className="actions port-actions">
            <button className="btn btn-play" disabled={!ready || busy || blocked} onClick={play}>{phase === 'hosting' ? 'Opening lobby…' : 'Play'}</button>
            {devMode && <button className="btn" disabled={!ready || busy || blocked} onClick={test}>{phase === 'starting' ? 'Starting…' : 'Test on this PC (2 windows)'}</button>}
            {phase === 'joining' && <p role="status">Joining your friend…</p>}
            {!ready && <p className="hint">Finish the steps above to play.</p>}
        </div>
        <ul className="list port-line">
            <li>Play opens your lobby and your game window. Open CUSTOM GAMES in it to start the match. Invite friends on the same network to join.</li>
            {!onMac() && <li>Windows may ask to allow <code>t6-session</code> through the firewall. Allow it on private networks so friends can join. Windows asks once: nosblox runs its BO2Rust server from one fixed path, so updates do not ask again.</li>}
            {devMode && <li>The test starts 1 server and 2 game windows on this PC that join each other. Stop ends all three.</li>}
        </ul>
    </div>;
}

/**
 * The game files step: the folder in use (found by detection or chosen before) with Change, or
 * Locate when none is found. The check is port-status's: it names each missing file.
 */
function GameFilesStep({ view, actions, repair }: { view: PortView; actions: Pick<PortActions, 'saveFolder' | 'pickFolder'>; repair: boolean }) {
    const { status, folders } = view;
    const found = status.content.gameDir !== null && status.content.missing.length === 0;
    const [changing, setChanging] = useState(false);
    const canRelink = !repair && (found || (folders.gameDir !== null && status.content.gameDir === null));
    const relink = <FolderField key="relink" label="New Black Ops II folder" kind="gameDir" initial="" pick={actions.pickFolder} relink
        save={async (kind, path) => { await actions.saveFolder(kind, path, true); setChanging(false); }}/>;
    const change = changing ? relink : <div className="actions"><button className="btn" onClick={() => setChanging(true)}>Relink moved folder</button></div>;
    const field = <FolderField key="setup" label="Black Ops II folder" kind="gameDir" initial={folders.gameDir ?? status.content.gameDir ?? ''} pick={actions.pickFolder}
        save={async (kind, path) => { await actions.saveFolder(kind, path); setChanging(false); }}/>;
    if (found) return <div className="req-text">
        <p>Using your Black Ops II files in <code>{plainPath(status.content.gameDir ?? '')}</code></p>
        {canRelink ? change : changing ? field : <div className="actions"><button className="btn" onClick={() => setChanging(true)}>Change folder</button></div>}
    </div>;
    if (canRelink) return <div className="req-text"><p>The previously saved Black Ops II folder is no longer available.</p>{change}</div>;
    return <div className="req-text">
        {status.content.gameDir === null
            ? <><p>nosblox did not find Black Ops II on this PC. Locate your game files: the folder that holds <code>zone</code>.</p>
                <p className="hint">{onMac() ? 'Copied from a Windows PC? Choose the copied “Call of Duty Black Ops II” folder.' : 'Steam keeps it in steamapps\\common\\Call of Duty Black Ops II.'}</p></>
            : <><p>These files are missing in <code>{plainPath(status.content.gameDir)}</code>:</p><ul className="list">{status.content.missing.map(file => <li key={file}><code>{file}</code></li>)}</ul><p className="hint">Choose the Black Ops II folder that holds them.</p></>}
        {field}
    </div>;
}

/** One step's body. Build, approval and import each keep their own click and say what it does. */
export function PortStepBody({ step, view, phase, devMode, facts, onHowChecks, actions, redo = false }: {
    step: PortStepKey; view: PortView; phase: PortPhase; devMode: boolean;
    /** Opened from a failed Play to fix this step: a done build or import still offers its click. */
    redo?: boolean;
    /** The check facts for the consent step; a blocking fact keeps approval and Play off. */
    facts: readonly CheckFact[];
    onHowChecks: () => void;
    actions: PortActions;
}) {
    const { status, folders } = view;
    const busy = phase !== null;
    const done = Object.fromEntries(portSteps(view).map(item => [item.id, item.done])) as Record<PortStepId, boolean>;
    switch (step) {
        case 'files': return <GameFilesStep view={view} actions={actions} repair={redo}/>;
        case 'built': return <div className="req-text">
            {phase === 'building' ? <p role="status">Building… This can take many minutes. You can keep using nosblox.</p>
                : done.built && !(redo && folders.source !== null) ? <p>BO2Rust <code>{status.runtime.rev.slice(0, 8)}</code> is built.</p>
                    : folders.source === null ? <><p>Choose your BO2Rust folder once. nosblox builds the pinned version from it.</p><FolderField label="BO2Rust folder" kind="source" initial="" save={actions.saveFolder} pick={actions.pickFolder}/></>
                        : <>
                            <p>From <code>{folders.source}</code></p>
                            <p>Build runs BO2Rust <code>{status.runtime.rev.slice(0, 8)}</code> build code from that folder and verifies the files it produces on this PC. It can take many minutes.</p>
                            <p className="hint">It needs Git, Rust, the Visual Studio C++ build tools and LLVM’s libclang on this PC. nosblox installs none of them; if one is missing, it says which and where to get it.</p>
                            <button className="btn btn-play" disabled={busy} onClick={actions.build}>{done.built ? failureTexts.buildAgain : 'Build'}</button>
                        </>}
        </div>;
        case 'approved': return <PortConsent view={view} phase={phase} facts={facts} onHowChecks={onHowChecks} approve={actions.approve}/>;
        case 'prepared': return <div className="req-text">
            {phase === 'importing' ? <p role="status">Importing and checking against your Black Ops 2 files… This can take a few minutes.</p>
                : done.prepared && redo ? <>
                    <p>{failureTexts.importAgain}</p>
                    <p className="hint">{failureTexts.importHint} <code>{folders.assetsDir}</code></p>
                    <ImportField busy={busy} chosen={actions.importFolder}/>
                </> : done.prepared ? <>
                    <p>Imported{status.prepared.seeded ? ' (seeded from your BO2Rust prepared files)' : ''}. It matches your Black Ops 2 files.</p>
                    {status.prepared.dropped.length > 0 && <p className="hint">Off in this folder: {status.prepared.dropped.map(droppedName).join(', ')}.</p>}
                </> : <>
                    {status.prepared.imported
                        ? <p className="warn-text">The imported folder is incomplete. Import a complete one.</p>
                        : <p>Make a prepared folder with BO2Rust’s <code>t6-prepare</code>, then import it. nosblox copies it into <code>{folders.assetsDir}</code> and checks it.</p>}
                    <p className="hint">Import copies the folder you enter into <code>{folders.assetsDir}</code>, then checks it against your Black Ops 2 files. It replaces the folder imported before, if any. The folder you chose is not changed.</p>
                    <ImportField busy={busy} chosen={actions.importFolder}/>
                </>}
        </div>;
        case 'play': return <PortPlayControls view={view} phase={phase} devMode={devMode} blocked={checksBlock(facts)} play={actions.play} test={actions.test} stop={actions.stop} home={actions.home}/>;
    }
}

/**
 * Runtime verification details and capability reports from port-status.
 */
export function PortConsent({ view, facts, onHowChecks }: {
    view: PortView; phase: PortPhase; facts: readonly CheckFact[]; onHowChecks: () => void; approve: (outputs: PortOutput[]) => void;
}) {
    const { status } = view;
    if (!status.runtime.built) return <p>Build BO2Rust to verify its runtime files.</p>;
    // Reports, diffs and evidence come from port-status only (verification-and-tips.md 2.7).
    const outputs = status.runtime.outputs;
    const files = outputs.map(file => ({ name: file.path, sha256: file.sha256 }));
    const views = reportViews(files, status.runtime.reports, status.runtime.diffs, status.runtime.unavailable);
    const blocked = readEvidence(status.evidence)?.level === 'blocked' || checksBlock(facts);
    return <div className="consent">
        <h3 className="consent-title">Runtime verification</h3>
        <p>Nosblox verifies the output hashes and checks the blocklist.</p>
        <ul className="list port-files">{outputs.map(file => { const shown = views.find(candidate => candidate.sha256 === file.sha256 && candidate.name === file.path); return <li key={file.path}><b>{file.path}</b> · {file.size.toLocaleString('en-US')} bytes<br/>SHA-256 <code>{file.sha256}</code>{shown && <ReportBlock view={shown}/>}</li>; })}</ul>
        {blocked && <p className="warn-text">{reportTexts.evidence.blockedNotice}</p>}
        <CheckPanel facts={facts} onHowChecks={onHowChecks} headingLevel={3}/>
    </div>;
}

/**
 * The port's Remove confirmation (ports-m4.md P4.4): what is deleted and what is kept. Saves are
 * kept unless the player ticks the box, which is off whenever the dialog opens; the confirm button
 * names the choice. Off while a session runs (the CLI refuses then too).
 */
export function PortRemoveBody({ running, phase, removeSaves, setRemoveSaves, confirm, cancel }: {
    running: boolean; phase: PortPhase; removeSaves: boolean; setRemoveSaves: (value: boolean) => void;
    confirm: (removeSaves: boolean) => void; cancel: () => void;
}) {
    const t = itemTexts.portRemove;
    return <>
        <h3>{t.deletesTitle}</h3><ul className="list">{t.deletes.map(line => <li key={line}>{line}</li>)}</ul>
        <h3>{t.keepsTitle}</h3><ul className="list">{t.keeps.map(line => <li key={line}>{line}</li>)}</ul>
        <label className="check"><input type="checkbox" checked={removeSaves} disabled={running || phase !== null} onChange={event => setRemoveSaves(event.target.checked)}/>{t.saves}</label>
        <p className="hint">{t.savesHint}</p>
        {running && <p className="warn-text">{t.running}</p>}
        <div className="actions"><button className="btn btn-danger" disabled={running || phase !== null} onClick={() => confirm(removeSaves)}>{phase === 'removing' ? t.removing : removeSaves ? t.confirmSaves : t.confirm}</button><button className="btn" onClick={cancel}>{t.cancel}</button></div>
    </>;
}

/** The port stepper: numbered steps on the left, the current step's body on the right. */
export function PortChecklist({ view, phase, problem, failure = null, notice, devMode = false, selected = null, onOpenStep, title = 'BO2Rust', facts = [], onHowChecks = () => {}, actions }: {
    view: PortView;
    phase: PortPhase;
    problem: PortProblem | null;
    /** What `problem` means when it ended a Play, Join or Test (`portFailure`). */
    failure?: PortFailure | null;
    /** Opens another step (a failure's action); without it the failure shows no action. */
    onOpenStep?: (step: PortFixStep) => void;
    notice: string;
    devMode?: boolean;
    /** The step to show; by default the first one not done. */
    selected?: PortStepKey | null;
    title?: string;
    facts?: readonly CheckFact[];
    onHowChecks?: () => void;
    actions: PortActions;
}) {
    const steps = portSetupSteps(view);
    const current = currentStep(steps, selected)!;
    const lastJoinFailed = !view.status.session.running && view.status.session.kind === 'join' && view.status.session.join?.state === 'failed';
    const shown = problem ? failure : lastJoinFailed ? joinFailure(view.status.session) : null;
    // The step that fixes the failure is the one on screen: no button to open it again.
    const open = onOpenStep && shown?.diagnosis.fix !== current.id ? onOpenStep : undefined;
    return <div className="port-setup">
        <SetupStepper title={title} steps={steps} current={current.id}>
            {problem && <PortFailureNotice text={problem.text} failure={shown} onFix={open}/>}
            {lastJoinFailed && !problem && <PortFailureNotice text={sessionText(view.status.session)} failure={shown} onFix={open}/>}
            {notice && <p className="port-notice" role="status">{notice}</p>}
            <PortStepBody step={current.id} view={view} phase={phase} devMode={devMode} facts={facts} onHowChecks={onHowChecks} actions={actions} redo={!!shown && shown.diagnosis.fix === current.id}/>
        </SetupStepper>
    </div>;
}

/** The running-session poll for a host without session events. */
export const RUNNING_POLL_MS = 5_000;
/** A slow fallback lets a page restart a watcher after a read failure. */
export const RUNNING_FALLBACK_MS = 30_000;
/** A join reports its outcome within seconds of the window opening, so the page reads it more often. */
export const JOINING_POLL_MS = 3_000;
/** With nothing running the page still notices a change made elsewhere, slowly. */
export const IDLE_POLL_MS = 30_000;

/**
 * The friend whose lobby the running window is in (SD13): the received BO2Rust invite whose join
 * address is the window's server (joinedLobby, replaced invites included), named as the friends
 * list names them. Null when none matches or the invite list cannot be read.
 */
export async function lobbyHostName(api: LauncherApi, session: PortSession): Promise<string | null> {
    const connection = session.connection;
    if (!session.running || session.kind !== 'host' || connection?.state !== 'remote' || !connection.server) return null;
    try {
        const [lists, social] = await Promise.all([api.getInvites(), api.getSocial().catch(() => null)]);
        const invite = joinedLobby(lists.received, session)?.invite;
        if (!invite) return null;
        const contact = social?.contacts.find(entry => entry.pubkey === invite.host);
        return contact ? contactName(contact) : shortNpub(invite.hostNpub);
    } catch { return null; }
}
/**
 * Status (2026-11-30, 24 GB Mac): the name stays while the window stays in that lobby. A lookup that
 * finds nobody (the invite list unreadable, or its invite expired) keeps the name already shown for
 * the same session and server, so the line never falls back to "a friend's lobby" mid-game.
 */
export function keptLobbyHost(found: string | null, session: PortSession, previous: PortView | null | undefined): string | null {
    if (found) return found;
    const before = previous?.status.session;
    const server = session.connection?.state === 'remote' ? session.connection.server : null;
    return server && before?.running && before.id === session.id && before.connection?.state === 'remote' && before.connection.server === server ? previous?.lobbyHost ?? null : null;
}

/** Where the port state remembers its last checklist for a package. */
export const portMemo = (id: string): string => `port:${id}`;

export type PortSetupState = ReturnType<typeof usePortSetup>;
/**
 * BO2Rust's state on its item page: port-status and folders (remembered between visits), the
 * running or last long action, and one function per CLI command. Off for every other package.
 * Long actions keep running after the page closes; their outcome then becomes a toast.
 */
export function usePortSetup(api: LauncherApi, id: string, notify: Notify, enabled: boolean) {
    // Read when the page opens; the switch lives in Settings.
    const [devMode] = useState(readDevMode);
    // A revisit shows the last checklist at once; port-status refreshes it (src/api/cache.ts).
    const [view, setView] = useState<PortView | null>(() => enabled ? recall<PortView>(api, portMemo(id)) ?? null : null);
    const viewRef = useRef(view); viewRef.current = view;
    const [checking, setChecking] = useState(enabled);
    const [loadError, setLoadError] = useState('');
    const [revision, setRevision] = useState(0);
    const [phase, setPhase] = useState<PortPhase>(() => { if (!enabled) return null; const task = api.portTask(id); return task?.running ? task.kind : null; });
    const [problem, setProblem] = useState<PortProblem | null>(null);
    const [failure, setFailure] = useState<PortFailure | null>(null);
    const [notice, setNotice] = useState('');
    const mounted = useRef(true);
    // An action this page waits for, whether it started it or found it running.
    const waiting = useRef(false);
    // Polling (2026-11-30): one read at a time. A request while one runs waits for it and then
    // reads once more (several requests make one read). A poll is quiet: it never shows
    // "Checking…" or disables Play; an action's refresh does until its fresh status arrives.
    const inflight = useRef<object | null>(null);
    const queued = useRef<'quiet' | 'visible' | null>(null);
    const quietNext = useRef(false);
    const request = (visible: boolean) => {
        if (visible) setChecking(true);
        if (inflight.current) { queued.current = visible || queued.current === 'visible' ? 'visible' : 'quiet'; return; }
        quietNext.current = !visible;
        setRevision(n => n + 1);
    };
    const refresh = () => request(true);
    const poll = () => request(false);
    const retry = () => { setLoadError(''); refresh(); };
    // The view came from port-status in this page's life, not from the remembered checklist.
    const fresh = useRef(false);
    // Keeps the last status on screen while it reloads, so actions never blank the page.
    useEffect(() => {
        if (!enabled) return;
        let current = true;
        const token = {};
        inflight.current = token;
        queued.current = null;
        const quiet = quietNext.current;
        quietNext.current = false;
        if (!quiet) setChecking(true);
        const generation = dataCache(api)?.dataGeneration() ?? 0;
        void Promise.all([api.getPortStatus(id), api.getPortFolders(id)]).then(async ([status, folders]) => {
            const found = await lobbyHostName(api, status.session);
            if (!current) return;
            const lobbyHost = keptLobbyHost(found, status.session, viewRef.current);
            // The name is remembered with the checklist: a revisit shows it at once (Status, 2026-11-30).
            remember(api, portMemo(id), { status, folders, lobbyHost } satisfies PortView, generation);
            fresh.current = true;
            setView({ status, folders, lobbyHost });
            setLoadError('');
        }, error => { if (current) setLoadError(portError(error).text); }).finally(() => {
            if (inflight.current !== token) return;
            inflight.current = null;
            if (!current) return;
            const next = queued.current;
            queued.current = null;
            if (next) { quietNext.current = next === 'quiet'; setRevision(n => n + 1); }
            else setChecking(false);
        });
        return () => { current = false; if (inflight.current === token) inflight.current = null; };
    }, [api, id, revision, enabled]);
    // An action elsewhere that changed data (the API's data generation moved on) re-reads. Other
    // screens' background refreshes do not: port-status reads always wait for fresh data, so
    // they never change it in the background, and re-reading on every one of them made
    // port-status run several times a second (Polling, 2026-11-30).
    useEffect(() => {
        const cache = enabled ? dataCache(api) : null;
        if (!cache) return;
        let seen = cache.dataGeneration();
        return cache.onDataChange(() => {
            const generation = cache.dataGeneration();
            if (generation === seen) return;
            seen = generation;
            refresh();
        });
    }, [api, enabled]);
    const finish = (kind: PortTaskKind, failure: string | null) => {
        waiting.current = false;
        api.clearPortTask(id);
        const outcome = portOutcome(kind, failure);
        setPhase(null);
        setNotice(outcome.notice);
        setProblem(outcome.problem);
        setFailure(outcome.problem ? portFailure(kind, failure) : null);
        refresh();
    };
    const adopt = (task: PortTask) => {
        waiting.current = true;
        setProblem(null);
        setFailure(null);
        setNotice('');
        setPhase(task.kind);
        void task.done.then(() => { if (mounted.current) finish(task.kind, task.error); });
    };
    useEffect(() => {
        mounted.current = true;
        if (!enabled) return () => { mounted.current = false; };
        // An action started before this page opened (a join starts from Invites): wait for it, or show how it ended.
        const task = api.portTask(id);
        if (task?.running) adopt(task);
        else if (task) finish(task.kind, task.error);
        // One that starts elsewhere while the page is open (a join from Invites) shows here too.
        const unsubscribe = api.onPortTask((taskId, started) => { if (taskId === id && !waiting.current) adopt(started); });
        return () => { mounted.current = false; unsubscribe(); };
    // Runs once per page; finish and adopt only read stable values.
    }, [enabled]);
    const session = view?.status.session;
    const running = session?.running ?? false;
    const joining = running && session?.kind === 'join' && session.join?.state === 'joining';
    // No idle poll while an action runs (a build can take hours): its end re-reads anyway.
    const acting = phase !== null;
    // SL4 rule 2: the backend's session watcher says when the session started or ended, its window
    // moved or its lobby opened or closed; the page re-reads quietly at once.
    const evented = typeof api.onSessionChanged === 'function';
    useEffect(() => {
        if (!enabled) return;
        return api.onSessionChanged?.(() => poll());
    }, [api, enabled]);
    // Keep looking while idle for games opened outside the app. A running session
    // uses watcher events, including admission changes.
    useEffect(() => {
        if (!enabled || (!running && acting)) return;
        const period = !running ? IDLE_POLL_MS : evented ? RUNNING_FALLBACK_MS : joining ? JOINING_POLL_MS : RUNNING_POLL_MS;
        const timer = setInterval(poll, period);
        return () => clearInterval(timer);
    }, [enabled, running, joining, acting, evented]);
    // ui.state (debug): the page's phase and the status line it shows. Port fields only from a
    // fresh port-status, so the backend can compare them with its own look (state.discrepancy).
    const statusLine = session?.running ? `${sessionLabel(session, view?.lobbyHost)} ${sessionText(session)}` : problem?.text ?? (notice || (loadError ? `error: ${loadError}` : ''));
    useEffect(() => {
        if (!enabled) return;
        diagState({
            page: id, phase: phase ?? 'idle', status: statusLine,
            ...(fresh.current && session ? { port_running: session.running, port_window: session.connection?.state, port_session: session.id ?? undefined } : {}),
        });
    }, [enabled, id, phase, statusLine, session?.running, session?.connection?.state, session?.id]);
    /** ui.action for a page button; returns the op the backend command logs with. */
    const act = (name: string) => diagAction(name, { page: id });
    const start = (kind: PortTaskKind, work: () => Promise<unknown>) => {
        waiting.current = true;
        setProblem(null);
        setFailure(null);
        setNotice('');
        setPhase(kind);
        void work().then(() => null, (error: unknown) => messageOf(error)).then(failure => {
            if (mounted.current) return finish(kind, failure);
            // The page closed meanwhile: say how it ended. Reopening the page shows it too.
            const outcome = portOutcome(kind, failure);
            if (outcome.problem) notify(`BO2Rust: ${outcome.problem.text}`, 'error');
            else if (kind === 'building') notify(outcome.notice || 'BO2Rust build is ready.', 'info');
        });
    };
    const actions: PortActions = {
        saveFolder: async (kind, path, verifyRelink) => { const op = act(`save-folder-${kind}`); await api.setPortFolder(id, kind, path, op, verifyRelink); setProblem(null); setFailure(null); refresh(); },
        ...(api.pickPortFolder && hasFolderPicker() ? { pickFolder: (kind: PortFolderKind) => { act(`pick-folder-${kind}`); return api.pickPortFolder!(id, kind); } } : {}),
        build: () => { const op = act('build'); start('building', () => api.preparePort(id, { confirmed: true, diagOp: op })); },
        approve: outputs => { const op = act('approve'); start('approving', () => api.preparePort(id, { confirmed: true, approve: outputs, diagOp: op })); },
        importFolder: path => { const op = act('import'); start('importing', () => api.importPrepared(id, path, { confirmed: true, diagOp: op })); },
        play: () => { const op = act('play'); start('hosting', () => api.hostPort(id, { confirmed: true, diagOp: op })); },
        test: () => { if (devMode) { const op = act('test'); start('starting', () => api.launchPort(id, { confirmed: true, diagOp: op })); } },
        stop: () => { const op = act('stop'); start('stopping', () => api.stopPort(id, op)); },
        home: () => { const op = act('back-to-my-lobby'); start('switching', () => api.switchPort(id, 'home', op)); },
        remove: removeSaves => { const op = act('remove'); start('removing', () => api.removePort(id, { confirmed: true, removeSaves, diagOp: op })); },
    };
    const observedSession = fresh.current && !checking && !loadError ? view?.status.session ?? null : null;
    return { view, observedSession, checking, loadError, phase, problem, failure, notice, devMode, retry, actions };
}

/** The port's setup section: a loading or error box until port-status answers, then the stepper. */
export function PortSection({ port, title, selected = null, onOpenStep, facts = [], onHowChecks }: {
    port: PortSetupState; title?: string; selected?: PortStepKey | null; onOpenStep?: (step: PortFixStep) => void; facts?: readonly CheckFact[]; onHowChecks?: () => void;
}) {
    if (!port.view) return <div className="panel port-setup">{port.loadError ? <div className="state-box error" role="alert"><p>{port.loadError}</p><button className="btn" onClick={port.retry}>Retry</button></div> : <div className="state-box" role="status"><span className="loading-dot"/>Checking BO2Rust…</div>}</div>;
    return <>
        {port.loadError && <div className="notice error" role="alert"><p>{port.loadError}</p></div>}
        <PortChecklist view={port.view} phase={port.phase} problem={port.problem} failure={port.failure} notice={port.notice} devMode={port.devMode} selected={selected} onOpenStep={onOpenStep} title={title} facts={facts} onHowChecks={onHowChecks} actions={port.actions}/>
    </>;
}
