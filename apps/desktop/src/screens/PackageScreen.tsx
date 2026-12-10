import { readCatalogRecords } from '../api/curator';
import { useEffect, useId, useRef, useState } from 'react';
import type { InstallConfirmation, InstallPlan, LauncherApi, LauncherPackage, ProgressStep, DeploymentState } from '../api/types';
import { missingGameMessage, primaryAction } from '../api/policy';
import { features, mockMode } from '../features';
import { inviteErrorMessage } from '../api/socialErrors';
import { inviteIdentityNote } from '../components/Invites';
import { LobbyInvites } from '../components/LobbyInvites';
import { LobbyActivity } from '../components/LobbyActivity';
import { LaunchTimeline, advanceLaunchTimeline, type LaunchAttempt } from '../components/LaunchTimeline';
import { Cover } from '../components/Cover';
import { Dialog, messageOf, Status, useLoad, type Notify, type ToastTone } from '../components/shared';
import { ComponentRows, ComponentSetupExtras, useComponentSetup } from '../components/ComponentSetup';
import { PortFailureNotice, PortRemoveBody, PortSection, joinFailure, portReady, sessionLabel, sessionText, usePortSetup, type PortStepKey } from '../components/PortSetup';
import type { PortFixStep } from '../components/portFailure';
import { ReleaseApprovalHistory, ReleaseRemoveBody, ReleaseRemoveFixedBody, ReleaseSection, useReleaseSetup, type ReleaseStepId } from '../components/ReleaseSetup';
import { releaseApproved } from '../api/release';
import type { ItemFlow } from '../router';
import { portTexts } from '../components/setup/setupTexts';
import { hasPortPage, plainPath } from '../api/ports';
import { onMac } from '../platform';
import { playShortcut } from '../playShortcut';
import { PackageCapabilities } from '../components/CapabilityReports';
import { reportTexts } from '../api/reports';
import { untrustedText } from '../api/socialMapping';
import { gameLookup } from '../api/fixtures';
import { MAX_RECIPIENTS } from '../api/zap';
import type { ZapRequest } from '../components/ZapDialog';
import { CheckChips, CheckPanel } from '../components/checks/CheckBadges';
import { checksBlock, deriveCheckFacts } from '../components/checks/checkFacts';
import { ConsentScreen } from '../components/setup/ConsentScreen';
import { SetupStepper, currentStep } from '../components/setup/SetupStepper';
import { installSteps, type InstallStepId } from '../components/setup/steps';
import { packageExtras } from '../components/setup/packageConfig';
import { itemTexts, releaseTexts, repairTexts, stepTexts } from '../components/setup/setupTexts';
import '../components/setup/stepper.css';
// The generic item page (hub redesign HX5): one page drawn from the package data, with one primary
// action that follows the state (Set up, Play, Fix or Blocked), secondary actions, what you'll
// need and what nosblox checked. Set up opens the stepper; its consent step is the one screen per
// new hash. Play of an unchanged approved hash is one click (D10): it still goes through the launch
// call, which checks the blocklist, drift and the loader hash before anything starts.

export type Operation = 'install' | 'launch' | 'uninstall' | 'repair';
export function GameCompatibilityTable({ requirements }: { requirements: NonNullable<LauncherPackage['gameRequirements']> }) {
    const roles = { host: 'Host game', companion: 'Companion game', 'content-source': 'Required game files' };
    return <>
        <table aria-label="Declared game version requirements">
            <thead><tr><th scope="col">Game</th><th scope="col">Used for</th><th scope="col">Listed versions</th></tr></thead>
            <tbody>{requirements.map(({ game, role, versions }, index) => <tr key={index}>
                <th scope="row"><bdi>{game}</bdi></th><td>{roles[role]}</td>
                <td><bdi>{versions.map(version => version === '*' ? 'No version pinned' : version).join(', ')}</bdi></td>
            </tr>)}</tbody>
        </table>
        <p className="hint">From this package's manifest. Missing version pins do not imply every version works. Setup still checks the required game files.</p>
    </>;
}
export function UninstallPreview({ counts }: { counts: NonNullable<LauncherPackage['uninstallPreview']> }) {
    return <section aria-label="Recorded uninstall preview">
        <h3>Recorded uninstall preview</h3>
        <ul className="list">
            <li>Remove package-added files: {counts.remove}</li>
            <li>Restore original files: {counts.restore}</li>
            <li>Keep files already present before setup: {counts.keep}</li>
        </ul>
        <p className="hint">These counts come from the saved install record. They exclude folders, optional external data and game-created additions. NosBlox checks current files again before changing anything.</p>
    </section>;
}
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

/** What the primary button does now. One per state; a blocked package offers only Remove. */
export type ItemPrimary = { kind: 'play' | 'setup' | 'fix' | 'stop' | 'playing' | 'checking' | 'retry' } | { kind: 'blocked'; reason: string } | { kind: 'ready'; reason: string };
/**
 * The primary action of a package with an install plan. `play` only for an unchanged approved
 * hash (primaryAction says play), with the launch command known in the real window and no kept
 * file changed; a new or changed hash is `setup`, which leads to the consent screen.
 */
export function itemPrimary(pkg: LauncherPackage, options: { blocked: boolean; canRepair: boolean; mock: boolean }): ItemPrimary {
    const action = primaryAction(pkg);
    // A blocklist entry or revocation blocks install and launch; Remove still works.
    if (options.blocked && action.kind !== 'playing') return { kind: 'blocked', reason: action.kind === 'blocked' ? action.reason : itemTexts.notices.listed };
    switch (action.kind) {
        case 'play':
            if ((pkg.keptChanged?.length ?? 0) > 0) return { kind: 'blocked', reason: itemTexts.notices.kept };
            // The real window launches only the command it can show under Details.
            if (!options.mock && !pkg.launchCommand) return { kind: 'blocked', reason: itemTexts.notices.noCommand };
            return { kind: 'play' };
        case 'setup': case 'get-game': return { kind: 'setup' };
        case 'playing': return { kind: 'playing' };
        case 'blocked':
            if (pkg.interrupted && !pkg.gameMissing && !pkg.sessionError && options.canRepair) return { kind: 'fix' };
            // A game update (drift): the fix is the guided steps on the page (HX7). Launch stays refused.
            if (pkg.state === 'drift-blocked' && !pkg.gameMissing && !pkg.sessionError && !pkg.interrupted && pkg.trust !== 'Blocked') return { kind: 'fix' };
            return { kind: 'blocked', reason: action.reason };
    }
}
export const primaryLabel = (primary: ItemPrimary): string => itemTexts.primary[primary.kind === 'setup' ? 'setUp' : primary.kind];

export function PackageScreen({ api, id, revision, autoPlay, flow = null, back, backLabel = 'Discover', invite, tip, refresh, notify, howChecks = () => {} }: {
    api: LauncherApi;
    id: string;
    revision: number;
    autoPlay: boolean;
    /** HX14: the step a link opens (an update's first step, a removal, a repair or an approval). It only opens it. */
    flow?: ItemFlow | null;
    back: () => void;
    /** The page Back returns to. */
    backLabel?: string;
    invite: () => void;
    /** Opens the tip dialog for this package; only a click on the Tip button calls it. */
    tip: (request: ZapRequest) => void;
    refresh: () => void;
    notify: Notify;
    /** Opens "How checks work". */
    howChecks?: () => void;
}) {
    const [load, retry] = useLoad(() => api.getPackage(id), `${id}-${revision}`, { api, memo: `package:${id}` });
    const [curatorLoad] = useLoad(async () => api.catalogShow ? api.catalogShow(id) : null, `${id}-${revision}`);
    const [identity] = useLoad(async () => { try { return await api.getIdentity(); } catch (e) { throw new Error(inviteErrorMessage(e)); } }, revision);
    const [setupOpen, setSetupOpen] = useState(false);
    const [selected, setSelected] = useState<InstallStepId | null>(null);
    // BO2Rust: the step the item page's Change / Locate opens (the game files step), else the first not done.
    const [portSelected, setPortSelected] = useState<PortStepKey | null>(null);
    const [plan, setPlan] = useState<InstallPlan | null>(null);
    const [planning, setPlanning] = useState(false);
    const planRequest = useRef(0);
    const [planError, setPlanError] = useState('');
    const [progress, setProgress] = useState<ProgressStep | null>(null);
    const [launchAttempt, setLaunchAttempt] = useState<LaunchAttempt | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const [removeOpen, setRemoveOpen] = useState(false);
    const [removeState, setRemoveState] = useState(false);
    const [repairOpen, setRepairOpen] = useState(false);
    const [rollback, setRollback] = useState(false);
    const [verification, setVerification] = useState('');
    const [checkingRuntime, setCheckingRuntime] = useState(false);
    const [downloading, setDownloading] = useState(false);
    const [downloadError, setDownloadError] = useState('');
    const [portRemoveOpen, setPortRemoveOpen] = useState(false);
    const [removeSaves, setRemoveSaves] = useState(false);
    const [releaseRemoveOpen, setReleaseRemoveOpen] = useState(false);
    const [releaseSelected, setReleaseSelected] = useState<ReleaseStepId | null>(null);
    const [updateOpen, setUpdateOpen] = useState(false);
    const flowDone = useRef(false);
    const portPage = hasPortPage(id);
    // BO2Rust's steps, checks and Play come from port-status; every other package has an install plan.
    const port = usePortSetup(api, id, notify, portPage);
    const played = useRef(false);
    const managedPlay = useRef({ started: false, pending: false });
    const mounted = useRef(true);
    const setupBack = useRef<HTMLButtonElement>(null);
    const setupTrigger = useRef<HTMLButtonElement>(null);
    const setupFocus = useRef<{ origin: 'primary' | 'other' | null; pending: 'primary' | 'back' | null }>({
        origin: null, pending: null,
    });
    const updateFix = useRef<HTMLElement>(null);
    const blockedReasonId = useId();
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
    useEffect(() => {
        const target = setupFocus.current.pending;
        if (!target) return;
        setupFocus.current.pending = null;
        const trigger = setupTrigger.current;
        if (target === 'primary' && trigger?.isConnected && !trigger.disabled
            && !trigger.closest('[hidden], [inert], [aria-hidden="true"]') && trigger.getClientRects().length
            && trigger.ownerDocument.defaultView?.getComputedStyle(trigger).visibility === 'visible') {
            trigger.focus();
            if (trigger.ownerDocument.activeElement === trigger) return;
        }
        setupBack.current?.focus();
    }, [setupOpen]);
    const loaded = load.status === 'ready' ? load.data : null;
    // A pinned release (HX11): its steps, checks and removal come from `release plan`.
    const releasePage = !portPage && loaded?.release === true;
    const release = useReleaseSetup(api, id, releasePage, loaded?.title ?? id);
    // Every entry but SkyCraft and BO2Rust is read through `release plan`, which refuses a revoked or
    // blocklisted pin. Removal never needs the plan, so it stays offered with fixed wording.
    const releaseFallback = load.status === 'error' && !portPage && id !== 'skycraft';
    const [fallbackOpen, setFallbackOpen] = useState(false);
    useEffect(() => {
        if (flow === 'remove' && releaseFallback && !flowDone.current) { flowDone.current = true; setFallbackOpen(true); }
    }, [flow, releaseFallback]);
    const state = progress?.state ?? loaded?.state;
    const playing = state === 'playing';
    // Manual files update in place (scan, drop or typed path) while the stepper is open; opening the page starts nothing.
    const setup = useComponentSetup({
        api, components: loaded && !portPage && !releasePage ? loaded.components : [], resetKey: `${id}-${revision}`,
        enabled: setupOpen && !!loaded && !portPage && !releasePage && loaded.gamePresent && !busy && !playing && !loaded.sessionError && !loaded.interrupted && loaded.state !== 'drift-blocked',
    });
    const pkg = loaded && !portPage && !releasePage ? { ...loaded, components: setup.components } : loaded;
    /**
     * Runs one lifecycle stream. Takes a factory so a synchronous refusal from the real API is
     * shown as an error, not thrown. Operations keep running after the screen closes; their
     * outcome then becomes a toast. Resolves to the last step, or null after an error.
     */
    const run = async (open: () => AsyncIterable<ProgressStep>, operation: Operation): Promise<ProgressStep | null> => {
        const title = loaded?.title ?? id;
        const away = (outcome: Parameters<typeof backgroundResult>[2]) => {
            const result = mounted.current ? null : backgroundResult(title, operation, outcome);
            if (result) notify(result.message, result.tone);
        };
        setBusy(true);
        setError('');
        setVerification('');
        let attempt: LaunchAttempt | null = operation === 'launch' && !mockMode
            ? { requestedAt: performance.now() } : null;
        setLaunchAttempt(attempt);
        const advance = (phase: 'command' | 'finished' | 'failed') => {
            if (!attempt || !mounted.current) return;
            attempt = advanceLaunchTimeline(attempt, phase, performance.now());
            setLaunchAttempt(attempt);
        };
        try {
            let last: ProgressStep | null = null;
            for await (const step of open()) {
                last = step;
                if (step.launchCommandStarted) advance('command');
                if (mounted.current) setProgress(step);
            }
            advance(last?.state === 'installed' ? 'finished' : 'failed');
            away({ last });
            return last;
        }
        catch (e) {
            advance('failed');
            away({ error: messageOf(e) });
            if (mounted.current) {
                setError(messageOf(e));
                // Real API: show the refreshed CLI status, not a stale start step.
                if (!mockMode) setProgress(null);
            }
            return null;
        }
        finally {
            if (mounted.current) setBusy(false);
            refresh();
        }
    };
    const loadPlan = async () => {
        const request = ++planRequest.current;
        const current = () => mounted.current && planRequest.current === request;
        setPlanning(true);
        setPlanError('');
        try { const next = await api.planInstall(id); if (current()) setPlan(next); }
        catch (e) { if (current()) setPlanError(messageOf(e)); }
        finally { if (current()) setPlanning(false); }
    };
    const openSetup = (origin: 'primary' | 'other' | null = null) => {
        if (!setupOpen) setupFocus.current = { origin, pending: origin ? 'back' : null };
        planRequest.current++; setPlanning(false); setError(''); setSelected(null); setPortSelected(null); setPlan(null); setPlanError(''); setDownloadError(''); setSetupOpen(true);
    };
    const openPortFiles = () => { openSetup('other'); setPortSelected('files'); };
    /** A failed Play's action: opens the setup step that fixes it, on this page. */
    const openPortStep = (step: PortFixStep) => { openSetup('other'); setPortSelected(step); };
    const closeSetup = () => {
        if (setupOpen) setupFocus.current.pending = setupFocus.current.origin === 'primary' ? 'primary' : 'back';
        planRequest.current++; setPlanning(false); setSetupOpen(false); setSelected(null); setPlan(null);
    };
    /** D10: one click, no dialog. The launch call itself checks the blocklist, drift and the loader hash. */
    const launch = () => {
        const play = managedPlay.current;
        if (!mounted.current || play.pending) return;
        play.started = true;
        play.pending = true;
        void run(() => api.launch(id, { confirmed: true }), 'launch').finally(() => { play.pending = false; });
    };
    /** The one consent click: one install call with exactly the confirmations of the plan on screen. */
    const agree = (confirmation: InstallConfirmation) => {
        setSelected('install');
        void run(() => api.install(id, confirmation), 'install').then(last => {
            if (!mounted.current) return;
            setPlan(null);
            // Installed: stay past the consent step while the package reloads, so the plan is not read again.
            if (last?.state === 'installed') { setSelected('play'); return; }
            setSelected(null);
            if (last?.state === 'rolled-back') setError(`${stepTexts.install.failed} ${itemTexts.status.rolledBack}`);
        });
    };
    /**
     * The download step alone, so the reports can be shown before native consent. It is done
     * only when the command succeeded and a fresh plan lists no download; an error never counts.
     */
    const downloadFirst = async (reviewed: InstallPlan) => {
        if (!api.downloadFirst || !reviewed.digest || downloading) return;
        const request = planRequest.current;
        const current = () => mounted.current && planRequest.current === request;
        setDownloading(true);
        setDownloadError('');
        try {
            await api.downloadFirst(id, { confirmed: true, expectPlan: reviewed.digest, approveDownload: true });
            if (!current()) return;
            const fresh = await api.planInstall(id);
            if (!current()) return;
            // A consent screen the player closed meanwhile stays closed.
            setPlan(current => current === reviewed ? fresh : current);
            if (fresh.downloadApprovalRequired) setDownloadError(reportTexts.downloadNotDone);
        }
        catch (e) { if (current()) setDownloadError(messageOf(e)); }
        finally { if (mounted.current) setDownloading(false); }
    };
    const remove = () => {
        const title = loaded?.title ?? id;
        setRemoveOpen(false);
        void run(() => api.uninstall(id, { removeExternalState: removeState, confirmed: true }), 'uninstall').then(last => {
            if (!mounted.current || !last) return;
            // "Restored" only from the final state that proves it.
            setVerification(last.state === 'restored' ? itemTexts.remove.restored(title) : itemTexts.remove.unconfirmed(title));
        });
    };
    const steps = pkg && !portPage && !releasePage ? installSteps({ ...pkg, state: state ?? pkg.state }) : [];
    const step = currentStep(steps, selected);
    const checkedArchive = step?.id === 'review' && setupOpen
        ? pkg?.components.find(component => component.id === setup.manualArchiveMatch && component.verified && component.cached) : undefined;
    // The consent step reads the plan when the player reaches it; opening the page reads nothing.
    useEffect(() => {
        if (setupOpen && step?.id === 'review' && !plan && !planning && !planError && !busy) void loadPlan();
    });
    const knownRecordHashes = new Set([pkg?.sha256, ...(plan?.downloads ?? []).map(d => d.sha256), ...(port.view?.status.runtime.outputs ?? []).map(o => o.sha256)].filter((h): h is string => typeof h === 'string'));
    const curatorRecords = readCatalogRecords(curatorLoad.status === 'ready' ? curatorLoad.data : null, knownRecordHashes);
    const facts = pkg ? deriveCheckFacts({ pkg, plan, port: port.view?.status ?? null, records: curatorRecords.records, recordsKnownHashes: curatorRecords.knownHashes, recordsUnreadable: curatorRecords.unreadable || curatorLoad.status === 'error' }) : [];
    const blocked = checksBlock(facts);
    const canRepair = !!api.repair;
    const portPrimary: ItemPrimary = blocked ? { kind: 'blocked', reason: itemTexts.notices.listed }
        : port.view?.status.session.running ? { kind: 'stop' }
            : !port.checking && port.loadError ? { kind: 'retry' }
                : port.checking || !port.view ? { kind: 'checking' }
                    : { kind: portReady(port.view) ? 'play' : 'setup' };
    const primary: ItemPrimary | null = !pkg ? null : portPage
        ? portPrimary
        : releasePage ? (blocked ? { kind: 'blocked', reason: itemTexts.notices.listed } : release.plan && releaseApproved(release.plan) ? { kind: 'ready', reason: releaseTexts.ready.noPlay } : { kind: 'setup' })
            : itemPrimary({ ...pkg, state: state ?? pkg.state }, { blocked, canRepair, mock: mockMode });
    // No local checkpoint or previous consent: only artifacts already reported by the native backend.
    const portStatus = port.view?.status;
    const canResumeSetup = !mockMode && primary?.kind === 'setup' && !releasePage && (portPage
        ? !!portStatus && ((portStatus.runtime.built && portStatus.runtime.outputs.length > 0)
            || (portStatus.prepared.imported && portStatus.prepared.complete))
        : (state === 'fresh' || state === 'restored') && !!loaded?.components.some(component => component.cached === true && component.verified));
    const onPrimary = () => {
        if (!primary || !pkg) return;
        if (primary.kind === 'setup') { setReleaseSelected(null); openSetup('primary'); }
        else if (primary.kind === 'play') { if (portPage) port.actions.play(); else launch(); }
        else if (primary.kind === 'stop') port.actions.stop();
        else if (primary.kind === 'retry') port.retry();
        else if (primary.kind === 'fix' && pkg.state === 'drift-blocked') { updateFix.current?.focus(); updateFix.current?.scrollIntoView?.({ block: 'center' }); }
        else if (primary.kind === 'fix') { setRollback(false); setRepairOpen(true); }
    };
    useEffect(() => {
        // From the Home hero: Play launches at once (D10), Set up opens the stepper. BO2Rust never starts on open.
        if (!autoPlay || played.current || managedPlay.current.started || portPage || releasePage || !loaded) return;
        played.current = true;
        // Decide from a fresh read, not from data remembered from an earlier visit.
        void api.getPackage(id).then(fresh => {
            // The item page may have accepted its own Play while this Home
            // read was pending, even if that launch has already finished.
            if (!mounted.current || managedPlay.current.started) return;
            const next = itemPrimary(fresh, { blocked: checksBlock(deriveCheckFacts({ pkg: fresh })), canRepair, mock: mockMode });
            if (next.kind === 'play') launch();
            else if (next.kind === 'setup') openSetup();
        }, () => undefined);
    });
    const extras = pkg ? packageExtras(pkg) : {};
    const canTip = !!pkg && features.zapTips && pkg.tipRecipientCount >= 1 && pkg.tipRecipientCount <= MAX_RECIPIENTS;
    // RV2: with the game gone, Remove is refused by the CLI (no detected installation), so it stays off until the game is back.
    const canRemove = !!pkg && !portPage && !releasePage && !pkg.sessionError && !pkg.gameMissing && ['installed', 'playing', 'drift-blocked', 'recovered'].includes(pkg.state);
    // P4.4: a port with a built runtime or an imported prepared folder; the dialog stays off while it runs.
    const canRemovePort = portPage && !!port.view && (port.view.status.runtime.built || port.view.status.prepared.imported);
    const portRunning = portPage && !!port.view?.status.session.running;
    // SD13: the running window is in a friend's lobby or on the menu; Back to my lobby sits next to Stop.
    const portSession = port.view?.status.session;
    const portAway = portRunning && portSession?.kind === 'host' && (portSession.connection?.state === 'remote' || portSession.connection?.state === 'menu');
    const canRemoveRelease = releasePage && !!release.plan?.remove.remove;
    const openPortRemove = () => { setRemoveSaves(false); setPortRemoveOpen(true); };
    // The update's first step is done once nothing of the old version is left to remove.
    const updateRemoved = portPage ? !canRemovePort : !canRemove;
    useEffect(() => {
        // HX14: a link's flow opens its first step once the facts it needs are read. It only opens a
        // dialog or a step; every change still needs its own click there (never autoPlay).
        if (!flow || flowDone.current || !loaded) return;
        if ((portPage && !port.view) || (releasePage && !release.plan)) return;
        flowDone.current = true;
        if (flow === 'repair') { if (loaded.interrupted && !loaded.gameMissing && api.repair) { setRollback(false); setRepairOpen(true); } }
        else if (flow === 'remove' && portPage) { if (canRemovePort) openPortRemove(); }
        else if (flow === 'remove' && releasePage) { if (canRemoveRelease) setReleaseRemoveOpen(true); }
        else if (flow === 'remove') { if (canRemove) { setRemoveState(false); setRemoveOpen(true); } }
        else if (flow === 'approve' && releasePage) { openSetup(); setReleaseSelected('review'); }
        else if (flow === 'update' && releasePage) { openSetup(); setReleaseSelected(null); }
        else if (flow === 'update') setUpdateOpen(true);
    });
    const primaryBusy = busy || planning || port.phase !== null;
    const primaryDisabled = primary?.kind === 'blocked' || primary?.kind === 'ready' || primary?.kind === 'playing' || primary?.kind === 'checking';
    const canFocusPlay = primary?.kind === 'play' && !primaryBusy;
    const canFocusSetupPlay = canFocusPlay && !playing;
    const portJoinFailed = portPage && !!port.view && !port.view.status.session.running && port.view.status.session.kind === 'join' && port.view.status.session.join?.state === 'failed';
    // LX5, SD13: while a confirmed join moves the window, the page must not read "In your lobby".
    const portProgress = !portPage ? '' : port.phase === 'joining' ? portTexts.joining
        : port.view?.status.session.running ? `${sessionLabel(port.view.status.session, port.view.lobbyHost)} ${sessionText(port.view.status.session)}` : '';
    const componentNames = pkg ? pkg.components.map(component => component.name ?? component.title).join(itemTexts.update.namesJoin) : '';
    const gameNames = pkg ? pkg.games.map(game => Object.hasOwn(gameLookup, game) ? gameLookup[game].name : game) : [];
    const kindLine = pkg ? [itemTexts.kind[pkg.kind], gameNames.length ? itemTexts.kindFor(gameNames.join(itemTexts.gamesJoin)) : '', extras.platforms ?? ''].filter(Boolean).join(' · ') : '';
    const portFilesFound = portPage && !!port.view && port.view.status.content.gameDir !== null && port.view.status.content.missing.length === 0;
    const gameOwned = (game: string, index: number) => portPage ? portFilesFound : pkg ? (pkg.ownedGameIds as string[]).includes(game) || (index === 0 && pkg.gamePresent && pkg.missingGameIds.length === 0) : false;

    const stepBody = (stepId: InstallStepId) => {
        if (!pkg) return null;
        switch (stepId) {
            case 'game': return pkg.gamePresent
                ? <p>{stepTexts.game.found(gameNames[0] ?? pkg.title, pkg.gameVersion ?? null)}</p>
                : <div className="notice warn-text"><p>{missingGameMessage(pkg)}</p><button className="btn" onClick={retry}>{stepTexts.game.checkAgain}</button></div>;
            case 'files': return <div className="panel setup-files"><p>{stepTexts.files.lead}</p><ComponentRows setup={setup} disabled={busy}/><ComponentSetupExtras setup={setup}/></div>;
            case 'review': return planError ? <div className="notice error" role="alert"><p>{planError}</p><button className="btn" onClick={() => void loadPlan()}>{stepTexts.install.tryAgain}</button></div>
                : !plan ? <div className="state-box" role="status"><span className="loading-dot"/>{itemTexts.primary.planning}</div>
                    : <ConsentScreen plan={plan} mock={mockMode} pending={downloading} busy={busy} facts={facts} onHowChecks={howChecks}
                        onAgree={agree} onGoBack={() => { planRequest.current++; setPlan(null); setSelected(null); setDownloadError(''); }} onNotNow={closeSetup}
                        download={api.downloadFirst ? { start: () => void downloadFirst(plan), busy: downloading, error: downloadError } : undefined}/>;
            case 'install': return <div className="setup-install"><progress max="100" value={progress?.percent ?? 0} aria-label={itemTexts.progressLabel}/><p className="status-line" role="status">{progress?.message ?? stepTexts.install.running}</p></div>;
            case 'play': return <div className="setup-play"><p>{state === 'recovered' ? itemTexts.status.recovered : stepTexts.play.ready}</p>
                {extras.beforePlay && <><h3>{stepTexts.play.before}</h3><ul className="list">{extras.beforePlay.map(line => <li key={line}>{line}</li>)}</ul></>}
                <div className="actions">{primary?.kind === 'play' || primary?.kind === 'playing'
                    ? <button className={`btn btn-play ${playing ? 'is-playing' : ''}`} disabled={busy || playing}
                        aria-keyshortcuts={canFocusSetupPlay ? playShortcut : undefined} data-play-shortcut={canFocusSetupPlay ? '' : undefined}
                        onClick={launch}>{playing ? itemTexts.primary.playing : busy ? itemTexts.primary.working : itemTexts.primary.play}</button>
                    : primary?.kind === 'blocked' ? <p className="warn-text">{primary.reason}</p>
                        : primary?.kind === 'setup' && <button className="btn" onClick={() => setSelected(null)}>{stepTexts.titles.review}</button>}</div>
                {canFocusSetupPlay && <p className="hint">{onMac() ? 'Option+4' : playShortcut} focuses Play.</p>}
            </div>;
        }
    };

    const launchTimeline = launchAttempt && !portPage && !releasePage && <LaunchTimeline attempt={launchAttempt}/>;

    return <section className="item-page"><button className="btn back" ref={setupBack} onClick={setupOpen ? closeSetup : back}>{setupOpen && pkg ? stepTexts.back(pkg.title) : itemTexts.back(backLabel)}</button><Status state={load} retry={retry}/>
    {releaseFallback && <div className="panel"><h2>{releaseTexts.remove.fallbackTitle}</h2><p>{releaseTexts.remove.fallbackLead}</p>
      {release.problem && <div className="notice error" role="alert"><p>{release.problem}</p></div>}
      {release.notice && <p role="status">{release.notice}</p>}
      <div className="actions"><button className="btn btn-danger" disabled={release.phase !== null} onClick={() => setFallbackOpen(true)}>{releaseTexts.remove.open}</button></div></div>}
    {fallbackOpen && releaseFallback && <Dialog title={releaseTexts.remove.title(id)} onClose={() => setFallbackOpen(false)}>
      <ReleaseRemoveFixedBody phase={release.phase} confirm={() => { setFallbackOpen(false); release.actions.remove(); }} cancel={() => setFallbackOpen(false)}/></Dialog>}
    {pkg && setupOpen && <>
        {error && <div className="notice error" role="alert"><p>{error}</p><p>{itemTexts.notices.refused}</p></div>}
        {portPage ? <PortSection port={port} title={pkg.title} selected={portSelected} onOpenStep={setPortSelected} facts={facts} onHowChecks={howChecks}/>
            : releasePage ? <ReleaseSection release={release} title={pkg.title} selected={releaseSelected} facts={facts} onHowChecks={howChecks}/>
            : step && <SetupStepper title={pkg.title} steps={steps} current={step.id}>
                {checkedArchive && <p className="status-line" role="status">Archive verified for {checkedArchive.name ?? checkedArchive.title}.</p>}
                {stepBody(step.id)}{launchTimeline}</SetupStepper>}
    </>}
    {pkg && !setupOpen && <>
      <div className="game-hero item-hero"><Cover games={pkg.games} port={pkg.kind === 'port' && !pkg.release} lazy={false}/></div>
      <div className="game-head item-head">
        <div className="item-title">
          <p className="item-kind">{kindLine}</p>
          <h1 className="display">{pkg.displayTitle}</h1>
          <div className="meta">by {pkg.author} · version {pkg.version}</div>
          <CheckChips facts={facts} limit={4}/>
        </div>
        <div className="game-action-box">
          <div className="actions">
            {primary && <button className={`btn ${primary.kind === 'blocked' ? 'package-blocked-action' : 'btn-play'} ${primary.kind === 'playing' ? 'is-playing' : ''}`}
                ref={primary.kind === 'setup' ? setupTrigger : undefined}
                disabled={primaryDisabled || (primaryBusy && primary.kind !== 'stop')}
                aria-busy={primary.kind === 'checking' || undefined}
                aria-keyshortcuts={canFocusPlay ? playShortcut : undefined}
                data-play-shortcut={canFocusPlay ? '' : undefined}
                aria-describedby={primary.kind === 'blocked' || primary.kind === 'ready' ? blockedReasonId : undefined}
                onClick={onPrimary}>{primaryDisabled ? primaryLabel(primary) : busy ? itemTexts.primary.working : port.phase === 'hosting' ? itemTexts.primary.opening : port.phase === 'stopping' ? itemTexts.primary.stopping : canResumeSetup ? itemTexts.primary.resumeSetup : primaryLabel(primary)}</button>}
            {portAway && <button className="btn btn-play" disabled={port.phase !== null} onClick={port.actions.home}>{port.phase === 'switching' ? portTexts.goingHome : portTexts.home}</button>}
            {features.invites && !releasePage && identity.status === 'ready' && identity.data?.kind === 'local' && <button className="btn" onClick={invite}>{itemTexts.secondary.invite}</button>}
            {canTip && <button className="btn btn-zap" onClick={() => tip({ target: { kind: 'package', packageId: pkg.id }, label: pkg.title })}>ϟ Tip creators</button>}
            {canRemove && <button className="btn btn-danger" disabled={busy} onClick={() => { setRemoveState(false); setRemoveOpen(true); }}>{itemTexts.secondary.remove}</button>}
            {canRemovePort && <button className="btn btn-danger" disabled={port.phase !== null} onClick={openPortRemove}>{itemTexts.secondary.remove}</button>}
            {canRemoveRelease && <button className="btn btn-danger" disabled={release.phase !== null} onClick={() => setReleaseRemoveOpen(true)}>{itemTexts.secondary.remove}</button>}
          </div>
          {canFocusPlay && <p className="hint">{onMac() ? 'Option+4' : playShortcut} focuses Play.</p>}
          {(primary?.kind === 'blocked' || primary?.kind === 'ready') && <p className="package-blocked-reason" id={blockedReasonId}>{primary.reason}</p>}
          {canResumeSetup && <p className="hint">{itemTexts.primary.resumeSetupHint}</p>}
          {features.invites && identity.status === 'ready' && inviteIdentityNote(identity.data) && <p className="hint">{inviteIdentityNote(identity.data)}</p>}
          {features.invites && identity.status === 'error' && <p className="error-text" role="alert">{identity.message}</p>}
          {releasePage && <div className="status-line" role="status">{release.notice}</div>}
          {launchTimeline}
          {!launchAttempt && !portPage && !releasePage && <><progress max="100" value={progress?.percent ?? (playing ? 100 : 0)} aria-label={itemTexts.progressLabel}/><div className="status-line" role="status">{progress?.message ?? (state === 'recovered' ? itemTexts.status.recovered : state === 'rolled-back' ? itemTexts.status.rolledBack : playing ? itemTexts.status.playing : itemTexts.status.idle)}</div></>}
          {portPage && <div className="status-line" role="status">{portProgress || port.notice}</div>}
        </div>
      </div>
      {error && <div className="notice error" role="alert"><p>{error}</p></div>}
      {releasePage && release.problem && <div className="notice error" role="alert"><p>{release.problem}</p></div>}
      {releasePage && release.loadError && <div className="notice error" role="alert"><p>{release.loadError}</p></div>}
      {releasePage && (release.plan || release.loadError) && <ReleaseApprovalHistory plan={release.loadError ? null : release.plan}/>}
      {updateOpen && <section className="notice update-fix" aria-labelledby="update-flow-title">
        <h2 id="update-flow-title">{itemTexts.updateFlow.title(pkg.version)}</h2>
        <p>{itemTexts.updateFlow.lead}</p>
        <ol className="update-steps">
          <li><b>{itemTexts.updateFlow.removeTitle}</b><p>{portPage ? itemTexts.updateFlow.removePort : itemTexts.updateFlow.remove}</p>
            {updateRemoved ? <p role="status">{itemTexts.updateFlow.removed}</p>
              : <button className="btn btn-danger" disabled={busy || port.phase !== null} onClick={() => { if (portPage) openPortRemove(); else { setRemoveState(false); setRemoveOpen(true); } }}>{itemTexts.updateFlow.removeButton}</button>}</li>
          <li><b>{itemTexts.updateFlow.reviewTitle}</b><p>{portPage ? itemTexts.updateFlow.reviewPort : itemTexts.updateFlow.review}</p>
            <button className="btn" disabled={!updateRemoved || busy || port.phase !== null} onClick={() => openSetup('other')}>{itemTexts.updateFlow.reviewButton}</button>
            {!updateRemoved && <p className="hint">{itemTexts.updateFlow.afterRemove}</p>}</li>
        </ol>
      </section>}
      {portPage && port.problem && <PortFailureNotice text={port.problem.text} failure={port.failure} onFix={portRunning ? undefined : openPortStep}/>}
      {portPage && port.loadError && <div className="notice error" role="alert"><p>{port.loadError}</p></div>}
      {portPage && !port.problem && portJoinFailed && port.view && <PortFailureNotice text={sessionText(port.view.status.session)} failure={joinFailure(port.view.status.session)} onFix={openPortStep}/>}
      {portPage && features.invites && <LobbyInvites api={api} notify={notify} session={port.view?.status.session ?? null}/>}
      {portPage && <LobbyActivity session={port.observedSession} identity={identity.status === 'ready' ? identity.data?.pubkey ?? null : null}/>}
      {portPage && port.view && portReady(port.view) && !port.view.status.session.running && <div className="panel port-play-info">
        <ul className="list">{portTexts.playLines.map(line => <li key={line}>{line}</li>)}{!onMac() && <li>{portTexts.firewallLine}</li>}{port.devMode && <li>{portTexts.testLine}</li>}</ul>
        {port.devMode && <div className="actions"><button className="btn" disabled={port.phase !== null || blocked} onClick={port.actions.test}>{port.phase === 'starting' ? portTexts.starting : portTexts.test}</button></div>}
      </div>}
      {pkg.keptChanged && pkg.keptChanged.length > 0 && <div className="notice error"><b>{itemTexts.notices.keptTitle}</b><p>{itemTexts.notices.kept}</p><ul className="list">{pkg.keptChanged.map(path => <li key={path}><code>{path}</code></li>)}</ul></div>}
      {pkg.gameMissing && !pkg.sessionError && !pkg.interrupted && <div className="notice error" role="alert"><b>{itemTexts.notices.vanishedTitle(gameNames[0] ?? 'The game')}</b><p>{itemTexts.notices.vanished(gameNames[0] ?? 'the game', pkg.title)}</p><button className="btn" disabled={busy} onClick={() => { refresh(); retry(); }}>{itemTexts.update.checkButton}</button></div>}
      {pkg.state === 'drift-blocked' && !pkg.gameMissing && !pkg.sessionError && !pkg.interrupted && <section className="notice update-fix" ref={updateFix} tabIndex={-1} aria-labelledby="update-fix-title">
        <h2 id="update-fix-title">{itemTexts.update.title(gameNames[0] ?? pkg.title, pkg.title, componentNames ? itemTexts.update.needs(componentNames) : itemTexts.update.needsFiles)}</h2>
        <p>{pkg.gameVersion && pkg.gameVersion !== 'Unknown' ? itemTexts.update.version(pkg.gameVersion) : itemTexts.update.versionUnknown}</p>
        <ol className="update-steps" aria-label={itemTexts.update.stepsLabel}>
          <li><b>{itemTexts.update.checkTitle}</b><p>{itemTexts.update.check}</p><button className="btn" disabled={busy} onClick={() => { refresh(); retry(); }}>{itemTexts.update.checkButton}</button></li>
          <li><b>{itemTexts.update.removeTitle(pkg.title)}</b><p>{itemTexts.update.remove}</p>{canRemove && <button className="btn btn-danger" disabled={busy} onClick={() => { setRemoveState(false); setRemoveOpen(true); }}>{itemTexts.update.removeButton}</button>}</li>
          <li><b>{itemTexts.update.setupTitle}</b><p>{itemTexts.update.setup(componentNames || itemTexts.update.setupNames)}</p></li>
        </ol>
      </section>}
      {pkg.sessionError && <div className="notice error"><b>{itemTexts.notices.sessionTitle}</b><p>{itemTexts.notices.session}</p><details className="disclosure"><summary>{itemTexts.notices.sessionHow}</summary><p>{itemTexts.notices.sessionCommand} <code>nosblox recover-sessions {pkg.id} --confirm-closed</code></p><p>{pkg.sessionError}</p></details></div>}
      {pkg.interrupted && pkg.gameMissing && !pkg.sessionError && <div className="notice error" role="alert"><b>{itemTexts.notices.interruptedTitle}</b><p>{repairTexts.interruptedMissingBody}</p></div>}
      {pkg.interrupted && !pkg.gameMissing && !pkg.sessionError && api.repair && <div className="notice error"><b>{itemTexts.notices.interruptedTitle}</b><p>{itemTexts.notices.interrupted}</p><button className="btn" disabled={busy} onClick={() => { setRollback(false); setRepairOpen(true); }}>{itemTexts.notices.repair}</button></div>}
      {!pkg.gamePresent && !pkg.gameMissing && <div className="notice warn-text"><b>{itemTexts.notices.gameMissingTitle}</b><p>{missingGameMessage(pkg)}</p></div>}
      {verification && <p className="toast" role="status">{verification}</p>}
      <div className="item-grid">
        <div className="panel item-about">
          {pkg.description && <p className="item-description"><bdi>{untrustedText(pkg.description, 500)}</bdi></p>}
          <h2>{itemTexts.needs.title}</h2>
          <ul className="item-needs">
            {pkg.games.map((game, index) => { const owned = gameOwned(game, index); const folder = portPage && index === 0 ? port.view?.status.content.gameDir ?? null : null; return <li key={game} className="req" data-state={owned ? 'found' : 'missing'}><span className={`ico ${owned ? 'ico-ok' : 'ico-warn'}`} aria-hidden="true">{owned ? '✓' : '!'}</span><div><b>{gameNames[index]}</b>
              {portPage && index === 0 && port.view
                ? <><p>{owned && folder ? <>{itemTexts.needs.gameFolder} <code>{plainPath(folder)}</code></> : itemTexts.needs.gameMissing}</p><button className="btn" disabled={port.phase !== null || portRunning} onClick={openPortFiles}>{owned ? itemTexts.needs.changeFolder : itemTexts.needs.locate}</button></>
                : <p>{owned ? itemTexts.needs.gameFound(index === 0 && !portPage ? pkg.gameVersion ?? null : null) : itemTexts.needs.gameMissing}</p>}</div></li>; })}
            {pkg.components.map(component => <li key={component.id} className="req" data-state={component.verified ? 'found' : 'missing'}><span className={`ico ${component.verified ? 'ico-ok' : 'ico-warn'}`} aria-hidden="true">{component.verified ? '✓' : '!'}</span><div><b>{component.title}</b><p>{component.verified ? itemTexts.needs.fileReady : itemTexts.needs.fileMissing}</p></div></li>)}
            {(extras.needs ?? []).map(need => <li key={need.title} className="req"><span className="ico" aria-hidden="true">i</span><div><b>{need.title}</b><p>{need.text}</p></div></li>)}
          </ul>
        </div>
        <CheckPanel facts={facts} onHowChecks={howChecks}/>
      </div>
      {!portPage && <div className="panel"><h2>{itemTexts.capabilities}</h2><PackageCapabilities api={api} pkg={pkg}/></div>}
      <details className="disclosure item-details"><summary>{itemTexts.details.title}</summary><div className="confirm-box">
        <h3>{itemTexts.details.version}</h3><p>{pkg.version}</p>
        {pkg.gameRequirements && <GameCompatibilityTable requirements={pkg.gameRequirements}/>}
        {pkg.hasOfficialReleasePage && api.openPackageReleasePage && <button className="btn" onClick={() => {
            void api.openPackageReleasePage!(pkg.id).catch(error => notify(messageOf(error), 'error'));
        }}>Open official release page</button>}
        {!portPage && <><h3>{itemTexts.details.archive}</h3><code>{pkg.sha256 ?? itemTexts.details.notProvided}</code></>}
        {pkg.launchCommand && <><h3>{itemTexts.details.command}</h3><code>{pkg.launchCommand}</code><p className="hint">{itemTexts.details.commandNote}</p></>}
        {pkg.port && !portPage && <><h3>Owned content</h3><p>{pkg.port.ownedContent}</p><h3>Port build status</h3><p>{pkg.port.build}</p><h3>Save location</h3><code>{pkg.port.saveLocation}</code><h3>Host · server</h3><p>{pkg.port.host}</p><h3>Join · client</h3><p>{pkg.port.join}</p></>}
        {api.verify && ['installed', 'restored', 'recovered'].includes(pkg.state) && <button className="btn" disabled={busy} onClick={() => { setError(''); void api.verify!(id).then(setVerification).catch(e => setError(messageOf(e))); }}>{itemTexts.details.checkFiles}</button>}
        {portPage && !!port.view?.status.runtime.outputs.length && api.verifyBuiltRuntime && <>
          <p className="hint">Check this build’s recorded runtime files by size and SHA-256. It doesn’t check the game data or change approvals.</p>
          <button className="btn" disabled={checkingRuntime || port.phase !== null || portRunning} onClick={() => {
              setError(''); setVerification(''); setCheckingRuntime(true);
              void api.verifyBuiltRuntime!(id, port.view!.status.runtime.rev).then(files => setVerification(`Verified ${files} recorded runtime files.`))
                  .catch(e => setError(messageOf(e))).finally(() => setCheckingRuntime(false));
          }}>{checkingRuntime ? 'Checking runtime files…' : 'Check built runtime files'}</button>
        </>}
      </div></details>
    </>}
    {repairOpen && api.repair && <Dialog title={itemTexts.repair.title(pkg?.title ?? id)} onClose={() => setRepairOpen(false)}><p>{itemTexts.repair.body}</p><label className="check"><input type="checkbox" checked={rollback} onChange={e => setRollback(e.target.checked)}/>{itemTexts.repair.rollback}</label><div className="actions"><button className="btn" onClick={() => { setRepairOpen(false); void run(() => api.repair!(id, rollback, true), 'repair'); }}>{itemTexts.repair.confirm}</button><button className="btn" onClick={() => setRepairOpen(false)}>{itemTexts.repair.cancel}</button></div></Dialog>}
    {portRemoveOpen && pkg && portPage && <Dialog title={itemTexts.portRemove.title(pkg.title)} onClose={() => setPortRemoveOpen(false)}>
      <PortRemoveBody running={portRunning} phase={port.phase} removeSaves={removeSaves} setRemoveSaves={setRemoveSaves} confirm={saves => { setPortRemoveOpen(false); port.actions.remove(saves); }} cancel={() => setPortRemoveOpen(false)}/></Dialog>}
    {releaseRemoveOpen && pkg && releasePage && release.plan && <Dialog title={releaseTexts.remove.title(pkg.title)} onClose={() => setReleaseRemoveOpen(false)}>
      <ReleaseRemoveBody plan={release.plan} phase={release.phase} confirm={() => { setReleaseRemoveOpen(false); release.actions.remove(); }} cancel={() => setReleaseRemoveOpen(false)}/></Dialog>}
    {removeOpen && pkg && <Dialog title={itemTexts.remove.title(pkg.title)} onClose={() => setRemoveOpen(false)}>
      <p>{pkg.kind === 'port' ? itemTexts.remove.portBody : itemTexts.remove.body(pkg.title)}</p>
      {pkg.kind === 'passthrough' && pkg.uninstallPreview && <UninstallPreview counts={pkg.uninstallPreview}/>}
      {pkg.kind === 'passthrough' && extras.externalState && <><label className="check"><input type="checkbox" checked={removeState} onChange={e => setRemoveState(e.target.checked)}/>{itemTexts.remove.external(extras.externalState)}</label><p className="hint">{itemTexts.remove.externalHint}</p></>}
      <div className="actions"><button className="btn btn-danger" onClick={remove}>{itemTexts.remove.confirm}</button><button className="btn" onClick={() => setRemoveOpen(false)}>{itemTexts.remove.cancel}</button></div>
    </Dialog>}
  </section>;
}
