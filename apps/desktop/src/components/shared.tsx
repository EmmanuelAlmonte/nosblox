import { useContext, useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { SignerApprovalBanner, SignerApprovalContext } from './SignerApprovalBanner';
import { dataCache, recall, remember } from '../api/cache';
export type LoadState<T> = {
    status: 'loading';
} | {
    status: 'error';
    message: string;
} | {
    status: 'ready';
    data: T;
    /** The data shown is the previous result while a reload (after an action) runs. */
    refreshing?: boolean;
};
export type ToastTone = 'success' | 'info' | 'error';
/**
 * Window-level notification for an action the player started. Toasts time out (errors 8 s, others
 * 5 s), an identical one is not stacked, and at most three show. Background polls and retries
 * never toast: their errors stay inline on the page.
 */
export type Notify = (message: string, tone?: ToastTone) => void;
export const messageOf = (error: unknown): string => error instanceof Error ? error.message : 'The action could not finish. Try again.';
/**
 * Loads `loader` whenever `key` changes. With `cache`, a revisit starts from the data this
 * screen last showed (recall), a reload keeps the old data on screen marked refreshing, and
 * the API's data-change events reload quietly (stale-while-revalidate, src/api/cache.ts).
 */
export function useLoad<T>(loader: () => Promise<T>, key: string | number, cache?: { api: object; memo: string }): [
    LoadState<T>,
    () => void
] {
    const [state, setState] = useState<LoadState<T>>(() => {
        const data = cache ? recall<T>(cache.api, cache.memo) : undefined;
        return data === undefined ? { status: 'loading' } : { status: 'ready', data };
    });
    const [retry, setRetry] = useState(0);
    const [changed, setChanged] = useState(0);
    const loaderRef = useRef(loader);
    loaderRef.current = loader;
    const cacheRef = useRef(cache);
    cacheRef.current = cache;
    const lastKey = useRef<string | null>(null);
    const quiet = useRef(false);
    const api = cache?.api;
    useEffect(() => {
        const source = api ? dataCache(api) : null;
        return source?.onDataChange(() => { quiet.current = true; setChanged(n => n + 1); });
    }, [api]);
    useEffect(() => {
        let current = true;
        const memo = cacheRef.current;
        const trigger = `${key}|${retry}`;
        // The first load and data-change reloads keep the screen as it is; a new key or a retry shows it reloading.
        const visible = lastKey.current !== null && lastKey.current !== trigger && !quiet.current;
        lastKey.current = trigger;
        quiet.current = false;
        if (visible) setState(previous => memo && previous.status === 'ready' ? { status: 'ready', data: previous.data, refreshing: true } : { status: 'loading' });
        const generation = memo ? dataCache(memo.api)?.dataGeneration() ?? 0 : 0;
        void loaderRef.current().then(data => {
            if (!current) return;
            if (memo) remember(memo.api, memo.memo, data, generation);
            setState({ status: 'ready', data });
        }, error => { if (current)
            setState({ status: 'error', message: messageOf(error) }); });
        return () => { current = false; };
    }, [key, retry, changed]);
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
    if (state.status === 'ready' && state.refreshing)
        return <p className="hint refreshing" aria-live="polite">Refreshing…</p>;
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
