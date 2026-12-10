import { features, mockMode } from './features';
import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import type { LauncherApi, PortScenario, ReviewState, Scenario, ScenarioControl, SignalScenario } from './api/types';
import { NavRail } from './components/NavRail';
import { useSocialSummary } from './components/railSocial';
import { SignerApprovalBanner, SignerApprovalProvider } from './components/SignerApprovalBanner';
import { LabBanner } from './components/LabBanner';
import { RepairBanner } from './components/RepairBanner';
import { KeepOpen } from './components/KeepOpen';
import { InviteDialog } from './components/Friends';
import type { ZapRequest } from './components/ZapDialog';
import { safeLaunchActive } from './theme/safeLaunch';
import { Dialog, type ToastTone } from './components/shared';
import { ErrorBoundary } from './components/ErrorBoundary';
import { nav as diagNav, toast as diagToast } from './diag';
import { Create, Discover, MyGames, type LibraryPlatformFilter, type LibrarySetupFilter } from './screens/CatalogScreens';
import { Home } from './screens/HomeScreen';
import { PlayTogether } from './screens/PlayTogetherScreen';
import { SettingsScreen } from './screens/SettingsScreen';
import { focusPackagePlay } from './playShortcut';
import { controllerBrowse } from './controllerBrowse';
import { backTarget, goBack, goTo, openPackage, openPage, pageFromName, pageNames, railSection, startRoute, type Page, type Route } from './router';
export type { Page } from './router';
const HowChecksScreen = lazy(() => import('./screens/HowChecksScreen').then(module => ({ default: module.HowChecksScreen })));
const UpdatesScreen = lazy(() => import('./screens/UpdatesScreen').then(module => ({ default: module.UpdatesScreen })));
const PackageScreen = lazy(() => import('./screens/PackageScreen').then(module => ({ default: module.PackageScreen })));
const TipDialog = lazy(() => import('./components/TipDialog').then(module => ({ default: module.TipDialog })));
const ZapDialog = lazy(() => import('./components/ZapDialog').then(module => ({ default: module.ZapDialog })));

export interface InitialReview {
    page: Page;
    packageId: string;
    scenario: Scenario;
    review: ReviewState;
    modal: 'tip' | 'invite' | null;
    portScenario?: PortScenario;
    signalScenario?: SignalScenario;
}
export const signalScenarioNames: Record<SignalScenario, string> = { normal: 'Normal', 'clock-behind': 'PC clock behind (F3)', 'relay-auth': 'Relays refuse sign-in (A6/B4)' };
export const portScenarioNames: Record<PortScenario, string> = { 'missing-files': 'Black Ops II files missing', 'not-built': 'Not built yet', building: 'Building', approval: 'Approval needed', 'prepared-missing': 'Prepared folder missing', ready: 'Ready to play', running: 'Running', hosting: 'Hosting for friends', joining: 'Joining a friend', 'join-failed': 'Join failed', error: 'Play fails with an error' };
const scenarioNames: Record<Scenario, string> = { fresh: 'Fresh install', 'manual-needed': 'Manual files still needed', 'in-place': 'SKSE already in the Skyrim folder', installed: 'Installed', playing: 'Playing', drift: 'Game updated · version mismatch', 'game-missing': 'Required game missing', 'install-failed': 'Install failed · rolled back', 'game-running': 'Game running · uninstall blocked', recovered: 'Recovered after a reboot' };
const toastIcons: Record<ToastTone, string> = { success: '✓', info: 'i', error: '!' };
/** How long a toast stays: info and success 5 s, errors 8 s. Hover or focus pauses it. */
export const TOAST_MS: Record<ToastTone, number> = { success: 5_000, info: 5_000, error: 8_000 };
/** The most toasts shown at once; older ones drop. */
export const MAX_TOASTS = 3;
export function Toast({ message, tone, dismiss, count = 1, stamp = 0 }: { message: string; tone: ToastTone; dismiss: () => void; count?: number; stamp?: number }) {
    const [paused, setPaused] = useState(false);
    const dismissRef = useRef(dismiss); dismissRef.current = dismiss;
    // A repeat of the same message (a new stamp) restarts the full time.
    useEffect(() => {
        if (paused) return;
        const timer = setTimeout(() => dismissRef.current(), TOAST_MS[tone]);
        return () => clearTimeout(timer);
    }, [paused, tone, stamp]);
    return <div className={`global-toast toast-${tone}`} role={tone === 'error' ? 'alert' : 'status'}
        onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}
        onFocus={() => setPaused(true)} onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setPaused(false); }}>
        <span className="toast-icon" aria-hidden="true">{toastIcons[tone]}</span><span className="toast-message">{message}</span>
        {count > 1 && <span className="toast-count" aria-label={`${count} times`}>×{count}</span>}
        <button aria-label="Dismiss notification" onClick={dismiss}>×</button></div>;
}
export type ToastItem = { id: number; message: string; tone: ToastTone; count?: number; stamp?: number };
/**
 * Adds a toast. The same message and tone already shown is not added again: it moves to the
 * newest place with its count raised and its timer restarted. A new info or success toast
 * replaces the previous one. At most MAX_TOASTS stay; the oldest drop.
 */
export function pushToast(list: ToastItem[], next: ToastItem): ToastItem[] {
    const same = list.find(item => item.tone === next.tone && item.message === next.message);
    const rest = list.filter(item => item !== same && (next.tone === 'error' || item.tone === 'error'));
    const item = same ? { ...same, count: (same.count ?? 1) + 1, stamp: next.stamp ?? next.id } : { ...next, count: 1, stamp: next.stamp ?? next.id };
    return [...rest, item].slice(-MAX_TOASTS);
}
export function reviewShortcut(event: Pick<KeyboardEvent, 'ctrlKey' | 'shiftKey' | 'code'>): 'dev' | 'tip' | null {
    if (event.ctrlKey && event.shiftKey && event.code === 'KeyD' && import.meta.env.DEV && mockMode) return 'dev';
    if (event.ctrlKey && event.shiftKey && event.code === 'KeyT' && features.tips) return 'tip';
    return null;
}
/** The first page (old names such as settings are mapped); pages a build does not offer fall back to Home. */
export function initialPage(name: Page | undefined): Page {
    const page = pageFromName(name);
    if (page === 'profile' && !features.settings) return 'home';
    if (page === 'create' && !features.create) return 'home';
    if (page === 'together' && !features.friends) return 'home';
    return page ?? 'home';
}
export function App({ api, scenarios, initial }: {
    api: LauncherApi;
    scenarios: ScenarioControl;
    initial?: InitialReview;
}) {
    const [route, setRoute] = useState<Route>(() => startRoute(initialPage(initial?.page), initial?.packageId ?? 'skycraft'));
    const { page, packageId, autoPlay, flow } = route;
    const [revision, setRevision] = useState(0);
    const [settingsRevision, setSettingsRevision] = useState(0);
    const [socialRevision, setSocialRevision] = useState(0);
    // My Games unmounts on Details; keep its filters for Back in this window only.
    const [librarySetup, setLibrarySetup] = useState<LibrarySetupFilter>('all');
    const [libraryPlatform, setLibraryPlatform] = useState<LibraryPlatformFilter>('all');
    // `zap` is the tip paid from the player's own wallet. It opens only from a click on a Tip action:
    // no shortcut and no review parameter produces it.
    const [modal, setModal] = useState<'tip' | 'invite' | 'dev' | 'zap' | null>(initial?.modal ?? null);
    const [zapRequest, setZapRequest] = useState<ZapRequest | null>(null);
    const [scenario, setScenario] = useState<Scenario>(initial?.scenario ?? 'fresh');
    const [review, setReview] = useState<ReviewState>(initial?.review ?? 'normal');
    const [portScenario, setPortScenario] = useState<PortScenario>(initial?.portScenario ?? 'missing-files');
    const [signalScenario, setSignalScenario] = useState<SignalScenario>(initial?.signalScenario ?? 'normal');
    const [toasts, setToasts] = useState<ToastItem[]>([]);
    const stage = useRef<HTMLElement>(null);
    const toastId = useRef(0);
    const [focusShortcut, setFocusShortcut] = useState<{ id: string } | null>(null);
    const refresh = () => setRevision(n => n + 1);
    const dismiss = (id: number) => setToasts(list => list.filter(item => item.id !== id));
    // Each Toast times itself out (TOAST_MS) and pauses while hovered or focused.
    const notify = (message: string, tone: ToastTone = 'success') => {
        const id = ++toastId.current;
        diagToast(message, tone);
        setToasts(list => pushToast(list, { id, message, tone }));
    };
    const move = (next: (old: Route) => Route) => { setFocusShortcut(null); setRoute(next); stage.current?.scrollTo({ top: 0 }); };
    const navigate = (next: Page) => move(old => goTo(old, next));
    const back = () => move(goBack);
    const openZap = (request: ZapRequest) => { setZapRequest(request); setModal('zap'); };
    const open = (id: string, play = false) => move(old => openPackage(old, id, play));
    useEffect(() => {
        if (!mockMode && typeof window !== 'undefined') return controllerBrowse(window, intent => {
            if (intent.kind === 'rail') navigate(intent.page);
            else open(intent.id, false);
        });
    }, []);
    const summary = useSocialSummary(api, revision + settingsRevision + socialRevision, page === 'together');
    useEffect(() => {
        const target = focusShortcut && page === 'together' && document.getElementById(focusShortcut.id);
        (target || stage.current)?.focus();
    }, [page, packageId, focusShortcut]);
    // ui.nav: every page change, with the package for a game page.
    const place = page === 'package' ? `package:${packageId}` : page;
    const lastPlace = useRef<string | null>(null);
    useEffect(() => {
        if (lastPlace.current !== place) diagNav(lastPlace.current ?? 'start', place);
        lastPlace.current = place;
    }, [place]);
    useEffect(() => {
        const shortcut = (event: KeyboardEvent) => {
            if (!event.defaultPrevented && !event.repeat && !event.isComposing && event.altKey &&
                !event.ctrlKey && !event.shiftKey && !event.metaKey && !document.querySelector('dialog[open]') &&
                !(event.target instanceof Element && event.target.closest('input, textarea, select, [role="textbox"], [role="combobox"], [role="spinbutton"], [contenteditable]:not([contenteditable="false"])'))) {
                if (event.code === 'Digit4' && focusPackagePlay(stage.current)) {
                    event.preventDefault();
                    return;
                }
                const section = event.code === 'Digit2' && features.friends ? 'shortcut-friends'
                    : event.code === 'Digit3' && features.friends && features.invites ? 'shortcut-invites'
                    : event.code === 'Digit1' ? 'stage' : null;
                if (section) {
                    event.preventDefault();
                    stage.current?.scrollTo({ top: 0 });
                    setRoute(old => goTo(old, section === 'stage' ? 'games' : 'together'));
                    setFocusShortcut({ id: section });
                    return;
                }
            }
            const target = reviewShortcut(event);
            if (!target) return;
            event.preventDefault();
            setModal(current => target === 'dev' && current ? null : target);
        };
        window.addEventListener('keydown', shortcut);
        return () => window.removeEventListener('keydown', shortcut);
    }, []);
    const setFixture = (nextScenario: Scenario, nextReview: ReviewState) => { scenarios.setScenario(nextScenario, nextReview); setScenario(nextScenario); setReview(nextReview); setPortScenario('missing-files'); setSignalScenario('normal'); setRoute(old => ({ ...old, autoPlay: false })); refresh(); };
    const setSignalFixture = (next: SignalScenario) => { scenarios.setSignalScenario?.(next); setSignalScenario(next); setSocialRevision(n => n + 1); refresh(); };
    const setPortFixture = (next: PortScenario) => { scenarios.setPortScenario?.(next); setPortScenario(next); setRoute(old => ({ ...old, autoPlay: false })); refresh(); };
    return <SignerApprovalProvider api={api}><div className="app"><a className="skip-link" href="#stage">Skip to content</a>
    <NavRail page={page} section={railSection(route)} navigate={navigate} summary={summary} mockLabel={mockMode ? 'Mock data' : ''} openScenarios={mockMode && import.meta.env.DEV ? () => setModal('dev') : undefined}/>
    <div className="shell-main">
    {safeLaunchActive() && <p className="safe-launch-banner" role="status">Safe launch: System theme and 100% text size. The next normal launch uses your saved appearance.</p>}
    <LabBanner api={api}/>
    <SignerApprovalBanner/>
    <RepairBanner api={api} revision={revision} changed={refresh} notify={notify}/>
    <KeepOpen api={api}/>
    <main id="stage" ref={stage} tabIndex={-1}><ErrorBoundary key={`${page}-${packageId}`} scope="screen"><Suspense fallback={<p role="status">Loading screen…</p>}>
      {page === 'home' && <Home api={api} revision={revision} open={open} online={summary.online} together={() => navigate('together')} discover={() => navigate('discover')}/>}
      {page === 'games' && <MyGames api={api} revision={revision} open={open} updates={() => move(old => openPage(old, 'updates'))}
        setupFilter={librarySetup} setSetupFilter={setLibrarySetup} platformFilter={libraryPlatform} setPlatformFilter={setLibraryPlatform}/>}
      {page === 'updates' && <UpdatesScreen api={api} revision={revision} open={(id, next) => move(old => openPackage(old, id, false, next))} back={back} backLabel={pageNames[backTarget(route)]}/>}
      {page === 'discover' && <Discover api={api} revision={revision} open={open} howChecks={() => move(old => openPage(old, 'how-checks'))}/>}
      {page === 'together' && features.friends && <PlayTogether api={api} revision={revision + settingsRevision} inviteRevision={revision + settingsRevision + socialRevision} open={id => open(id)} notify={notify} settings={() => navigate('profile')} changed={() => setSocialRevision(n => n + 1)} tip={openZap}/>}
      {page === 'create' && features.create && <Create api={api} revision={revision}/>}
      {page === 'profile' && features.settings && <SettingsScreen api={api} revision={revision + socialRevision} saved={() => setSettingsRevision(n => n + 1)} notify={notify}/>}
      {page === 'how-checks' && <HowChecksScreen onBack={back}/>}
      {page === 'package' && <PackageScreen key={`${packageId}-${scenario}-${review}-${portScenario}`} api={api} id={packageId} revision={revision} autoPlay={autoPlay} flow={flow} back={back} backLabel={pageNames[backTarget(route)]} invite={() => setModal('invite')} tip={openZap} refresh={refresh} notify={notify} howChecks={() => move(old => openPage(old, 'how-checks'))}/>}
    </Suspense></ErrorBoundary></main></div>
    {toasts.length > 0 && <div className="toast-stack">{toasts.map(item => <Toast key={item.id} message={item.message} tone={item.tone} count={item.count} stamp={item.stamp} dismiss={() => dismiss(item.id)}/>)}</div>}
    {modal === 'invite' && features.invites && <InviteDialog api={api} id={packageId} revision={revision + settingsRevision} onClose={() => setModal(null)} notify={notify} changed={refresh}/>}
    <Suspense fallback={<Dialog title="Tip" onClose={() => setModal(null)}><p role="status">Loading tip details…</p></Dialog>}>
      {modal === 'tip' && features.tips && <TipDialog api={api} packageId={packageId} revision={revision} onClose={() => setModal(null)} notify={notify}/>}
      {modal === 'zap' && zapRequest && features.zapTips && <ZapDialog api={api} request={zapRequest} onClose={() => setModal(null)}/>}
    </Suspense>
    {modal === 'dev' && mockMode && import.meta.env.DEV && <Dialog title="Mock scenarios" onClose={() => setModal(null)}><p>Dev only · Ctrl+Shift+D. Static recon fixtures and example catalog, ownership, trust, friends and payments. All actions are simulated. Scenarios reset package and invite fixtures; settings stay in memory.</p><label className="field">Fixture scenario<select value={scenario} onChange={e => setFixture(e.target.value as Scenario, review)}>{(Object.keys(scenarioNames) as Scenario[]).map(s => <option key={s} value={s}>{scenarioNames[s]}</option>)}</select></label><label className="field">Screen state<select value={review} onChange={e => setFixture(scenario, e.target.value as ReviewState)}>{(['normal', 'loading', 'empty', 'error'] as const).map(s => <option key={s} value={s}>{s === 'normal' ? 'Normal data' : s.charAt(0).toUpperCase() + s.slice(1)}</option>)}</select></label>{scenarios.setPortScenario && <label className="field">BO2Rust page<select value={portScenario} onChange={e => setPortFixture(e.target.value as PortScenario)}>{(Object.keys(portScenarioNames) as PortScenario[]).map(s => <option key={s} value={s}>{portScenarioNames[s]}</option>)}</select></label>}{scenarios.setSignalScenario && <label className="field">Signaling<select value={signalScenario} onChange={e => setSignalFixture(e.target.value as SignalScenario)}>{(Object.keys(signalScenarioNames) as SignalScenario[]).map(s => <option key={s} value={s}>{signalScenarioNames[s]}</option>)}</select></label>}<p className="hint">Choose a screen from the rail after closing this dialog. Tip shortcut: Ctrl+Shift+T while this window has focus.</p><button className="btn btn-play" onClick={() => { setModal(null); open('skycraft'); }}>Review SkyCraft</button>{scenarios.setPortScenario && <button className="btn" onClick={() => { setModal(null); open('bo2rust'); }}>Review BO2Rust</button>}<button className="btn" onClick={() => setModal(null)}>Close</button></Dialog>}
  </div></SignerApprovalProvider>;
}
