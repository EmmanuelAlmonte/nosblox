import { useEffect, useState } from 'react';
import type { SignerApi, SignerAuthRequest } from '../api/types';
import { socialErrorMessage } from '../api/socialErrors';
import './social.css';

export function SignerApprovalBanner({ api }: { api: SignerApi }) {
    const [approval, setApproval] = useState<{ request: SignerAuthRequest | null; busy: boolean; error: string }>({ request: null, busy: false, error: '' });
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
    if (!approval.request && !approval.error) return null;
    return <section className="signer-approval panel" aria-label="Signer approval">
        {approval.request && <><p role="status">Your signer app asks you to approve in your browser ({approval.request.host}).</p>
        <button className="btn" disabled={approval.busy} onClick={() => void open()}>Open</button></>}
        <button className="btn" onClick={() => setApproval({ request: null, busy: false, error: '' })}>Dismiss</button>
        {approval.error && <p className="error-text" role="alert">{approval.error}</p>}
    </section>;
}
