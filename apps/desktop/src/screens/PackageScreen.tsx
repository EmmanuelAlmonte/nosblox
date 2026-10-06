import { useEffect, useId, useRef, useState } from 'react';
import type { Component, InstallPlan, LauncherApi, LauncherPackage, PrimaryAction, ProgressStep } from '../api/types';
import { missingGameMessage, primaryAction } from '../api/policy';
import { Cover } from '../components/Cover';
import { Badge, Dialog, messageOf, Status, useLoad } from '../components/shared';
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

export function PackageScreen({ api, id, revision, autoPlay, back, invite, tip, refresh, notify }: {
    api: LauncherApi;
    id: string;
    revision: number;
    autoPlay: boolean;
    back: () => void;
    invite: () => void;
    tip: () => void;
    refresh: () => void;
    notify: (message: string) => void;
}) {
    const [load, retry] = useLoad(() => api.getPackage(id), `${id}-${revision}`);
    const [plan, setPlan] = useState<InstallPlan | null>(null);
    const [planning, setPlanning] = useState(false);
    const [progress, setProgress] = useState<ProgressStep | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [removeOpen, setRemoveOpen] = useState(false);
    const [removeState, setRemoveState] = useState(false);
    const [approval, setApproval] = useState(false);
    const [manual, setManual] = useState<Component | null>(null);
    const [verification, setVerification] = useState('');
    const [manualBusy, setManualBusy] = useState(false);
    const blockedReasonId = useId();
    const played = useRef(false);
    const requirements = useRef<HTMLDivElement>(null);
    const mounted = useRef(true);
    const planFocus = useRef<HTMLElement | null>(null);
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
    const pkg = load.status === 'ready' ? load.data : null;
    const run = async (stream: AsyncIterable<ProgressStep>, thenLaunch = false) => {
        setBusy(true);
        setError('');
        try {
            let last: ProgressStep | null = null;
            for await (const step of stream) {
                last = step;
                if (mounted.current)
                    setProgress(step);
            }
            if (thenLaunch && last?.state === 'installed')
                for await (const step of api.launch(id))
                    if (mounted.current)
                        setProgress(step);
        }
        catch (e) {
            if (mounted.current)
                setError(messageOf(e));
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
            await run(api.launch(id));
            return;
        }
        if (target.state === 'playing') {
            notify('Already playing.');
            return;
        }
        setPlanning(true);
        setApproval(false);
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
    useEffect(() => {
        if (autoPlay && pkg && !played.current) {
            played.current = true;
            void play(pkg);
        }
    });
    const choose = async () => {
        if (!manual)
            return;
        setManualBusy(true);
        setError('');
        try {
            const checked = await api.importManualFile(manual.id);
            setVerification(`${checked.title}: File checked.`);
            setManual(null);
            refresh();
        }
        catch (e) {
            setError(messageOf(e));
        }
        finally {
            setManualBusy(false);
        }
    };
    const state = progress?.state ?? pkg?.state;
    const playing = state === 'playing';
    const action = pkg ? primaryAction({ ...pkg, state: state ?? pkg.state }) : null;
    const hasDriftNotice = pkg?.state === 'drift-blocked' && pkg.trust !== 'Blocked';
    return <section><button className="btn back" onClick={back}>← Discover</button><Status state={load} retry={retry}/>
    {pkg && <>
      <div className="game-hero"><Cover games={pkg.games} port={pkg.kind === 'port'} lazy={false}/></div>
      <div className="game-head"><div><div className="row"><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge>{pkg.maturity && <Badge>{pkg.maturity}</Badge>}{pkg.multiplayer && <Badge>Multiplayer</Badge>}<Badge kind={pkg.trust === 'Blocked' ? 'bad' : pkg.trust === 'Unverified' ? 'warn' : 'ok'}>{pkg.trust}</Badge>{pkg.isLocal && <Badge>Local</Badge>}</div><h1 className="display">{pkg.displayTitle}</h1><div className="meta">by {pkg.author}{pkg.repo && ` · ${pkg.repo}`} · version {pkg.version} · {pkg.licence}</div></div><div className="game-action-box"><div className="actions">{action && <PackagePrimaryAction action={action} driftBlocked={hasDriftNotice} reasonId={blockedReasonId} busy={busy} planning={planning} onClick={() => { if (action.kind === 'get-game') { requirements.current?.focus(); requirements.current?.scrollIntoView({ block: 'center' }); } else void play(pkg); }}/>}<button className="btn" onClick={invite}>Invite</button><button className="btn btn-zap" onClick={tip}>ϟ Tip creators</button></div><progress max="100" value={progress?.percent ?? (playing ? 100 : 0)} aria-label="Install and session progress"/><div className="status-line" role="status">{progress?.message ?? (state === 'recovered' ? 'Recovered after a reboot. Ready to play.' : state === 'rolled-back' ? 'Install failed and was rolled back. Every original file is in place.' : playing ? 'Playing' : 'Uninstall puts every file back.')}</div></div></div>
      {error && <div className="notice error" role="alert">{error}</div>}
      {pkg.state === 'drift-blocked' && <div className="notice error" id={hasDriftNotice ? blockedReasonId : undefined}><b>Launch blocked: version mismatch</b><p>Skyrim updated after this install. Uninstall to restore, then resolve components for the new game version before reinstalling.</p></div>}
      {!pkg.gamePresent && <div className="notice warn-text" ref={requirements} tabIndex={-1}><b>Required game missing</b><p>{missingGameMessage(pkg)}</p></div>}
      {action?.kind === 'blocked' && !hasDriftNotice && <span className="package-blocked-reason" id={blockedReasonId}>{action.reason}</span>}
      {verification && <p className="toast" role="status">{verification}</p>}

      {pkg.id === 'skycraft' ? <div className="two"><div className="panel" ref={pkg.gamePresent ? requirements : undefined} tabIndex={-1}><h2>What you need</h2><div className="req"><span className={`ico ${pkg.gamePresent ? 'ico-ok' : 'ico-warn'}`}>{pkg.gamePresent ? '✓' : '!'}</span><div><b>Skyrim Special Edition</b><p>{pkg.gamePresent ? 'Found on Steam · version 1.7.104.0' : 'Required game missing'}</p></div></div>{pkg.components.map(component => <div className="req" key={component.id}><span className={`ico ${component.verified ? 'ico-ok' : 'ico-warn'}`}>{component.verified ? '✓' : '!'}</span><div className="req-text"><b>{component.title}</b><p>{component.verified ? 'File checked.' : component.instructions}</p></div><button className="small-btn" disabled={busy} onClick={() => setManual(component)}>{component.verified ? 'Choose again' : 'Choose file'}</button></div>)}<div className="req"><span className="ico">i</span><div><b>Minecraft account</b><p>Sign in with your Microsoft account in bundled Prism 11.1.1 on first launch.</p></div></div></div>
        <div className="panel"><h2>Before you play</h2><ul className="list"><li>Back up your Skyrim saves. Early mods can break them.</li><li>Budget about 3 GB of RAM for the hidden Minecraft.</li><li>Friends join your Minecraft world over SkyCraft’s link. Each keeps their own Skyrim.</li></ul><h2 className="subhead">What this mod’s code can do</h2><div className="cap"><p><b>Network.</b> Prism downloads Minecraft, Fabric and Java on first run. Code downloaded at runtime escapes install-time checks.</p><p><b>Start programs.</b> Launches its bundled Prism launcher. Prism also starts Minecraft.</p><p><b>Files.</b> Writes worlds and account data to %LOCALAPPDATA%\SkyCraft, and logs beside Skyrim’s SKSE logs. Worlds and saves are kept by default.</p></div></div></div> : pkg.kind === 'port' ? <div className="two"><div className="panel"><h2>Owned content</h2><p>{pkg.port?.ownedContent}</p><p className="hint">The native runtime uses your installed game content.</p><h2 className="subhead">Port build status</h2><p>{pkg.port?.build}</p><h3>Save location</h3><code>{pkg.port?.saveLocation}</code></div><div className="panel"><h2>Host and join roles</h2><h3>Host · server</h3><p>{pkg.port?.host}</p><h3>Join · client</h3><p>{pkg.port?.join}</p><p className="hint">{pkg.id === 'bo2rust' ? 'Host and join on this PC using loopback.' : 'Single-player port.'}</p>{pkg.isLocal && <><Badge kind="port">Local</Badge><p>Local package.</p></>}</div></div> : <div className="two"><div className="panel" ref={pkg.gamePresent ? requirements : undefined} tabIndex={-1}><h2>What you need</h2><p>{pkg.readiness}</p><p>{pkg.description}</p></div><div className="panel"><h2>Before you play</h2><p>Check this release’s requirements before playing.</p></div></div>}
      <div className="panel metadata"><h2>Release details</h2><div className="meta">Version: {pkg.version} · Licence: {pkg.licence}</div><label className="field">Archive sha256<code>{pkg.sha256 ?? 'Not provided'}</code></label>{['installed', 'playing', 'drift-blocked', 'recovered'].includes(pkg.state) && <button className="btn uninstall" disabled={busy} onClick={() => { setRemoveState(false); setRemoveOpen(true); }}>Uninstall</button>}</div>
    </>}
    {plan && <Dialog title={`Install ${pkg?.title ?? 'package'}`} onClose={() => setPlan(null)} restoreFocus={planFocus.current}><p>{pkg?.kind === 'port' ? 'Prepare the port runtime and assets in nosblox’s data folder. The original game stays in place.' : 'nosblox adds SkyCraft to your Skyrim Data folder. Manual SKSE and Address Library components are separate prerequisites.'}</p><div className="confirm-box"><h3>What will be added</h3><ul className="list">{plan.adds.map(path => <li key={path}><code>{path}</code></li>)}</ul><div><b>Nothing is overwritten.</b> {plan.overwrites.length} overwrite operations.</div><h3>External state</h3>{plan.externalState.map(path => <code key={path}>{path}</code>)}<h3>First launch</h3>{plan.firstLaunch.map(note => <div key={note}>{note}</div>)}</div><p>Uninstall puts every file back. Saves and runtime state are kept unless you choose otherwise.</p>{plan.missing.length > 0 && <p className="warn-text">{plan.missing.join(' and ')} still needed. Choose the files in What you need first.</p>}{plan.trustApprovalRequired && <label className="check"><input type="checkbox" checked={approval} onChange={e => setApproval(e.target.checked)}/>I approve this Unverified release version after reading its capabilities.</label>}<div className="actions"><button className="btn btn-play" disabled={plan.trustApprovalRequired && !approval} onClick={() => { const missing = plan.missing.length > 0; setPlan(null); if (missing) {
        requirements.current?.focus();
        requirements.current?.scrollIntoView({ block: 'center' });
    }
    else
        void run(api.install(id), true); }}>{plan.missing.length ? 'Go to requirements' : 'Install and play'}</button><button className="btn" onClick={() => setPlan(null)}>Cancel</button></div></Dialog>}
    {manual && <Dialog title={`Choose ${manual.title} file`} onClose={() => setManual(null)}><p>Choose the Nexus file for this game version.</p><div className="actions"><button className="btn btn-play" disabled={manualBusy} onClick={() => void choose()}>{manualBusy ? 'Checking…' : 'Use file'}</button><button className="btn" onClick={() => setManual(null)}>Cancel</button></div></Dialog>}
    {removeOpen && <Dialog title={`Uninstall ${pkg?.title ?? 'package'}?`} onClose={() => setRemoveOpen(false)}><p>{pkg?.kind === 'port' ? 'Remove the port runtime. Original game content and saves stay in place.' : 'Uninstall puts every file back. Your Skyrim saves and logs are kept.'}</p>{pkg?.kind === 'passthrough' && <><label className="check"><input type="checkbox" checked={removeState} onChange={e => setRemoveState(e.target.checked)}/>Also remove AppData\Local\SkyCraft</label><p className="hint">Off by default. That folder contains Minecraft worlds, account data and bundled Prism.</p></>}<div className="actions"><button className="btn" onClick={() => { setRemoveOpen(false); void run(api.uninstall(id, { removeExternalState: removeState })); }}>Confirm uninstall</button><button className="btn" onClick={() => setRemoveOpen(false)}>Cancel</button></div></Dialog>}
  </section>;
}
