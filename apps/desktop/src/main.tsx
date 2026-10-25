import { createRoot } from 'react-dom/client';
import { App, portScenarioNames, type InitialReview, type Page } from './App';
import { MockApi } from './api/mock';
import { TauriApi } from './api/tauri';
import { mockMode, windowTitle } from './features';
import type { PortScenario, Scenario, ReviewState } from './api/types';
import { ErrorBoundary } from './components/ErrorBoundary';
import './styles.css';
document.title = windowTitle();
const api = mockMode ? new MockApi() : new TauriApi();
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
    initial = {
        page: (['discover', 'library', 'create', 'settings', 'package'].includes(page ?? '') ? page : 'discover') as Page,
        packageId: params.get('review-package') ?? 'skycraft',
        scenario: (['fresh', 'manual-needed', 'in-place', 'installed', 'playing', 'drift', 'game-missing', 'install-failed', 'game-running', 'recovered'].includes(scenario ?? '') ? scenario : 'fresh') as Scenario,
        review: (['normal', 'loading', 'empty', 'error'].includes(review ?? '') ? review : 'normal') as ReviewState,
        modal: modal === 'tip' || modal === 'invite' ? modal : null,
        // Every BO2Rust page scenario the mock knows (the names are exhaustive by type).
        portScenario: (port !== null && Object.hasOwn(portScenarioNames, port) ? port : 'missing-files') as PortScenario,
    };
    api.setScenario(initial.scenario, initial.review);
    api.setPortScenario(initial.portScenario!);
}
createRoot(document.getElementById('root')!).render(<ErrorBoundary scope="window"><App api={api} scenarios={api instanceof MockApi ? api : { setScenario() { throw new Error('Mock scenarios are unavailable in the desktop app.'); } }} initial={initial}/></ErrorBoundary>);
