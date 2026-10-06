import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, ReviewState, Scenario, ScenarioControl } from './api/types';
import { methodNames } from './api/policy';
import { Friends, InviteDialog } from './components/Friends';
import { TipDialog } from './components/TipDialog';
import { Dialog, useLoad } from './components/shared';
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
}
const scenarioNames: Record<Scenario, string> = { fresh: 'Fresh install', 'manual-needed': 'Manual files still needed', installed: 'Installed', playing: 'Playing', drift: 'Game updated · version mismatch', 'game-missing': 'Required game missing', 'install-failed': 'Install failed · rolled back', 'game-running': 'Game running · uninstall blocked', recovered: 'Recovered after a reboot' };
export function App({ api, scenarios, initial }: {
    api: LauncherApi;
    scenarios: ScenarioControl;
    initial?: InitialReview;
}) {
    const [page, setPage] = useState<Page>(initial?.page ?? 'discover');
    const [packageId, setPackageId] = useState(initial?.packageId ?? 'skycraft');
    const [autoPlay, setAutoPlay] = useState(false);
    const [revision, setRevision] = useState(0);
    const [settingsRevision, setSettingsRevision] = useState(0);
    const [modal, setModal] = useState<'tip' | 'invite' | 'dev' | null>(initial?.modal ?? null);
    const [scenario, setScenario] = useState<Scenario>(initial?.scenario ?? 'fresh');
    const [review, setReview] = useState<ReviewState>(initial?.review ?? 'normal');
    const [toast, setToast] = useState('');
    const [settings] = useLoad(() => api.getSettings(), settingsRevision + revision);
    const stage = useRef<HTMLElement>(null);
    const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
    const refresh = () => setRevision(n => n + 1);
    const notify = (message: string) => { setToast(message); if (timer.current)
        clearTimeout(timer.current); timer.current = setTimeout(() => setToast(''), 7000); };
    const navigate = (next: Page) => { setPage(next); setAutoPlay(false); stage.current?.scrollTo({ top: 0 }); };
    const open = (id: string, play = false) => { setPackageId(id); setAutoPlay(play); setPage('package'); stage.current?.scrollTo({ top: 0 }); };
    useEffect(() => { stage.current?.focus(); }, [page, packageId]);
    useEffect(() => {
        const shortcut = (event: KeyboardEvent) => {
            if (event.ctrlKey && event.shiftKey && event.code === 'KeyD' && import.meta.env.DEV) {
                event.preventDefault();
                setModal(current => current ? null : 'dev');
            }
            if (event.ctrlKey && event.shiftKey && event.code === 'KeyT') {
                event.preventDefault();
                setModal('tip');
            }
        };
        window.addEventListener('keydown', shortcut);
        return () => { window.removeEventListener('keydown', shortcut); if (timer.current)
            clearTimeout(timer.current); };
    }, []);
    const setFixture = (nextScenario: Scenario, nextReview: ReviewState) => { scenarios.setScenario(nextScenario, nextReview); setScenario(nextScenario); setReview(nextReview); setAutoPlay(false); refresh(); };
    return <div className="app"><a className="skip-link" href="#stage">Skip to content</a><header className="topbar"><div className="wordmark"><span className="mark" aria-hidden="true"/>nosblox</div><nav className="nav" aria-label="Main">{(['discover', 'library', 'create'] as const).map(name => <button key={name} aria-current={page === name ? 'page' : undefined} onClick={() => navigate(name)}>{name.charAt(0).toUpperCase() + name.slice(1)}</button>)}</nav><div className="top-right"><button className="chip tips-chip" onClick={() => navigate('settings')}>ϟ Tips: {settings.status === 'ready' ? methodNames[settings.data.defaultMethod].replace('Phone QR', 'phone') : '…'}</button><span className="chip relay-chip"><span className="dot" aria-hidden="true"/>{settings.status === 'ready' ? settings.data.relays.length : '—'} relays</span><span className="chip profile-chip"><span className="avatar" aria-hidden="true">EA</span><span className="mono">npub1example…emma</span></span><button className="settings-link" aria-current={page === 'settings' ? 'page' : undefined} onClick={() => navigate('settings')}>Settings</button><span className="badge mock-badge" title="Static recon fixtures; catalog, ownership, trust, friends and payments are examples. All actions are simulated.">Mock data</span>{import.meta.env.DEV && <button className="dev-button" aria-label="Open mock scenarios" title="Mock scenarios · Ctrl+Shift+D" onClick={() => setModal('dev')}>⋯</button>}</div></header>

    <div className="layout"><main id="stage" ref={stage} tabIndex={-1}>
      {page === 'discover' && <Discover api={api} revision={revision} open={open}/>}
      {page === 'library' && <Library api={api} revision={revision} open={open}/>}
      {page === 'create' && <Create api={api} revision={revision}/>}
      {page === 'settings' && <SettingsScreen api={api} revision={revision} saved={() => setSettingsRevision(n => n + 1)} notify={notify}/>}
      {page === 'package' && <PackageScreen key={`${packageId}-${scenario}-${review}`} api={api} id={packageId} revision={revision} autoPlay={autoPlay} back={() => navigate('discover')} invite={() => setModal('invite')} tip={() => setModal('tip')} refresh={refresh} notify={notify}/>}
    </main><Friends api={api} revision={revision + settingsRevision} open={id => open(id)} notify={notify}/></div>
    {toast && <div className="global-toast" role="status"><span>{toast}</span><button aria-label="Dismiss notification" onClick={() => setToast('')}>×</button></div>}
    {modal === 'invite' && <InviteDialog api={api} id={packageId} revision={revision} onClose={() => setModal(null)} notify={notify}/>}
    {modal === 'tip' && <TipDialog api={api} packageId={packageId} revision={revision} onClose={() => setModal(null)} notify={notify}/>}
    {modal === 'dev' && import.meta.env.DEV && <Dialog title="Mock scenarios" onClose={() => setModal(null)}><p>Dev only · Ctrl+Shift+D. Static recon fixtures and example catalog, ownership, trust, friends and payments. All actions are simulated. Scenarios reset package and invite fixtures; settings stay in memory.</p><label className="field">Fixture scenario<select value={scenario} onChange={e => setFixture(e.target.value as Scenario, review)}>{(Object.keys(scenarioNames) as Scenario[]).map(s => <option key={s} value={s}>{scenarioNames[s]}</option>)}</select></label><label className="field">Screen state<select value={review} onChange={e => setFixture(scenario, e.target.value as ReviewState)}>{(['normal', 'loading', 'empty', 'error'] as const).map(s => <option key={s} value={s}>{s === 'normal' ? 'Normal data' : s.charAt(0).toUpperCase() + s.slice(1)}</option>)}</select></label><p className="hint">Choose a screen from the top bar after closing this dialog. Tip shortcut: Ctrl+Shift+T while this window has focus.</p><button className="btn btn-play" onClick={() => { setModal(null); open('skycraft'); }}>Review SkyCraft</button><button className="btn" onClick={() => setModal(null)}>Close</button></Dialog>}
  </div>;
}
