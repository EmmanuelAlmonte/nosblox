import { Component, type ErrorInfo, type ReactNode } from 'react';
import { uiError } from '../diag';

/** Plain-text report shown collapsed and selectable. The window never copies or sends it. */
export function crashDetails(error: unknown, componentStack?: string | null): string {
    const summary = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
    const stack = error instanceof Error ? error.stack ?? '' : '';
    const head = stack.startsWith(summary) ? stack : [summary, stack].filter(Boolean).join('\n');
    return [head, componentStack ? `Component stack:${componentStack}` : ''].filter(Boolean).join('\n\n');
}

// Clipboard access stays limited to identity settings, so details are selectable text instead.
function Details({ details }: { details: string }) {
    return <details className="crash-details"><summary>Technical details</summary><pre>{details}</pre></details>;
}

export function CrashFallback({ scope, details, retry }: { scope: 'screen' | 'window'; details: string; retry?: () => void }) {
    const reload = <button className={`btn ${scope === 'window' ? 'btn-play' : ''}`} onClick={() => window.location.reload()}>Reload window</button>;
    return scope === 'window'
        ? <div className="crash-window" role="alert"><div className="crash-panel"><span className="wordmark"><span className="mark" aria-hidden="true"/>nosblox</span>
            <h1>nosblox ran into a problem</h1>
            <p>The window stopped responding to an unexpected error. Reload to continue. Installs and uninstalls are recorded, and Repair finishes any that were interrupted.</p>
            <div className="actions">{reload}</div><Details details={details}/></div></div>
        : <div className="state-box error crash-screen" role="alert"><h2>This screen stopped working</h2>
            <p>An unexpected error interrupted it. The rest of nosblox still works.</p>
            <div className="actions">{retry && <button className="btn btn-play" onClick={retry}>Try again</button>}{reload}</div><Details details={details}/></div>;
}

type Crash = { error: unknown; componentStack: string | null };
/**
 * Keeps a rendering error from blanking the window. The window scope wraps the
 * whole app; the screen scope wraps one page so the header stays usable.
 */
export class ErrorBoundary extends Component<{ scope: 'screen' | 'window'; children: ReactNode }, { crash: Crash | null }> {
    state: { crash: Crash | null } = { crash: null };
    // Wrapped, so a falsy thrown value still counts as a crash.
    static getDerivedStateFromError(error: unknown) { return { crash: { error, componentStack: null } }; }
    componentDidCatch(error: unknown, info: ErrorInfo) {
        uiError(error instanceof Error ? `${error.name}: ${error.message}` : String(error), { source: 'react', scope: this.props.scope });
        this.setState({ crash: { error, componentStack: info.componentStack ?? null } });
    }
    render() {
        const { crash } = this.state;
        if (!crash) return this.props.children;
        return <CrashFallback scope={this.props.scope} details={crashDetails(crash.error, crash.componentStack)} retry={this.props.scope === 'screen' ? () => this.setState({ crash: null }) : undefined}/>;
    }
}
