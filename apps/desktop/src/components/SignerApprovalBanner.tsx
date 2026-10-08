import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from 'react';
import type { SignerApi, SignerAuthRequest } from '../api/types';
import { socialErrorMessage } from '../api/socialErrors';
import './social.css';

interface SignerApprovalState {
    request: SignerAuthRequest | null;
    busy: boolean;
    error: string;
    open(): Promise<void>;
    dismiss(): void;
    dialogDepth: number;
    topDialog: string | null;
    registerDialog(id: string): () => void;
}
export const SignerApprovalContext = createContext<SignerApprovalState | null>(null);

export function SignerApprovalProvider({ api, children }: { api: SignerApi; children: ReactNode }) {
    const [approval, setApproval] = useState<{ request: SignerAuthRequest | null; busy: boolean; error: string }>({ request: null, busy: false, error: '' });
    const [dialogs, setDialogs] = useState<string[]>([]);
    const registerDialog = useCallback((id: string) => {
        setDialogs(current => [...current, id]);
        return () => setDialogs(current => current.filter(dialog => dialog !== id));
    }, []);
    useEffect(() => {
        let live = true;
        let stop: (() => void) | undefined;
        void api.onSignerAuthUrl(request => {
            if (live) setApproval({ request, busy: false, error: '' });
        }).then(unlisten => { if (live) stop = unlisten; else unlisten(); }, error => {
            if (live) setApproval({ request: null, busy: false, error: socialErrorMessage(error) });
        });
        return () => { live = false; stop?.(); };
    }, [api]);
    const open = async () => {
        const request = approval.request;
        if (!request || approval.busy) return;
        setApproval({ request, busy: true, error: '' });
        try { await api.openSignerAuthUrl(request.url); }
        catch (error) { setApproval(current => current.request === request ? { ...current, error: socialErrorMessage(error) } : current); }
        finally { setApproval(current => current.request === request ? { ...current, busy: false } : current); }
    };
    return <SignerApprovalContext.Provider value={{ ...approval, open, dismiss: () => setApproval({ request: null, busy: false, error: '' }),
        dialogDepth: dialogs.length, topDialog: dialogs.at(-1) ?? null, registerDialog }}>{children}</SignerApprovalContext.Provider>;
}

export function SignerApprovalBanner({ dialogId }: { dialogId?: string }) {
    const approval = useContext(SignerApprovalContext);
    if (!approval || (dialogId === undefined ? approval.dialogDepth > 0 : approval.topDialog !== dialogId)) return null;
    if (!approval.request && !approval.error) return null;
    return <section className="signer-approval panel" aria-label="Signer approval">
        {approval.request && <><p role="status">Your signer app asks you to approve in your browser ({approval.request.host}).</p>
        <button className="btn" disabled={approval.busy} onClick={() => void approval.open()}>Open</button></>}
        <button className="btn" onClick={approval.dismiss}>Dismiss</button>
        {approval.error && <p className="error-text" role="alert">{approval.error}</p>}
    </section>;
}
