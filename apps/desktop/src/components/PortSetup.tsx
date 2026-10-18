import { useEffect, useId, useRef, useState } from 'react';
import type { LauncherApi, PortFolderKind, PortFolders, PortOutput, PortStatus, PortTaskKind } from '../api/types';
import { portError } from '../api/ports';
import { Dialog, messageOf, type Notify } from './shared';
import './ports.css';
// The BO2Rust page (docs/design/ports-m4.md, slice 1): four checks, then Play and Stop.
// Every fact comes from `nosblox port-status`; every action runs one CLI command.

export interface PortView { status: PortStatus; folders: PortFolders; }
export type PortStepId = 'files' | 'built' | 'approved' | 'assets';
export interface PortStep { id: PortStepId; title: string; done: boolean; }
export type PortPhase = PortTaskKind | null;
export type PortProblem = { code: string | null; text: string };

export function portSteps({ status }: PortView): PortStep[] {
    return [
        { id: 'files', title: 'Black Ops 2 files found', done: status.content.gameDir !== null && status.content.missing.length === 0 },
        { id: 'built', title: 'Runtime built', done: status.runtime.built },
        { id: 'approved', title: 'Runtime approved', done: status.runtime.built && status.runtime.approved },
        { id: 'assets', title: 'Profile and transform files', done: status.assets.profile && status.assets.transform && status.assets.bound },
    ];
}
export const portReady = (view: PortView): boolean => portSteps(view).every(step => step.done);
/** The checkbox applies to exactly these files; a new build clears it. */
export const outputsKey = (outputs: PortOutput[]): string => outputs.map(o => `${o.path}:${o.size}:${o.sha256}`).join('|');

/** The checklist itself shows a finished build, approval or start; only Stop needs a word. */
const doneText: Record<PortTaskKind, string> = { building: '', approving: '', starting: '', stopping: 'Stopped.' };
/** What the page says when an action ends. A new build that needs approval is the expected next step, not an error. */
export function portOutcome(kind: PortTaskKind, failure: string | null): { notice: string; problem: PortProblem | null } {
    if (!failure) return { notice: doneText[kind], problem: null };
    const problem = portError(failure);
    if (kind === 'building' && problem.code === 'NATIVE_APPROVAL_REQUIRED')
        return { notice: 'Build finished. Check the files, then approve them.', problem: null };
    return { notice: '', problem };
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

function StepIcon({ done, number }: { done: boolean; number: number }) {
    return <span className={`ico ${done ? 'ico-ok' : ''}`} aria-hidden="true">{done ? '✓' : number}</span>;
}

export function PortChecklist({ view, phase, problem, notice, approved, setApproved, saveFolder, build, approve, check, play, stop }: {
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
    check: () => void;
    play: () => void;
    stop: () => void;
}) {
    const { status, folders } = view;
    const steps = portSteps(view);
    const [files, built, approval, assets] = steps.map(step => step.done) as [boolean, boolean, boolean, boolean];
    const busy = phase !== null;
    const running = status.session.running;
    const missingAssets = [!status.assets.profile && 'profile.json', !status.assets.transform && 'transform.json'].filter(Boolean) as string[];
    return <div className="panel port-setup">
        <h2>Set up BO2Rust</h2>
        <p className="hint">Runs on this PC only. nosblox only reads your Black Ops 2 folder.</p>
        <ol className="port-steps">
            <li className="req"><StepIcon done={files} number={1}/><div className="req-text"><b>{steps[0]!.title}</b>
                {files ? <p>Found in <code>{status.content.gameDir}</code></p> : <>
                    {status.content.gameDir === null ? <p>Choose your Black Ops 2 folder.</p>
                        : <><p>Missing in <code>{status.content.gameDir}</code>:</p><ul className="list">{status.content.missing.map(file => <li key={file}><code>{file}</code></li>)}</ul></>}
                    <FolderField label="Black Ops 2 folder" kind="gameDir" initial={folders.gameDir ?? ''} save={saveFolder}/>
                </>}
            </div></li>
            <li className="req"><StepIcon done={built} number={2}/><div className="req-text"><b>{steps[1]!.title}</b>
                {phase === 'building' ? <p role="status">Building… This can take many minutes. You can keep using nosblox.</p>
                    : built ? <p>BO2Rust <code>{status.runtime.rev.slice(0, 8)}</code> is built.</p>
                        : folders.source === null ? <><p>Choose your BO2Rust folder once. nosblox builds the pinned version from it.</p><FolderField label="BO2Rust folder" kind="source" initial="" save={saveFolder}/></>
                            : <><p>From <code>{folders.source}</code></p><button className="btn" disabled={busy} onClick={build}>Build</button></>}
            </div></li>
            <li className="req"><StepIcon done={approval} number={3}/><div className="req-text"><b>{steps[2]!.title}</b>
                {approval ? <p>You approved these files.</p> : !built ? <p>After the build.</p> : <>
                    <p>These files will run on this PC:</p>
                    <ul className="list port-files">{status.runtime.outputs.map(file => <li key={file.path}><b>{file.path}</b> · {file.size.toLocaleString('en-US')} bytes<br/>SHA-256 <code>{file.sha256}</code></li>)}</ul>
                    <label className="check"><input type="checkbox" checked={approved} disabled={busy} onChange={e => setApproved(e.target.checked)}/>I approve running these exact files</label>
                    <p className="hint">Approval is your consent, not a safety check.</p>
                    <button className="btn" disabled={!approved || busy || status.runtime.outputs.length === 0} onClick={approve}>{phase === 'approving' ? 'Approving…' : 'Approve'}</button>
                </>}
            </div></li>
            <li className="req"><StepIcon done={assets} number={4}/><div className="req-text"><b>{steps[3]!.title}</b>
                {assets ? <p>Both files found. They match.</p> : <>
                    <p>Copy <code>profile.json</code> and <code>transform.json</code> into this folder:</p>
                    <code className="port-path">{folders.assetsDir}</code>
                    {missingAssets.length > 0 ? <p>Missing: {missingAssets.join(' and ')}</p> : <p className="warn-text">These two files do not belong together. Copy the matching pair.</p>}
                    <button className="btn" disabled={busy} onClick={check}>Check again</button>
                </>}
            </div></li>
        </ol>
        {problem && <div className="notice error" role="alert"><p>{problem.text}</p></div>}
        {notice && <p className="port-notice" role="status">{notice}</p>}
        <div className="actions port-actions">{running
            ? <><p><b>Running:</b> 1 server and 2 game windows.</p><button className="btn" disabled={phase === 'stopping'} onClick={stop}>{phase === 'stopping' ? 'Stopping…' : 'Stop'}</button></>
            : <><button className="btn btn-play" disabled={!portReady(view) || busy} onClick={play}>{phase === 'starting' ? 'Starting…' : 'Play'}</button>{!portReady(view) && <p className="hint">Finish the steps above to play.</p>}</>}
        </div>
    </div>;
}

export function PortBuildDialog({ view, confirm, cancel }: { view: PortView; confirm: () => void; cancel: () => void }) {
    return <Dialog title="Build BO2Rust?" onClose={cancel}>
        <p>nosblox builds BO2Rust <code>{view.status.runtime.rev.slice(0, 8)}</code> from <code>{view.folders.source}</code> into its own data folder.</p>
        <p>This runs BO2Rust’s build code on this PC. It can take many minutes.</p>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Build</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}
export function PortPlayDialog({ confirm, cancel }: { confirm: () => void; cancel: () => void }) {
    return <Dialog title="Play BO2Rust?" onClose={cancel}>
        <p>Starts 1 server and 2 game windows on this PC.</p>
        <div className="actions"><button className="btn btn-play" onClick={confirm}>Play</button><button className="btn" onClick={cancel}>Cancel</button></div>
    </Dialog>;
}

/** How often the page re-reads port-status while a session runs, to notice when it ends. */
export const RUNNING_POLL_MS = 10_000;

export function PortSetup({ api, id, notify }: { api: LauncherApi; id: string; notify: Notify }) {
    const [view, setView] = useState<PortView | null>(null);
    const [loadError, setLoadError] = useState('');
    const [revision, setRevision] = useState(0);
    const [phase, setPhase] = useState<PortPhase>(() => { const task = api.portTask(id); return task?.running ? task.kind : null; });
    const [problem, setProblem] = useState<PortProblem | null>(null);
    const [notice, setNotice] = useState('');
    const [approvedKey, setApprovedKey] = useState('');
    const [dialog, setDialog] = useState<'build' | 'play' | null>(null);
    const mounted = useRef(true);
    const refresh = () => setRevision(n => n + 1);
    // Keeps the last status on screen while it reloads, so actions never blank the page.
    useEffect(() => {
        let current = true;
        void Promise.all([api.getPortStatus(id), api.getPortFolders(id)]).then(([status, folders]) => {
            if (!current) return;
            setView({ status, folders });
            setLoadError('');
        }, error => { if (current) setLoadError(portError(error).text); });
        return () => { current = false; };
    }, [api, id, revision]);
    const finish = (kind: PortTaskKind, failure: string | null) => {
        api.clearPortTask(id);
        const outcome = portOutcome(kind, failure);
        setPhase(null);
        setNotice(outcome.notice);
        setProblem(outcome.problem);
        refresh();
    };
    useEffect(() => {
        mounted.current = true;
        // An action started before this page opened: wait for it, or show how it ended.
        const task = api.portTask(id);
        if (task?.running) void task.done.then(() => { if (mounted.current) finish(task.kind, task.error); });
        else if (task) finish(task.kind, task.error);
        return () => { mounted.current = false; };
    // Runs once per page; finish only reads stable values.
    }, []);
    const running = view?.status.session.running ?? false;
    useEffect(() => {
        if (!running) return;
        const timer = setInterval(refresh, RUNNING_POLL_MS);
        return () => clearInterval(timer);
    }, [running]);
    const start = (kind: PortTaskKind, work: () => Promise<unknown>) => {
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
    return <>
        {loadError && <div className="notice error" role="alert"><p>{loadError}</p></div>}
        <PortChecklist view={view} phase={phase} problem={problem} notice={notice} approved={approvedKey === key && key !== ''} setApproved={value => setApprovedKey(value ? key : '')}
            saveFolder={async (kind, path) => { await api.setPortFolder(id, kind, path); setProblem(null); refresh(); }}
            build={() => setDialog('build')}
            approve={() => { const outputs = view.status.runtime.outputs; setApprovedKey(''); start('approving', () => api.preparePort(id, { confirmed: true, approve: outputs })); }}
            check={() => { setNotice(''); setProblem(null); refresh(); }}
            play={() => setDialog('play')}
            stop={() => start('stopping', () => api.stopPort(id))}/>
        {dialog === 'build' && <PortBuildDialog view={view} cancel={() => setDialog(null)} confirm={() => { setDialog(null); start('building', () => api.preparePort(id, { confirmed: true })); }}/>}
        {dialog === 'play' && <PortPlayDialog cancel={() => setDialog(null)} confirm={() => { setDialog(null); start('starting', () => api.launchPort(id, { confirmed: true })); }}/>}
    </>;
}
