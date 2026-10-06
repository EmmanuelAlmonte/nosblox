import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, LauncherPackage, PrimaryAction, ProgressStep } from '../api/types';
import { primaryAction } from '../api/policy';
import { gameLookup } from '../api/fixtures';
import { Cover } from './Cover';
import { Badge, messageOf } from './shared';
import './cards.css';

export function cardActionLabel(action: PrimaryAction): string {
    switch (action.kind) {
        case 'play': return 'Play';
        case 'setup': return 'Set up';
        case 'get-game': return `Get ${action.gameName}`;
        case 'blocked': return action.reason;
        case 'playing': return 'Playing';
    }
}

/** Consume only the injected mock session stream; errors remain with the caller. */
export async function launchFromCard(api: LauncherApi, id: string, update: (step: ProgressStep) => void): Promise<void> {
    for await (const step of api.launch(id))
        update(step);
}

export function PackageCard({ pkg, api, open }: {
    pkg: LauncherPackage;
    api: LauncherApi;
    open: (id: string, play?: boolean) => void;
}) {
    const [progress, setProgress] = useState<ProgressStep | null>(null);
    const [error, setError] = useState('');
    const launching = useRef(false);
    const mounted = useRef(true);
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
    const action = primaryAction(progress ? { ...pkg, state: progress.state } : pkg);
    const start = async () => {
        if (launching.current) return;
        launching.current = true;
        setError('');
        setProgress({ state: 'starting', message: 'Starting…', percent: 0 });
        try {
            await launchFromCard(api, pkg.id, step => { if (mounted.current) setProgress(step); });
        }
        catch (e) {
            if (mounted.current) { setProgress(null); setError(messageOf(e)); }
        }
        finally { launching.current = false; }
    };
    const label = cardActionLabel(action);
    return <article className="card package-card" aria-label={`${pkg.displayTitle}, by ${pkg.author}, ${pkg.games.map(g => gameLookup[g].name).join(' and ')}`}>
        <Cover games={pkg.games} port={pkg.kind === 'port'}/>
        <button className="card-details" onClick={() => open(pkg.id)} aria-label={`Details for ${pkg.displayTitle}`}><span className="card-details-label">Details</span></button>
        <div className="card-overlay">
            {action.kind === 'play' && <button className="btn btn-play" onClick={() => void start()}>Play</button>}
            {action.kind === 'setup' && <button className="btn btn-play" onClick={() => open(pkg.id, true)}>Set up</button>}
            {action.kind === 'playing' && <span className="card-playing">{progress?.state === 'starting' || pkg.state === 'starting' ? 'Starting…' : 'Playing'}</span>}
        </div>
        <div className="card-body">
            <div className="card-title">{pkg.displayTitle}</div>
            <div className="card-sub">{pkg.author}{pkg.repo && pkg.repo !== pkg.displayTitle ? ` · ${pkg.repo}` : ''}</div>
            <div className="card-tags"><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge>{pkg.maturity && <Badge>{pkg.maturity}</Badge>}{pkg.isLocal && <Badge>Local</Badge>}</div>
            {action.kind === 'get-game' ? <button className="card-get-game warn-text" aria-label={label} onClick={() => open(pkg.id)}><span className="card-get-status"><span aria-hidden="true">↓ </span>{label} →</span><span className="card-get-overlay" aria-hidden="true">{label}</span></button> : <div className={`ready card-readiness ${action.kind === 'blocked' ? 'warn-text' : 'ok-text'}`}><span aria-hidden="true">{action.kind === 'blocked' ? '⊘' : '✓'}</span>{action.kind === 'blocked' ? label : pkg.readiness}</div>}
            <div className="card-live" role="status" aria-live="polite">{progress ? progress.state === 'starting' ? 'Starting…' : progress.state === 'playing' ? 'Playing' : progress.message : ''}</div>
            {error && <div className="card-error" role="alert">{error}</div>}
        </div>
    </article>;
}
