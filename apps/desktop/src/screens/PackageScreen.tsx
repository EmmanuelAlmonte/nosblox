import { useEffect, useId, useRef, useState } from 'react';
import type { InstallPlan, LauncherApi, LauncherPackage, PrimaryAction, ProgressStep, DeploymentState } from '../api/types';
import { missingGameMessage, primaryAction } from '../api/policy';
import { features, mockMode } from '../features';
import { inviteErrorMessage } from '../api/socialErrors';
import { inviteIdentityNote } from '../components/Invites';
import { Cover } from '../components/Cover';
import { Badge, Dialog, messageOf, Status, useLoad, type Notify, type ToastTone } from '../components/shared';
import { ComponentRows, ComponentSetupExtras, useComponentSetup } from '../components/ComponentSetup';
import { PortSetup } from '../components/PortSetup';
import { hasPortPage } from '../api/ports';
import { EvidenceList, PackageCapabilities, ReportBlock, ReportList, planViews } from '../components/CapabilityReports';
import { consentShown, evidenceTrust, readEvidence, reportTexts, reportViews } from '../api/reports';
import { MAX_RECIPIENTS } from '../api/zap';
import type { ZapRequest } from '../components/ZapDialog';
/** The download step of the plan dialog: runs `fetch`, then the dialog reads the plan again. */
export interface DownloadStep { start: () => void; busy: boolean; error: string; }
export function PackagePrimaryAction({ action, driftBlocked, reasonId, busy, planning, onClick }: {
    action: PrimaryAction;
    driftBlocked: boolean;
    reasonId: string;
    busy: boolean;
    planning: boolean;
    onClick: () => void;
}) {
    const blocked = action.kind === 'blocked';
    const label = action.kind === 'setup' ? 'Set up & play' : action.kind === 'get-game' ? `Get ${action.gameName}` : blocked ? driftBlocked ? 'Launch blocked' : 'Blocked' : action.kind === 'playing' ? 'Playing' : 'Play';
    return <button className={`btn ${blocked ? 'package-blocked-action' : 'btn-play'} ${action.kind === 'playing' ? 'is-playing' : ''}`} disabled={busy || planning || blocked || action.kind === 'playing'} aria-describedby={blocked ? reasonId : undefined} onClick={onClick}>{blocked ? label : busy ? 'Working…' : planning ? 'Planning…' : label}</button>;
}

/** Whether the plan dialog's main button may be pressed. Mock mode keeps its original rule. */
export function planReady(plan: InstallPlan, approval: boolean, downloadApproval: boolean, mock = mockMode): boolean {
    const consent = !(plan.trustApprovalRequired && !approval) && !(plan.downloadApprovalRequired && !downloadApproval);
    if (mock)
        return !(plan.trustApprovalRequired && !approval);
    // Missing requirements only lead back to What you need; installing needs every consent and a complete plan digest.
    return plan.missing.length > 0 || (consent && !!plan.digest);
}

/** The real CLI plan: every write, overwrite, external path and required approval, nothing summarised away. */
export function RealPlanDetails({ plan, approval, setApproval, downloadApproval, setDownloadApproval, download, pending = false }: {
    plan: InstallPlan;
    approval: boolean;
    setApproval: (value: boolean) => void;
    downloadApproval: boolean;
    setDownloadApproval: (value: boolean) => void;
    /** The download step, offered when a report is missing because its archive is not on this PC yet. */
    download?: DownloadStep;
    /** The plan is being read again after a download: no file state is on screen, so native consent stays off. */
    pending?: boolean;
}) {
    const downloads = plan.downloads ?? [];
    const native = plan.nativeApprovals ?? [];
    const kept = plan.keptInPlace ?? [];
    const notes = plan.componentNotes ?? [];
    // One state per file to approve: a capability list or a fixed sentence. Consent needs every one on screen.
    const nativeFiles = native.map(file => ({ name: file.name, sha256: file.sha256 }));
    const nativeViews = pending ? [] : reportViews(nativeFiles, plan.capabilityReports, plan.capabilityDiffs, plan.capabilityUnavailable);
    // A plan can succeed with a hash that only install refuses on the blocklist: nothing of it can be approved.
    const blocked = readEvidence(plan.evidence)?.level === 'blocked';
    const consent = consentShown(nativeFiles, nativeViews) && !blocked;
    const others = pending ? [] : planViews(plan).filter(view => !nativeFiles.some(file => file.sha256 === view.sha256));
    const needsDownload = downloads.length > 0 && [...nativeViews, ...others].some(view => view.needsDownload);
    const hasEvidence = plan.evidence !== undefined && plan.evidence !== null;
    const paths = (items: string[], empty: string) => items.length ? <ul className="list">{items.map(path => <li key={path}><code>{path}</code></li>)}</ul> : <p>{empty}</p>;
    return <><p>nosblox records every original file first, then writes exactly these files into your game folder. If any step fails, it rolls back.</p><div className="confirm-box"><h3>Game folder</h3><code>{plan.gameRoot ?? 'Not detected'}</code><h3>What will be added</h3>{paths(plan.adds, 'Nothing is added.')}<h3>What will be overwritten</h3>{paths(plan.overwrites, 'Nothing is overwritten.')}{kept.length > 0 && <><h3>Already installed, kept as they are</h3><p>These files already have the verified bytes. nosblox does not write them, does not own them and never removes them. Launch still checks the loader’s hash.</p>{paths(kept, '')}</>}{notes.length > 0 && <><h3>SKSE and Address Library files</h3><ul className="list">{notes.map(item => <li key={item.id}>{item.note}</li>)}</ul></>}<h3>External state</h3>{plan.externalState.length ? <ul className="list">{plan.externalState.map(item => <li key={item}>{item}</li>)}</ul> : <p>None.</p>}<h3>First launch</h3>{plan.firstLaunch.map(note => <div key={note}>{note}</div>)}{downloads.length > 0 && <><h3>Downloads</h3><ul className="list">{downloads.map(file => <li key={`${file.filename}-${file.sha256}`}><b>{file.filename}</b> · {file.size.toLocaleString('en-US')} bytes<br/>From <code>{file.source_url}</code><br/>SHA-256 <code>{file.sha256}</code></li>)}</ul></>}{native.length > 0 && <><h3>{reportTexts.panel.approveHeading}</h3><ul className="list report-files">{native.map(file => { const view = nativeViews.find(candidate => candidate.sha256 === file.sha256 && candidate.name === file.name); return <li key={`${file.name}-${file.sha256}`}><b>{file.name}</b> · {file.size.toLocaleString('en-US')} bytes<br/>SHA-256 <code>{file.sha256}</code><br/>From <code>{file.source}</code>{view && <ReportBlock view={view}/>}</li>; })}</ul></>}{pending && <p role="status">{reportTexts.state.pending}</p>}{others.length > 0 && <><h3>{reportTexts.panel.otherHeading}</h3><ReportList views={others}/></>}{hasEvidence && <><h3>{reportTexts.panel.checksHeading}</h3><EvidenceList evidence={plan.evidence}/></>}</div><p>Uninstall puts every file back. Saves and runtime state are kept unless you choose otherwise.</p>{plan.missing.length > 0 && <div className="warn-text"><b>Still needed before install</b><ul className="list">{plan.missing.map(item => <li key={item}>{item}</li>)}</ul><p>Check the files in What you need first.</p></div>}{plan.downloadApprovalRequired && <label className="check"><input type="checkbox" checked={downloadApproval} onChange={e => setDownloadApproval(e.target.checked)}/>I approve downloading exactly these files from these sources.</label>}{needsDownload && <div className="notice"><p>{reportTexts.downloadFirst}</p>{download && <button className="btn" disabled={!downloadApproval || download.busy || !plan.digest || plan.missing.length > 0} onClick={download.start}>{download.busy ? reportTexts.downloading : reportTexts.downloadButton}</button>}</div>}{download?.error && <p className="error-text" role="alert">{download.error}</p>}{blocked && <p className="warn-text">{reportTexts.evidence.blockedNotice}</p>}{plan.trustApprovalRequired && <label className="check"><input type="checkbox" checked={approval} disabled={!consent} onChange={e => setApproval(e.target.checked)}/>I approve running these exact native file hashes. Approval is consent, not a safety verdict.</label>}{plan.trustApprovalRequired && !consent && !blocked && <p className="hint">{reportTexts.panel.consentOff}</p>}</>;
}

export type Operation = 'install' | 'launch' | 'uninstall' | 'repair';
/** Final states that prove each operation succeeded (the APIs emit them only on success). */
const succeededIn: Record<Exclude<Operation, 'launch'>, DeploymentState[]> = { install: ['installed'], uninstall: ['restored'], repair: ['installed', 'restored'] };
/**
 * The toast for an operation that finished after its package screen closed, whose
 * inline progress and errors nobody saw. Success is claimed only from a final state
 * that proves it; anything else says to check. A launch reports only failures: when
 * its stream ends, the game's own window has already told the player what happened.
 */
export function backgroundResult(title: string, operation: Operation, outcome: { error: string } | { last: ProgressStep | null }): { message: string; tone: ToastTone } | null {
    if ('error' in outcome)
        return { message: `Couldn’t ${operation} ${title}. ${outcome.error}`, tone: 'error' };
    if (outcome.last?.state === 'rolled-back')
        return { message: `Couldn’t ${operation} ${title}. Every change was rolled back.`, tone: 'error' };
    if (operation === 'launch')
        return null;
    if (!outcome.last || !succeededIn[operation].includes(outcome.last.state))
        return { message: `The ${operation} of ${title} ended without confirming success. Open ${title} to check its state.`, tone: 'info' };
    switch (operation) {
        case 'install': return { message: `${title} is installed.`, tone: 'success' };
        case 'uninstall': return { message: `${title} is uninstalled.`, tone: 'success' };
        case 'repair': return { message: `Repair of ${title} finished.`, tone: 'success' };
    }
}

export function PackageScreen({ api, id, revision, autoPlay, back, backLabel = 'Discover', invite, tip, refresh, notify }: {
    api: LauncherApi;
    id: string;
    revision: number;
    autoPlay: boolean;
    back: () => void;
    /** The page Back returns to. */
    backLabel?: string;
    invite: () => void;
    /** Opens the tip dialog for this package; only a click on the Tip button calls it. */
    tip: (request: ZapRequest) => void;
    refresh: () => void;
    notify: Notify;
}) {
    const [load, retry] = useLoad(() => api.getPackage(id), `${id}-${revision}`, { api, memo: `package:${id}` });
    const [identity] = useLoad(async () => { try { return await api.getIdentity(); } catch (e) { throw new Error(inviteErrorMessage(e)); } }, revision);
    const [plan, setPlan] = useState<InstallPlan | null>(null);
    const [planning, setPlanning] = useState(false);
    const [progress, setProgress] = useState<ProgressStep | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [removeOpen, setRemoveOpen] = useState(false);
    const [removeState, setRemoveState] = useState(false);
    const [approval, setApproval] = useState(false);
    const [downloadApproval, setDownloadApproval] = useState(false);
    const [launchOpen, setLaunchOpen] = useState(false);
    const [repairOpen, setRepairOpen] = useState(false);
    const [rollback, setRollback] = useState(false);
    const [verification, setVerification] = useState('');
    const [evidenceOpen, setEvidenceOpen] = useState(false);
    const [downloading, setDownloading] = useState(false);
    const [downloadError, setDownloadError] = useState('');
    // The BO2Rust level and check list come from port-status; SkyCraft's come with its package (status --json).
    const [portStatus] = useLoad(() => hasPortPage(id) ? api.getPortStatus(id) : Promise.resolve(null), `${id}-${revision}`, { api, memo: `port-evidence:${id}` });
    const blockedReasonId = useId();
    const played = useRef(false);
    const requirements = useRef<HTMLDivElement>(null);
    const mounted = useRef(true);
    const planFocus = useRef<HTMLElement | null>(null);
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
    const loaded = load.status === 'ready' ? load.data : null;
    const state = progress?.state ?? loaded?.state;
    const playing = state === 'playing';
    // Manual prerequisites update in place (scan, drop or typed path) without reloading the page.
    const setup = useComponentSetup({
        api, components: loaded?.id === 'skycraft' ? loaded.components : [], resetKey: `${id}-${revision}`,
        enabled: loaded?.id === 'skycraft' && loaded.gamePresent && !busy && !playing && !loaded.sessionError && !loaded.interrupted && loaded.state !== 'drift-blocked',
    });
    const pkg = loaded && loaded.id === 'skycraft' ? { ...loaded, components: setup.components } : loaded;
    // Takes a factory so a synchronous refusal from the real API is shown as an error, not thrown.
    // Operations keep running after the screen closes; their outcome then becomes a toast.
    const run = async (open: () => AsyncIterable<ProgressStep>, operation: Operation, thenLaunch = false) => {
        const title = loaded?.title ?? id;
        let phase = operation;
        const away = (outcome: Parameters<typeof backgroundResult>[2]) => {
            const result = mounted.current ? null : backgroundResult(title, phase, outcome);
            if (result)
                notify(result.message, result.tone);
        };
        setBusy(true);
        setError('');
        try {
            let last: ProgressStep | null = null;
            for await (const step of open()) {
                last = step;
                if (mounted.current)
                    setProgress(step);
            }
            away({ last });
            // Mock only: the real API refuses an unconfirmed launch.
            if (thenLaunch && last?.state === 'installed') {
                phase = 'launch';
                for await (const step of api.launch(id))
                    if (mounted.current)
                        setProgress(step);
            }
        }
        catch (e) {
            away({ error: messageOf(e) });
            if (mounted.current) {
                setError(messageOf(e));
                // Real API: show the refreshed CLI status, not a stale start step.
                if (!mockMode)
                    setProgress(null);
            }
        }
        finally {
            if (mounted.current)
                setBusy(false);
            refresh();
        }
    };
    const play = async (target: LauncherPackage) => {
        planFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        setError('');
        if (primaryAction(target).kind === 'play') {
            if (mockMode)
                await run(() => api.launch(id), 'launch');
            else
                setLaunchOpen(true);
            return;
        }
        if (target.state === 'playing') {
            notify('Already playing.', 'info');
            return;
        }
        setPlanning(true);
        setApproval(false);
        setDownloadApproval(false);
        setDownloadError('');
        try {
            setPlan(await api.planInstall(id));
        }
        catch (e) {
            setError(messageOf(e));
        }
        finally {
            setPlanning(false);
        }
    };
    /**
     * The download step alone, so the reports can be shown before native consent. It is done
     * only when the command succeeded and a fresh plan lists no download; an error never counts.
     * Native approval is cleared: the player approves after reading the new reports.
     */
    const downloadFirst = async (reviewed: InstallPlan) => {
        if (!api.downloadFirst || !reviewed.digest || downloading)
            return;
        setDownloading(true);
        setDownloadError('');
        setApproval(false);
        try {
            await api.downloadFirst(id, { confirmed: true, expectPlan: reviewed.digest, approveDownload: true });
            const fresh = await api.planInstall(id);
            if (!mounted.current)
                return;
            // A dialog the player closed meanwhile stays closed.
            setPlan(current => current === reviewed ? fresh : current);
            setDownloadApproval(false);
            if (fresh.downloadApprovalRequired)
                setDownloadError(reportTexts.downloadNotDone);
        }
        catch (e) {
            if (mounted.current)
                setDownloadError(messageOf(e));
        }
        finally {
            if (mounted.current)
                setDownloading(false);
        }
    };
    useEffect(() => {
        // The BO2Rust page has its own Build and Play; opening it never starts anything.
        if (autoPlay && pkg && !played.current && !hasPortPage(pkg.id)) {
            played.current = true;
            void play(pkg);
        }
    });
    const action = pkg ? primaryAction({ ...pkg, state: state ?? pkg.state }) : null;
    const hasDriftNotice = pkg?.state === 'drift-blocked' && pkg.trust !== 'Blocked';
    const portPage = !!pkg && hasPortPage(pkg.id);
    const evidence = portPage ? (portStatus.status === 'ready' ? portStatus.data?.evidence : undefined) : pkg?.evidence;
    // The badge reads the level from the CLI's evidence: Blocked only for a hash on the local blocklist.
    const trust = pkg ? evidenceTrust(evidence, pkg.trust) : 'Unverified';
    const canTip = !!pkg && features.zapTips && pkg.tipRecipientCount >= 1 && pkg.tipRecipientCount <= MAX_RECIPIENTS;
    // The BO2Rust page keeps these inside its collapsed Details.
    const releaseDetails = pkg && <div className="panel metadata"><h2>Release details</h2><div className="meta">Version: {pkg.version} · Licence: {pkg.licence}</div><label className="field">Archive sha256<code>{pkg.sha256 ?? 'Not provided'}</code></label>{api.verify && ['installed', 'restored', 'recovered'].includes(pkg.state) && <button className="btn" disabled={busy} onClick={() => { setError(''); void api.verify!(id).then(setVerification).catch(e => setError(messageOf(e))); }}>Verify files</button>}{!pkg.sessionError && ['installed', 'playing', 'drift-blocked', 'recovered'].includes(pkg.state) && <button className="btn uninstall" disabled={busy} onClick={() => { setRemoveState(false); setRemoveOpen(true); }}>Uninstall</button>}</div>;
    return <section><button className="btn back" onClick={back}>{`← ${backLabel}`}</button><Status state={load} retry={retry}/>
    {pkg && <>
      <div className="game-hero"><Cover games={pkg.games} port={pkg.kind === 'port'} lazy={false}/></div>
      <div className="game-head"><div><div className="row"><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge>{pkg.maturity && <Badge>{pkg.maturity}</Badge>}{pkg.multiplayer && <Badge>Multiplayer</Badge>}<button className={`badge b-${trust === 'Blocked' ? 'bad' : trust === 'Unverified' ? 'warn' : 'ok'} badge-button`} aria-haspopup="dialog" aria-label={`${trust}: show what nosblox checked`} onClick={() => setEvidenceOpen(true)}>{trust}</button>{pkg.isLocal && <Badge>Local</Badge>}</div><h1 className="display">{pkg.displayTitle}</h1><div className="meta">by {pkg.author}{pkg.repo && ` · ${pkg.repo}`} · version {pkg.version}</div></div><div className="game-action-box"><div className="actions">{action && !portPage && <PackagePrimaryAction action={action} driftBlocked={hasDriftNotice} reasonId={blockedReasonId} busy={busy} planning={planning} onClick={() => { if (action.kind === 'get-game') { requirements.current?.focus(); requirements.current?.scrollIntoView({ block: 'center' }); } else void play(pkg); }}/>}{features.invites && identity.status === 'ready' && identity.data?.kind === 'local' && <button className="btn" onClick={invite}>Invite</button>}{canTip && <button className="btn btn-zap" onClick={() => tip({ target: { kind: 'package', packageId: pkg.id }, label: pkg.title })}>ϟ Tip creators</button>}</div>{features.invites && identity.status === 'ready' && inviteIdentityNote(identity.data) && <p className="hint">{inviteIdentityNote(identity.data)}</p>}{features.invites && identity.status === 'error' && <p className="error-text" role="alert">{identity.message}</p>}{!portPage && <><progress max="100" value={progress?.percent ?? (playing ? 100 : 0)} aria-label="Install and session progress"/><div className="status-line" role="status">{progress?.message ?? (state === 'recovered' ? 'Recovered after a reboot. Ready to play.' : state === 'rolled-back' ? 'Install failed and was rolled back. Every original file is in place.' : playing ? 'Playing' : 'Uninstall puts every file back.')}</div></>}</div></div>
      {error && <div className="notice error" role="alert">{error}</div>}
      {pkg.keptChanged && pkg.keptChanged.length > 0 && <div className="notice error"><b>Files changed after install</b><p>These files were already in your Skyrim folder before nosblox, so nosblox kept them and does not own them. They no longer match the verified version, so launch is blocked. Put the original files back, or reinstall the exact versions named in What you need.</p><ul className="list">{pkg.keptChanged.map(path => <li key={path}><code>{path}</code></li>)}</ul></div>}
      {pkg.state === 'drift-blocked' && <div className="notice error" id={hasDriftNotice ? blockedReasonId : undefined}><b>Launch blocked: version mismatch</b><p>Skyrim updated after this install. Uninstall to restore, then resolve components for the new game version before reinstalling.</p></div>}
      {pkg.sessionError && <div className="notice error"><b>Game session not verified</b><p>Play, Repair and Uninstall stay unavailable until the session is recovered. Close the game, then run <code>nosblox recover-sessions {pkg.id} --confirm-closed</code> in a terminal. Recovery is not available in this window.</p><p>{pkg.sessionError}</p></div>}
      {pkg.interrupted && !pkg.sessionError && api.repair && <div className="notice error"><b>Interrupted transaction</b><p>The last install or uninstall did not finish. Repair resumes it, or puts every original file back.</p><button className="btn" disabled={busy} onClick={() => { setRollback(false); setRepairOpen(true); }}>Repair</button></div>}
      {!pkg.gamePresent && <div className="notice warn-text" ref={requirements} tabIndex={-1}><b>Required game missing</b><p>{missingGameMessage(pkg)}</p></div>}
      {action?.kind === 'blocked' && !hasDriftNotice && <span className="package-blocked-reason" id={blockedReasonId}>{action.reason}</span>}
      {verification && <p className="toast" role="status">{verification}</p>}

      {pkg.id === 'skycraft' ? <div className="two"><div className="panel" ref={pkg.gamePresent ? requirements : undefined} tabIndex={-1}><h2>What you need</h2><div className="req"><span className={`ico ${pkg.gamePresent ? 'ico-ok' : 'ico-warn'}`}>{pkg.gamePresent ? '✓' : '!'}</span><div><b>Skyrim Special Edition</b><p>{pkg.gamePresent ? `Found on Steam · version ${pkg.gameVersion ?? '1.7.104.0'}` : 'Required game missing'}</p></div></div><ComponentRows setup={setup} disabled={busy}/>{pkg.components.length > 0 && <ComponentSetupExtras setup={setup}/>}<div className="req"><span className="ico">i</span><div><b>Minecraft account</b><p>Sign in with your Microsoft account in bundled Prism 11.1.1 on first launch.</p></div></div></div>
        <div className="panel"><h2>Before you play</h2><ul className="list"><li>Back up your Skyrim saves. Early mods can break them.</li><li>Budget about 3 GB of RAM for the hidden Minecraft.</li><li>Friends join your Minecraft world over SkyCraft’s link. Each keeps their own Skyrim.</li></ul><h2 className="subhead">What this mod’s code can do</h2><PackageCapabilities api={api} pkg={pkg}/></div></div> : portPage ? <div className="port-page"><PortSetup api={api} id={pkg.id} notify={notify}/></div> : pkg.kind === 'port' ? <div className="two"><div className="panel"><h2>Owned content</h2><p>{pkg.port?.ownedContent}</p><p className="hint">The native runtime uses your installed game content.</p><h2 className="subhead">Port build status</h2><p>{pkg.port?.build}</p><h3>Save location</h3><code>{pkg.port?.saveLocation}</code></div><div className="panel"><h2>Host and join roles</h2><h3>Host · server</h3><p>{pkg.port?.host}</p><h3>Join · client</h3><p>{pkg.port?.join}</p><p className="hint">{pkg.id === 'bo2rust' ? 'Host and join on this PC using loopback.' : 'Single-player port.'}</p>{pkg.isLocal && <><Badge kind="port">Local</Badge><p>Local package.</p></>}</div></div> : <div className="two"><div className="panel" ref={pkg.gamePresent ? requirements : undefined} tabIndex={-1}><h2>What you need</h2><p>{pkg.readiness}</p><p>{pkg.description}</p></div><div className="panel"><h2>Before you play</h2><p>Check this release’s requirements before playing.</p></div></div>}
      {!portPage && releaseDetails}
    </>}
    {repairOpen && api.repair && <Dialog title={`Repair ${pkg?.title ?? 'package'}?`} onClose={() => setRepairOpen(false)}><p>Resume finishes the interrupted install or uninstall. Roll back puts every original file back instead.</p><label className="check"><input type="checkbox" checked={rollback} onChange={e => setRollback(e.target.checked)}/>Roll back to the original files</label><div className="actions"><button className="btn" onClick={() => { setRepairOpen(false); void run(() => api.repair!(id, rollback, true), 'repair'); }}>Confirm repair</button><button className="btn" onClick={() => setRepairOpen(false)}>Cancel</button></div></Dialog>}
    {launchOpen && <Dialog title={`Launch ${pkg?.title ?? 'package'}?`} onClose={() => setLaunchOpen(false)}><p>Back up your saves. Prism may ask for sign-in and download Minecraft or Java.</p><label className="field">Reviewed command<code>{pkg?.launchCommand ?? 'Not installed'}</code></label><p>The game folder is the working directory. No additional arguments. nosblox checks the game and loader hashes before it starts anything.</p><div className="actions"><button className="btn btn-play" disabled={!pkg?.launchCommand} onClick={() => { setLaunchOpen(false); void run(() => api.launch(id, { confirmed: true }), 'launch'); }}>Confirm launch</button><button className="btn" onClick={() => setLaunchOpen(false)}>Cancel</button></div></Dialog>}
    {plan && <Dialog title={`Install ${pkg?.title ?? 'package'}`} onClose={() => setPlan(null)} restoreFocus={planFocus.current}>{mockMode ? <><p>{pkg?.kind === 'port' ? 'Prepare the port runtime and assets in nosblox’s data folder. The original game stays in place.' : 'nosblox adds SkyCraft to your Skyrim Data folder. Manual SKSE and Address Library components are separate prerequisites.'}</p><div className="confirm-box"><h3>What will be added</h3><ul className="list">{plan.adds.map(path => <li key={path}><code>{path}</code></li>)}</ul><div><b>Nothing is overwritten.</b> {plan.overwrites.length} overwrite operations.</div><h3>External state</h3>{plan.externalState.map(path => <code key={path}>{path}</code>)}<h3>First launch</h3>{plan.firstLaunch.map(note => <div key={note}>{note}</div>)}</div><p>Uninstall puts every file back. Saves and runtime state are kept unless you choose otherwise.</p>{plan.missing.length > 0 && <p className="warn-text">{plan.missing.join(' and ')} still needed. Check the files in What you need first.</p>}{planViews(plan).length > 0 && <div className="confirm-box"><h3>{reportTexts.panel.exampleHeading}</h3><ReportList views={planViews(plan)}/></div>}{plan.trustApprovalRequired && <label className="check"><input type="checkbox" checked={approval} onChange={e => setApproval(e.target.checked)}/>I approve this Unverified release version after reading its capabilities.</label>}</> : <RealPlanDetails plan={plan} approval={approval} setApproval={setApproval} downloadApproval={downloadApproval} setDownloadApproval={setDownloadApproval} pending={downloading} download={api.downloadFirst ? { start: () => void downloadFirst(plan), busy: downloading, error: downloadError } : undefined}/>}<div className="actions"><button className="btn btn-play" disabled={downloading || !planReady(plan, approval, downloadApproval)} onClick={() => { const missing = plan.missing.length > 0; setPlan(null); if (missing) {
        requirements.current?.focus();
        requirements.current?.scrollIntoView({ block: 'center' });
    }
    else
        void run(() => api.install(id, { confirmed: true, expectPlan: plan.digest ?? '', approveDownload: downloadApproval, approveNative: approval }), 'install', mockMode); }}>{plan.missing.length ? 'Go to requirements' : mockMode ? 'Install and play' : 'Confirm install'}</button><button className="btn" onClick={() => setPlan(null)}>Cancel</button></div></Dialog>}
    {evidenceOpen && pkg && <Dialog title={`${pkg.title}: ${trust}`} onClose={() => setEvidenceOpen(false)}><EvidenceList evidence={evidence}/><div className="actions"><button className="btn" onClick={() => setEvidenceOpen(false)}>Close</button></div></Dialog>}
    {removeOpen && <Dialog title={`Uninstall ${pkg?.title ?? 'package'}?`} onClose={() => setRemoveOpen(false)}><p>{pkg?.kind === 'port' ? 'Remove the port runtime. Original game content and saves stay in place.' : 'Uninstall puts every file back. Your Skyrim saves and logs are kept.'}</p>{pkg?.kind === 'passthrough' && <><label className="check"><input type="checkbox" checked={removeState} onChange={e => setRemoveState(e.target.checked)}/>Also remove AppData\Local\SkyCraft</label><p className="hint">Off by default. That folder contains Minecraft worlds, account data and bundled Prism.</p></>}<div className="actions"><button className="btn" onClick={() => { setRemoveOpen(false); void run(() => api.uninstall(id, { removeExternalState: removeState, confirmed: true }), 'uninstall'); }}>Confirm uninstall</button><button className="btn" onClick={() => setRemoveOpen(false)}>Cancel</button></div></Dialog>}
  </section>;
}
