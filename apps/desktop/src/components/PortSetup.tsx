import { useEffect, useId, useRef, useState } from 'react';
import type { LauncherApi, PortFolderKind, PortFolders, PortOutput, PortSession, PortStatus, PortTask, PortTaskKind } from '../api/types';
import { joinFailureText, plainPath, portError } from '../api/ports';
import { Dialog, messageOf, type Notify } from './shared';
import { dataCache, recall, remember } from '../api/cache';
import { readDevMode } from '../devMode';
import { ReportBlock } from './CapabilityReports';
import { consentShown, readEvidence, reportTexts, reportViews } from '../api/reports';
import './ports.css';
// The BO2Rust page (docs/design/ports-m4.md, slices 1 and 2): Play opens your lobby (the host
// command) and Stop ends it. Only unfinished setup steps show, with their fix. The one-PC
// two-window run is a test, shown only in Developer mode. Every fact comes from
// `nosblox port-status`; every action runs one CLI command.

export interface PortView { status: PortStatus; folders: PortFolders; }
export type PortStepId = 'files' | 'built' | 'approved' | 'prepared';
export interface PortStep { id: PortStepId; title: string; done: boolean; }
export type PortPhase = PortTaskKind | null;
export type PortProblem = { code: string | null; text: string };

export function portSteps({ status }: PortView): PortStep[] {
    return [
        { id: 'files', title: 'Black Ops 2 files found', done: status.content.gameDir !== null && status.content.missing.length === 0 },
        { id: 'built', title: 'Runtime built', done: status.runtime.built },
        { id: 'approved', title: 'Runtime approved', done: status.runtime.built && status.runtime.approved },
        { id: 'prepared', title: 'Prepared folder imported and verified', done: status.prepared.imported && status.prepared.complete },
    ];
}
export const portReady = (view: PortView): boolean => portSteps(view).every(step => step.done);
/** The checkbox applies to exactly these files; a new build clears it. */
export const outputsKey = (outputs: PortOutput[]): string => outputs.map(o => `${o.path}:${o.size}:${o.sha256}`).join('|');

/** Plain names for the receipt's dropped products; an unknown id is shown as it is. */
const droppedNames: Record<string, string> = {
    'client.skate_board': 'Skate 3 board (not Black Ops 2 content)',
    'server.script_host': 'Black Ops 2 game scripts',
};
export const droppedName = (id: string): string => Object.hasOwn(droppedNames, id) ? droppedNames[id]! : id;

/** The checklist itself shows a finished build, approval, import or start; only Stop needs a word. */
const doneText: Record<PortTaskKind, string> = { building: '', approving: '', importing: 'Imported and verified.', starting: '', hosting: '', joining: '', stopping: 'Stopped.' };
/** CLI codes that are join checks (SD7, JF3), shown with the join texts rather than the CLI's own words. */
const joinCodes = new Set(['INVITE_INVALID', 'REV_MISMATCH', 'PREPARED_MISMATCH', 'PREPARED_VERIFY_FAILED', 'PREPARED_INCOMPLETE', 'DIFFERENT_BUILD', 'NO_LAN_ADDRESS']);
/** What the page says when an action ends. A new build that needs approval is the expected next step, not an error. */
export function portOutcome(kind: PortTaskKind, failure: string | null): { notice: string; problem: PortProblem | null } {
    if (!failure) return { notice: doneText[kind], problem: null };
    const problem = portError(failure);
    if (kind === 'building' && problem.code === 'NATIVE_APPROVAL_REQUIRED')
        return { notice: 'Build finished. Check the files, then approve them.', problem: null };
    if (problem.code && joinCodes.has(problem.code)) return { notice: '', problem: { code: problem.code, text: joinFailureText(problem.code) } };
    return { notice: '', problem };
}

/** The running session's label: a join reads "Joined:" only once the host admitted it. */
export function sessionLabel(session: PortSession): string {
    if (session.kind === 'host') return 'In your lobby ·';
    if (session.kind === 'join') return session.join?.state === 'admitted' ? 'Joined:' : 'Joining:';
    return 'Running:';
}

/** One line for a running session, or for the join that ended last. */
export function sessionText(session: PortSession): string {
    const address = session.address ?? 'an unknown address';
    if (session.kind === 'host') return 'friends can join with an invite.';
    if (session.kind === 'join') {
        if (session.join?.state === 'admitted') return `Joined your friend's lobby at ${address}.`;
        if (session.join?.state === 'failed') return joinFailureText(session.join.failure);
        return `Connecting to your friend at ${address}… Building the world can take 1–2 minutes.`;
    }
    return '1 server and 2 game windows.';
}

function FolderField({ label, kind, initial, save }: { label: string; kind: PortFolderKind; initial: string; save: (kind: PortFolderKind, path: string) => Promise<void> }) {
    const [value, setValue] = useState(initial);
    const [saving, setSaving] = useState(false);
    const [error, setError] = useState('');
    const id = useId();
    const submit = async () => {
        setSaving(true);
        setError('');
        try { await save(kind, value.trim()); }
        catch (e) { setError(portError(e).text); }
        finally { setSaving(false); }
    };
    return <form className="port-folder" onSubmit={event => { event.preventDefault(); void submit(); }}>
        <label className="field" htmlFor={id}>{label}</label>
        <div className="port-folder-row"><input id={id} value={value} placeholder="C:\…" spellCheck={false} onChange={e => setValue(e.target.value)}/><button className="btn" type="submit" disabled={saving || !value.trim()}>{saving ? 'Saving…' : 'Save'}</button></div>
        {error && <p className="error-text" role="alert">{error}</p>}
    </form>;
}

/** Asks for the prepared folder BO2Rust's t6-prepare made; Import opens a confirmation. */
function ImportField({ busy, chosen }: { busy: boolean; chosen: (path: string) => void }) {
    const [value, setValue] = useState('');
    const id = useId();
    return <form className="port-folder" onSubmit={event => { event.preventDefault(); if (value.trim()) chosen(value.trim()); }}>
        <label className="field" htmlFor={id}>Prepared folder</label>
        <div className="port-folder-row"><input id={id} value={value} placeholder="C:\…" spellCheck={false} onChange={e => setValue(e.target.value)}/><button className="btn" type="submit" disabled={busy || !value.trim()}>Import</button></div>
    </form>;
}

function StepIcon({ done, number }: { done: boolean; number: number }) {
    return <span className={`ico ${done ? 'ico-ok' : ''}`} aria-hidden="true">{done ? '✓' : number}</span>;
}

export function PortChecklist({ view, phase, problem, notice, approved, setApproved, saveFolder, build, approve, importFolder, play, test, stop, devMode = false }: {
    view: PortView;
    phase: PortPhase;
    problem: PortProblem | null;
    notice: string;
    /** The "I approve" box is ticked for the files shown. */
    approved: boolean;
    setApproved: (value: boolean) => void;
    saveFolder: (kind: PortFolderKind, path: string) => Promise<void>;
    build: () => void;
    approve: () => void;
    /** Opens the import confirmation for this folder. */
    importFolder: (path: string) => void;
    /** Opens your lobby on this PC's network address (the host command). */
    play: () => void;
    /** Developer mode only: 1 server and 2 windows on this PC (the launch command). */
    test: () => void;
    stop: () => void;
    devMode?: boolean;
}) {
    const { status, folders } = view;
    const steps = portSteps(view);
    const [files, built, approval, prepared] = steps.map(step => step.done) as [boolean, boolean, boolean, boolean];
    const busy = phase !== null;
    const ready = portReady(view);
    const session = status.session;
    const running = session.running;
    const lastJoinFailed = !running && session.kind === 'join' && session.join?.state === 'failed';
    // Step 3 reads reports, diffs and evidence from port-status only (verification-and-tips.md 2.7).
    // Each file shows a capability list or a fixed sentence; the approval box needs every one on screen.
    const outputFiles = status.runtime.outputs.map(file => ({ name: file.path, sha256: file.sha256 }));
    const outputViews = reportViews(outputFiles, status.runtime.reports, status.runtime.diffs, status.runtime.unavailable);
    const blocked = readEvidence(status.evidence)?.level === 'blocked';
    const consent = consentShown(outputFiles, outputViews) && !blocked;
    const items = [
        <li className="req" key="files"><StepIcon done={files} number={1}/><div className="req-text"><b>{steps[0]!.title}</b>
            {files ? <p>Found in <code>{plainPath(status.content.gameDir ?? '')}</code></p> : <>
                {status.content.gameDir === null ? <p>Choose your Black Ops 2 folder.</p>
                    : <><p>Missing in <code>{plainPath(status.content.gameDir)}</code>:</p><ul className="list">{status.content.missing.map(file => <li key={file}><code>{file}</code></li>)}</ul></>}
                <FolderField label="Black Ops 2 folder" kind="gameDir" initial={folders.gameDir ?? ''} save={saveFolder}/>
            </>}
        </div></li>,
        <li className="req" key="built"><StepIcon done={built} number={2}/><div className="req-text"><b>{steps[1]!.title}</b>
            {phase === 'building' ? <p role="status">Building… This can take many minutes. You can keep using nosblox.</p>
                : built ? <p>BO2Rust <code>{status.runtime.rev.slice(0, 8)}</code> is built.</p>
                    : folders.source === null ? <><p>Choose your BO2Rust folder once. nosblox builds the pinned version from it.</p><FolderField label="BO2Rust folder" kind="source" initial="" save={saveFolder}/></>
                        : <><p>From <code>{folders.source}</code></p><button className="btn" disabled={busy} onClick={build}>Build</button></>}
        </div></li>,
        <li className="req" key="approved"><StepIcon done={approval} number={3}/><div className="req-text"><b>{steps[2]!.title}</b>
            {approval ? <p>You approved these files.</p> : !built ? <p>After the build.</p> : <>
                <p>These files will run on this PC:</p>
                <ul className="list port-files">{status.runtime.outputs.map(file => { const view = outputViews.find(candidate => candidate.sha256 === file.sha256 && candidate.name === file.path); return <li key={file.path}><b>{file.path}</b> · {file.size.toLocaleString('en-US')} bytes<br/>SHA-256 <code>{file.sha256}</code>{view && <ReportBlock view={view}/>}</li>; })}</ul>
                {blocked && <p className="warn-text">{reportTexts.evidence.blockedNotice}</p>}
                <label className="check"><input type="checkbox" checked={approved} disabled={busy || !consent} onChange={e => setApproved(e.target.checked)}/>I approve running these exact files</label>
                <p className="hint">Approval is your consent, not a safety check.</p>
                <button className="btn" disabled={!approved || !consent || busy || status.runtime.outputs.length === 0} onClick={approve}>{phase === 'approving' ? 'Approving…' : 'Approve'}</button>
            </>}
        </div></li>,
        <li className="req" key="prepared"><StepIcon done={prepared} number={4}/><div className="req-text"><b>{steps[3]!.title}</b>
            {phase === 'importing' ? <p role="status">Importing and checking against your Black Ops 2 files… This can take a few minutes.</p>
                : prepared ? <>
                    <p>Imported{status.prepared.seeded ? ' (seeded from your BO2Rust prepared files)' : ''}. It matches your Black Ops 2 files.</p>
                    {status.prepared.dropped.length > 0 && <p className="hint">Off in this folder: {status.prepared.dropped.map(droppedName).join(', ')}.</p>}
                </> : <>
                    {status.prepared.imported
                        ? <p className="warn-text">The imported folder is incomplete. Import a complete one.</p>
                        : <p>Make a prepared folder with BO2Rust’s <code>t6-prepare</code>, then import it. nosblox copies it into <code>{folders.assetsDir}</code> and checks it.</p>}
                    <ImportField busy={busy} chosen={importFolder}/>
                </>}
        </div></li>,
    ];
    // Only unfinished steps show, with their fix; finished ones are not shown.
    const open = items.filter((_, index) => !steps[index]!.done);
    return <div className="panel port-setup">
        {ready ? <h2>Play with friends</h2> : <><h2>Finish setting up</h2><ol className="port-steps">{open}</ol></>}
        {problem && <div className="notice error" role="alert"><p>{problem.text}</p></div>}
        {lastJoinFailed && !problem && <div className="notice error" role="alert"><p>{sessionText(session)}</p></div>}
        {notice && <p className="port-notice" role="status">{notice}</p>}
        <div className="actions port-actions">{running
            ? <><p role="status"><b>{sessionLabel(session)}</b> {sessionText(session)}</p><button className="btn" disabled={phase === 'stopping'} onClick={stop}>{phase === 'stopping' ? 'Stopping…' : 'Stop'}</button></>
            : <>
                <button className="btn btn-play" disabled={!ready || busy} onClick={play}>{phase === 'hosting' ? 'Opening lobby…' : 'Play'}</button>
                {devMode && <button className="btn" disabled={!ready || busy} onClick={test}>{phase === 'starting' ? 'Starting…' : 'Test on this PC (2 windows)'}</button>}
                {phase === 'joining' && <p role="status">Joining your friend…</p>}
                {!ready && <p className="hint">Finish the steps above to play.</p>}
            </>}
        </div>
        <p className="hint port-line">Play opens your lobby. Invite friends on the same network to join.</p>
    </div>;
}

export function PortBuildDialog({ view, confirm, cancel }: { view: PortView; confirm: () => void; cancel: () => void }) {
    return <Dialog title="Build BO2Rust?" onClose={cancel}>
        <p>nosblox builds BO2Rust <code>{view.status.runtime.rev.slice(0, 8)}</code> from <code>{view.folders.source}</code> into its own data folder.</p>
        <p>This runs BO2Rust’s build code on this PC. It can take many minutes.</p>
        <p className="hint">It needs Git, Rust, the Visual Studio C++ build tools and LLVM’s libclang on this PC. nosblox installs none of them; if one is missing, it says which and where to get it.</p>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Build</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}
export function PortPlayDialog({ confirm, cancel }: { confirm: () => void; cancel: () => void }) {
    return <Dialog title="Play BO2Rust?" onClose={cancel}>
        <ul className="list">
            <li>Opens your lobby and your game window. Open CUSTOM GAMES in it to start the match.</li>
            <li>Windows may ask to allow <code>t6-session</code> through the firewall. Allow it on private networks so friends can join.</li>
        </ul>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Play</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}
export function PortTestDialog({ confirm, cancel }: { confirm: () => void; cancel: () => void }) {
    return <Dialog title="Test on this PC?" onClose={cancel}>
        <p>Starts 1 server and 2 game windows on this PC that join each other. Stop ends all three.</p>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Start test</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}
export function PortImportDialog({ view, path, confirm, cancel }: { view: PortView; path: string; confirm: () => void; cancel: () => void }) {
    return <Dialog title="Import this prepared folder?" onClose={cancel}>
        <p>nosblox copies <code>{path}</code> into <code>{view.folders.assetsDir}</code>, then checks it against your Black Ops 2 files.</p>
        <p>It replaces the folder imported before, if any. The folder you chose is not changed.</p>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Import</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}
/** How often the page re-reads port-status while a session runs, to notice when it ends. */
export const RUNNING_POLL_MS = 10_000;
/** A join reports its outcome within seconds of the window opening, so the page reads it more often. */
export const JOINING_POLL_MS = 3_000;

/** Where PortSetup remembers its last checklist for a package. */
export const portMemo = (id: string): string => `port:${id}`;

export function PortSetup({ api, id, notify }: { api: LauncherApi; id: string; notify: Notify }) {
    // Read when the page opens; the switch lives in Settings.
    const [devMode] = useState(readDevMode);
    // A revisit shows the last checklist at once; port-status refreshes it (src/api/cache.ts).
    const [view, setView] = useState<PortView | null>(() => recall<PortView>(api, portMemo(id)) ?? null);
    const [loadError, setLoadError] = useState('');
    const [revision, setRevision] = useState(0);
    const [phase, setPhase] = useState<PortPhase>(() => { const task = api.portTask(id); return task?.running ? task.kind : null; });
    const [problem, setProblem] = useState<PortProblem | null>(null);
    const [notice, setNotice] = useState('');
    const [approvedKey, setApprovedKey] = useState('');
    const [dialog, setDialog] = useState<{ kind: 'build' | 'play' | 'test' } | { kind: 'import'; path: string } | null>(null);
    const mounted = useRef(true);
    // An action this page waits for, whether it started it or found it running.
    const waiting = useRef(false);
    const refresh = () => setRevision(n => n + 1);
    // Keeps the last status on screen while it reloads, so actions never blank the page.
    useEffect(() => {
        let current = true;
        const generation = dataCache(api)?.dataGeneration() ?? 0;
        void Promise.all([api.getPortStatus(id), api.getPortFolders(id)]).then(([status, folders]) => {
            if (!current) return;
            remember(api, portMemo(id), { status, folders }, generation);
            setView({ status, folders });
            setLoadError('');
        }, error => { if (current) setLoadError(portError(error).text); });
        return () => { current = false; };
    }, [api, id, revision]);
    // A background refresh that found different data, or an action that changed it, re-reads.
    useEffect(() => dataCache(api)?.onDataChange(refresh), [api]);
    const finish = (kind: PortTaskKind, failure: string | null) => {
        waiting.current = false;
        api.clearPortTask(id);
        const outcome = portOutcome(kind, failure);
        setPhase(null);
        setNotice(outcome.notice);
        setProblem(outcome.problem);
        refresh();
    };
    const adopt = (task: PortTask) => {
        waiting.current = true;
        setProblem(null);
        setNotice('');
        setPhase(task.kind);
        void task.done.then(() => { if (mounted.current) finish(task.kind, task.error); });
    };
    useEffect(() => {
        mounted.current = true;
        // An action started before this page opened (a join starts from Invites): wait for it, or show how it ended.
        const task = api.portTask(id);
        if (task?.running) adopt(task);
        else if (task) finish(task.kind, task.error);
        // One that starts elsewhere while the page is open (a join from Invites) shows here too.
        const unsubscribe = api.onPortTask((taskId, started) => { if (taskId === id && !waiting.current) adopt(started); });
        return () => { mounted.current = false; unsubscribe(); };
    // Runs once per page; finish and adopt only read stable values.
    }, []);
    const session = view?.status.session;
    const running = session?.running ?? false;
    const joining = running && session?.kind === 'join' && session.join?.state === 'joining';
    useEffect(() => {
        if (!running) return;
        const timer = setInterval(refresh, joining ? JOINING_POLL_MS : RUNNING_POLL_MS);
        return () => clearInterval(timer);
    }, [running, joining]);
    const start = (kind: PortTaskKind, work: () => Promise<unknown>) => {
        waiting.current = true;
        setProblem(null);
        setNotice('');
        setPhase(kind);
        void work().then(() => null, (error: unknown) => messageOf(error)).then(failure => {
            if (mounted.current) return finish(kind, failure);
            // The page closed meanwhile: say how it ended. Reopening the page shows it too.
            const outcome = portOutcome(kind, failure);
            if (outcome.problem) notify(`BO2Rust: ${outcome.problem.text}`, 'error');
            else if (kind === 'building') notify('BO2Rust is built. Open it to check and approve the files.', 'info');
        });
    };
    if (!view) return <div className="panel port-setup">{loadError ? <div className="state-box error" role="alert"><p>{loadError}</p><button className="btn" onClick={refresh}>Retry</button></div> : <div className="state-box" role="status"><span className="loading-dot"/>Checking BO2Rust…</div>}</div>;
    const key = outputsKey(view.status.runtime.outputs);
    const close = () => setDialog(null);
    return <>
        {loadError && <div className="notice error" role="alert"><p>{loadError}</p></div>}
        <PortChecklist view={view} phase={phase} devMode={devMode} problem={problem} notice={notice} approved={approvedKey === key && key !== ''} setApproved={value => setApprovedKey(value ? key : '')}
            saveFolder={async (kind, path) => { await api.setPortFolder(id, kind, path); setProblem(null); refresh(); }}
            build={() => setDialog({ kind: 'build' })}
            approve={() => { const outputs = view.status.runtime.outputs; setApprovedKey(''); start('approving', () => api.preparePort(id, { confirmed: true, approve: outputs })); }}
            importFolder={path => setDialog({ kind: 'import', path })}
            play={() => setDialog({ kind: 'play' })}
            test={() => setDialog({ kind: 'test' })}
            stop={() => start('stopping', () => api.stopPort(id))}/>
        {dialog?.kind === 'build' && <PortBuildDialog view={view} cancel={close} confirm={() => { close(); start('building', () => api.preparePort(id, { confirmed: true })); }}/>}
        {dialog?.kind === 'play' && <PortPlayDialog cancel={close} confirm={() => { close(); start('hosting', () => api.hostPort(id, { confirmed: true })); }}/>}
        {dialog?.kind === 'test' && devMode && <PortTestDialog cancel={close} confirm={() => { close(); start('starting', () => api.launchPort(id, { confirmed: true })); }}/>}
        {dialog?.kind === 'import' && <PortImportDialog view={view} path={dialog.path} cancel={close} confirm={() => { const path = dialog.path; close(); start('importing', () => api.importPrepared(id, path, { confirmed: true })); }}/>}
    </>;
}
