import { useEffect, useState } from 'react';
import type { LauncherApi, ZapNetwork } from '../api/types';
import { zapTexts } from '../api/zap';
import './zap.css';
// The mark of a regtest lab build (cargo feature `zap-lab`): a private Lightning test network on
// this PC. It stays in the app shell on every screen so a lab build is never taken for the real app.
// A normal build (`mainnet`) draws nothing, and so does a network that could not be read: the tip
// dialog asks for itself and refuses to go on without an answer.

export function LabBanner({ api }: { api: Pick<LauncherApi, 'zap'> }) {
    const [network, setNetwork] = useState<ZapNetwork | null>(null);
    useEffect(() => {
        let live = true;
        void (async () => api.zap.network())().then(found => { if (live) setNetwork(found); }, () => undefined);
        return () => { live = false; };
    }, [api]);
    return network === 'regtest' ? <p className="lab-banner" role="status">{zapTexts.lab.banner}</p> : null;
}
