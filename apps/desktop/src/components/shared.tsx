import { useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { SignerApprovalBanner, SignerApprovalContext } from './SignerApprovalBanner';
export type LoadState<T> = {
    status: 'loading';
} | {
    status: 'error';
    message: string;
} | {
    status: 'ready';
    data: T;
};
export type ToastTone = 'success' | 'info' | 'error';
/** Window-level notification. Errors stay until dismissed; other tones time out. */
export type Notify = (message: string, tone?: ToastTone) => void;
export const messageOf = (error: unknown): string => error instanceof Error ? error.message : 'The action could not finish. Try again.';
export function useLoad<T>(loader: () => Promise<T>, key: string | number): [
    LoadState<T>,
    () => void
] {
    const [state, setState] = useState<LoadState<T>>({ status: 'loading' });
    const [retry, setRetry] = useState(0);
    const loaderRef = useRef(loader);
    loaderRef.current = loader;
    useEffect(() => {
        let current = true;
        setState({ status: 'loading' });
        void loaderRef.current().then(data => { if (current)
            setState({ status: 'ready', data }); }, error => { if (current)
            setState({ status: 'error', message: messageOf(error) }); });
        return () => { current = false; };
    }, [key, retry]);
    return [state, () => setRetry(n => n + 1)];
}
export function Status({ state, retry, empty, children }: {
    state: LoadState<unknown>;
    retry: () => void;
    empty?: boolean;
    children?: ReactNode;
}) {
    if (state.status === 'loading')
        return <div className="state-box" role="status"><span className="loading-dot"/>Loading…</div>;
    if (state.status === 'error' && state.message.startsWith('No package available'))
        return <div className="state-box"><h2>Nothing here yet</h2><p>{state.message}</p></div>;
    if (state.status === 'error')
        return <div className="state-box error" role="alert"><p>{state.message}</p><button className="btn" onClick={retry}>Retry</button></div>;
    if (empty)
        return <div className="state-box"><h2>Nothing here yet</h2><p>There’s nothing to show yet.</p>{children}</div>;
    return null;
}
export function Dialog({ title, children, onClose, restoreFocus }: {
    title: string;
    children: ReactNode;
    onClose: () => void;
    restoreFocus?: HTMLElement | null;
}) {
    const dialog = useRef<HTMLDialogElement>(null);
    const heading = useId();
    const registerDialog = useContext(SignerApprovalContext)?.registerDialog;
    const closeRef = useRef(onClose);
    closeRef.current = onClose;
    useEffect(() => {
        const node = dialog.current!;
        const previous = restoreFocus ?? document.activeElement;
        node.showModal();
        const unregister = registerDialog?.(heading);
        return () => { unregister?.(); node.close(); if (previous instanceof HTMLElement && previous.isConnected && previous !== document.body)
            previous.focus();
        else
            document.getElementById('stage')?.focus(); };
    }, [registerDialog, heading]);
    return <dialog ref={dialog} aria-labelledby={heading} onCancel={event => { event.preventDefault(); closeRef.current(); }} onKeyDown={event => {
            // Native modal dialogs make the rest of the window inert. Explicit wrap also
            // keeps Tab within the dialog on WebView versions with different defaults.
            if (event.key !== 'Tab')
                return;
            const nodes = Array.from(dialog.current!.querySelectorAll<HTMLElement>('button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex="0"]')).filter(n => n.getClientRects().length > 0);
            const first = nodes[0];
            const last = nodes.at(-1);
            if (!first || !last) {
                event.preventDefault();
                return;
            }
            if (event.shiftKey && (document.activeElement === first || document.activeElement === dialog.current)) {
                event.preventDefault();
                last.focus();
            }
            else if (!event.shiftKey && document.activeElement === last) {
                event.preventDefault();
                first.focus();
            }
        }}><div className="modal-heading"><h2 id={heading}>{title}</h2><button className="small-btn" aria-label="Close dialog" onClick={onClose}>×</button></div><SignerApprovalBanner dialogId={heading}/>{children}</dialog>;
}
export function Badge({ kind, children }: {
    kind?: 'port' | 'mashup' | 'ok' | 'warn' | 'bad' | 'plain';
    children: ReactNode;
}) { return <span className={`badge b-${kind ?? 'plain'}`}>{children}</span>; }
