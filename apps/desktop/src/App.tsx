import { features, mockMode } from './features';
import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, PortScenario, ReviewState, Scenario, ScenarioControl } from './api/types';
import { Header } from './components/Header';
import { Sidebar } from './components/Sidebar';
import { SignerApprovalBanner, SignerApprovalProvider } from './components/SignerApprovalBanner';
import { LabBanner } from './components/LabBanner';
import { InviteDialog } from './components/Friends';
import { TipDialog } from './components/TipDialog';
import { ZapDialog, type ZapRequest } from './components/ZapDialog';
import { Dialog, useLoad, type ToastTone } from './components/shared';
import { ErrorBoundary } from './components/ErrorBoundary';
import { Create, Discover, Library } from './screens/CatalogScreens';
import { PackageScreen } from './screens/PackageScreen';
import { SettingsScreen } from './screens/SettingsScreen';
export type Page = 'discover' | 'library' | 'create' | 'settings' | 'package';
export interface InitialReview {
    page: Page;
    packageId: string;
    scenario: Scenario;
    review: ReviewState;
    modal: 'tip' | 'invite' | null;
    portScenario?: PortScenario;
}
export const portScenarioNames: Record<PortScenario, string> = { 'missing-files': 'Black Ops II files missing', 'not-built': 'Not built yet', building: 'Building', approval: 'Approval needed', 'prepared-missing': 'Prepared folder missing', ready: 'Ready to play', running: 'Running', hosting: 'Hosting for friends', joining: 'Joining a friend', 'join-failed': 'Join failed', error: 'Play fails with an error' };
const scenarioNames: Record<Scenario, string> = { fresh: 'Fresh install', 'manual-needed': 'Manual files still needed', 'in-place': 'SKSE already in the Skyrim folder', installed: 'Installed', playing: 'Playing', drift: 'Game updated · version mismatch', 'game-missing': 'Required game missing', 'install-failed': 'Install failed · rolled back', 'game-running': 'Game running · uninstall blocked', recovered: 'Recovered after a reboot' };
function LauncherHeader({ api, revision, settingsRevision, ...props }: {
    api: LauncherApi; revision: number; settingsRevision: number;
} & Omit<Parameters<typeof Header>[0], 'profile' | 'settings' | 'social'>) {
    const [settings] = useLoad(() => api.getSettings(), settingsRevision + revision);
    const [profile] = useLoad(() => api.getProfile(), settingsRevision + revision);
    const [social] = useLoad(() => api.getSocial(), settingsRevision + revision);
    return <Header {...props} profile={profile} settings={settings} social={social}/>;
}
const toastIcons: Record<ToastTone, string> = { success: '✓', info: 'i', error: '!' };
export function Toast({ message, tone, dismiss }: { message: string; tone: ToastTone; dismiss: () => void }) {
    return <div className={`global-toast toast-${tone}`} role={tone === 'error' ? 'alert' : 'status'}><span className="toast-icon" aria-hidden="true">{toastIcons[tone]}</span><span className="toast-message">{message}</span><button aria-label="Dismiss notification" onClick={dismiss}>×</button></div>;
}
export type ToastItem = { id: number; message: string; tone: ToastTone };
/** Every error stays until dismissed; a new info/success toast replaces the previous one. */
export function pushToast(list: ToastItem[], next: ToastItem): ToastItem[] {
    const errors = list.filter(item => item.tone === 'error');
    return next.tone === 'error' ? [...errors, next, ...list.filter(item => item.tone !== 'error')] : [...errors, next];
}
export function reviewShortcut(event: Pick<KeyboardEvent, 'ctrlKey' | 'shiftKey' | 'code'>): 'dev' | 'tip' | null {
    if (event.ctrlKey && event.shiftKey && event.code === 'KeyD' && import.meta.env.DEV && mockMode) return 'dev';
    if (event.ctrlKey && event.shiftKey && event.code === 'KeyT' && features.tips) return 'tip';
    return null;
}
export function App({ api, scenarios, initial }: {
    api: LauncherApi;
    scenarios: ScenarioControl;
    initial?: InitialReview;
}) {
    const [page, setPage] = useState<Page>((initial?.page === 'settings' && !features.settings) || (initial?.page === 'create' && !features.create) ? 'discover' : initial?.page ?? 'discover');
    const [packageId, setPackageId] = useState(initial?.packageId ?? 'skycraft');
    const [autoPlay, setAutoPlay] = useState(false);
    const [revision, setRevision] = useState(0);
    const [settingsRevision, setSettingsRevision] = useState(0);
    const [socialRevision, setSocialRevision] = useState(0);
    // `zap` is the tip paid from the player's own wallet. It opens only from a click on a Tip action:
    // no shortcut and no review parameter produces it.
    const [modal, setModal] = useState<'tip' | 'invite' | 'dev' | 'zap' | null>(initial?.modal ?? null);
    const [zapRequest, setZapRequest] = useState<ZapRequest | null>(null);
    const [scenario, setScenario] = useState<Scenario>(initial?.scenario ?? 'fresh');
    const [review, setReview] = useState<ReviewState>(initial?.review ?? 'normal');
    const [portScenario, setPortScenario] = useState<PortScenario>(initial?.portScenario ?? 'missing-files');
    const [toasts, setToasts] = useState<ToastItem[]>([]);
    const stage = useRef<HTMLElement>(null);
    const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>());
    const toastId = useRef(0);
    const refresh = () => setRevision(n => n + 1);
    const dismiss = (id: number) => { clearTimeout(timers.current.get(id)); timers.current.delete(id); setToasts(list => list.filter(item => item.id !== id)); };
    const notify = (message: string, tone: ToastTone = 'success') => {
        const id = ++toastId.current;
        setToasts(list => pushToast(list, { id, message, tone }));
        if (tone !== 'error') timers.current.set(id, setTimeout(() => dismiss(id), 7000));
    };
    const navigate = (next: Page) => { setPage(next); setAutoPlay(false); stage.current?.scrollTo({ top: 0 }); };
    const openZap = (request: ZapRequest) => { setZapRequest(request); setModal('zap'); };
    const open = (id: string, play = false) => { setPackageId(id); setAutoPlay(play); setPage('package'); stage.current?.scrollTo({ top: 0 }); };
    useEffect(() => { stage.current?.focus(); }, [page, packageId]);
    useEffect(() => {
        const shortcut = (event: KeyboardEvent) => {
            const target = reviewShortcut(event);
            if (!target) return;
            event.preventDefault();
            setModal(current => target === 'dev' && current ? null : target);
        };
        window.addEventListener('keydown', shortcut);
        const pending = timers.current;
        return () => { window.removeEventListener('keydown', shortcut); pending.forEach(clearTimeout); pending.clear(); };
    }, []);
    const setFixture = (nextScenario: Scenario, nextReview: ReviewState) => { scenarios.setScenario(nextScenario, nextReview); setScenario(nextScenario); setReview(nextReview); setPortScenario('missing-files'); setAutoPlay(false); refresh(); };
    const setPortFixture = (next: PortScenario) => { scenarios.setPortScenario?.(next); setPortScenario(next); setAutoPlay(false); refresh(); };
    return <SignerApprovalProvider api={api}><div className="app"><a className="skip-link" href="#stage">Skip to content</a><LauncherHeader api={api} revision={revision + socialRevision} settingsRevision={settingsRevision} page={page} navigate={navigate} mockLabel={mockMode ? 'Mock data' : ''} openScenarios={mockMode && import.meta.env.DEV ? () => setModal('dev') : undefined}/>

    <LabBanner api={api}/>
    <SignerApprovalBanner/>
    <div className={features.friends ? "layout" : "layout layout-full"}><main id="stage" ref={stage} tabIndex={-1}><ErrorBoundary key={`${page}-${packageId}`} scope="screen">
      {page === 'discover' && <Discover api={api} revision={revision} open={open}/>}
      {page === 'library' && <Library api={api} revision={revision} open={open}/>}
      {page === 'create' && features.create && <Create api={api} revision={revision}/>}
      {page === 'settings' && features.settings && <SettingsScreen api={api} revision={revision + socialRevision} saved={() => setSettingsRevision(n => n + 1)} notify={notify}/>}
      {page === 'package' && <PackageScreen key={`${packageId}-${scenario}-${review}-${portScenario}`} api={api} id={packageId} revision={revision} autoPlay={autoPlay} back={() => navigate('discover')} invite={() => setModal('invite')} tip={openZap} refresh={refresh} notify={notify}/>}
    </ErrorBoundary></main>{features.friends && <Sidebar api={api} revision={revision + settingsRevision} inviteRevision={revision + settingsRevision + socialRevision} open={id => open(id)} notify={notify} showPackages={page === 'discover'} settings={() => navigate('settings')} changed={() => setSocialRevision(n => n + 1)} tip={openZap}/>}</div>
    {toasts.length > 0 && <div className="toast-stack">{toasts.map(item => <Toast key={item.id} message={item.message} tone={item.tone} dismiss={() => dismiss(item.id)}/>)}</div>}
    {modal === 'invite' && features.invites && <InviteDialog api={api} id={packageId} revision={revision + settingsRevision} onClose={() => setModal(null)} notify={notify} changed={refresh}/>}
    {modal === 'tip' && features.tips && <TipDialog api={api} packageId={packageId} revision={revision} onClose={() => setModal(null)} notify={notify}/>}
    {modal === 'zap' && zapRequest && features.zapTips && <ZapDialog api={api} request={zapRequest} onClose={() => setModal(null)}/>}
    {modal === 'dev' && mockMode && import.meta.env.DEV && <Dialog title="Mock scenarios" onClose={() => setModal(null)}><p>Dev only · Ctrl+Shift+D. Static recon fixtures and example catalog, ownership, trust, friends and payments. All actions are simulated. Scenarios reset package and invite fixtures; settings stay in memory.</p><label className="field">Fixture scenario<select value={scenario} onChange={e => setFixture(e.target.value as Scenario, review)}>{(Object.keys(scenarioNames) as Scenario[]).map(s => <option key={s} value={s}>{scenarioNames[s]}</option>)}</select></label><label className="field">Screen state<select value={review} onChange={e => setFixture(scenario, e.target.value as ReviewState)}>{(['normal', 'loading', 'empty', 'error'] as const).map(s => <option key={s} value={s}>{s === 'normal' ? 'Normal data' : s.charAt(0).toUpperCase() + s.slice(1)}</option>)}</select></label>{scenarios.setPortScenario && <label className="field">BO2Rust page<select value={portScenario} onChange={e => setPortFixture(e.target.value as PortScenario)}>{(Object.keys(portScenarioNames) as PortScenario[]).map(s => <option key={s} value={s}>{portScenarioNames[s]}</option>)}</select></label>}<p className="hint">Choose a screen from the top bar after closing this dialog. Tip shortcut: Ctrl+Shift+T while this window has focus.</p><button className="btn btn-play" onClick={() => { setModal(null); open('skycraft'); }}>Review SkyCraft</button>{scenarios.setPortScenario && <button className="btn" onClick={() => { setModal(null); open('bo2rust'); }}>Review BO2Rust</button>}<button className="btn" onClick={() => setModal(null)}>Close</button></Dialog>}
  </div></SignerApprovalProvider>;
}
