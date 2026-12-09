import { createRoot } from 'react-dom/client';
import { App, portScenarioNames, signalScenarioNames, type InitialReview } from './App';
import { pageFromName } from './router';
import { MockApi } from './api/mock';
import { TauriApi } from './api/tauri';
import { mockMode, windowTitle } from './features';
import type { PortScenario, Scenario, ReviewState, SignalScenario } from './api/types';
import { ErrorBoundary } from './components/ErrorBoundary';
import { applyTheme, readTheme } from './theme/theme';
import { restoreTextScale } from './theme/textScale';
import { setDiagSink, watchErrors } from './diag';
import './theme/tokens.css';
import './styles.css';
document.title = windowTitle();
applyTheme(readTheme());
if (!mockMode) void restoreTextScale();
const api = mockMode ? new MockApi() : new TauriApi();
// Diagnostics (docs/design/diagnostics.md 4.8): the window's records go to the backend's desktop.jsonl.
if (api instanceof TauriApi) setDiagSink(records => api.sendDiag(records));
watchErrors(typeof window === 'undefined' ? undefined : window);
let initial: InitialReview | undefined;
// Local screenshot review only; production ignores all review URL parameters.
// No URL can confirm an install, launch, invite or payment.
if (import.meta.env.DEV && api instanceof MockApi) {
    const params = new URLSearchParams(window.location.search);
    const page = params.get('review-view');
    const scenario = params.get('review-scenario');
    const review = params.get('review-state');
    const modal = params.get('review-modal');
    const port = params.get('review-port');
    const signal = params.get('review-signal');
    initial = {
        page: pageFromName(page) ?? 'home',
        packageId: params.get('review-package') ?? 'skycraft',
        scenario: (['fresh', 'manual-needed', 'in-place', 'installed', 'playing', 'drift', 'game-missing', 'install-failed', 'game-running', 'recovered'].includes(scenario ?? '') ? scenario : 'fresh') as Scenario,
        review: (['normal', 'loading', 'empty', 'error'].includes(review ?? '') ? review : 'normal') as ReviewState,
        modal: modal === 'tip' || modal === 'invite' ? modal : null,
        // Every BO2Rust page scenario the mock knows (the names are exhaustive by type).
        portScenario: (port !== null && Object.hasOwn(portScenarioNames, port) ? port : 'missing-files') as PortScenario,
        signalScenario: (signal !== null && Object.hasOwn(signalScenarioNames, signal) ? signal : 'normal') as SignalScenario,
    };
    api.setScenario(initial.scenario, initial.review);
    api.setPortScenario(initial.portScenario!);
    api.setSignalScenario(initial.signalScenario!);
}
createRoot(document.getElementById('root')!).render(<ErrorBoundary scope="window"><App api={api} scenarios={api instanceof MockApi ? api : { setScenario() { throw new Error('Mock scenarios are unavailable in the desktop app.'); } }} initial={initial}/></ErrorBoundary>);
