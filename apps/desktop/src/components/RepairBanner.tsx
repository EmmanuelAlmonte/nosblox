import { useState } from 'react';
import type { LauncherApi, LauncherPackage, ProgressStep } from '../api/types';
import { Dialog, messageOf, useLoad, type Notify } from './shared';
import { repairTexts } from './setup/setupTexts';
import './setup/stepper.css';
// The start-up repair prompt (hub redesign 5.9, HX6): an install or remove that did not finish is
// found from the CLI status the catalog already reads, and fixed with one Repair in the window,
// through the existing repair call (resume or roll back, explicitly confirmed). A game session
// that could not be confirmed is a different recovery (reboot proof or full inventory plus your
// confirmation) that the window does not run yet: the banner says so and names the command.

/** Packages with an unfinished install or remove, or an unconfirmed game session. */
export function unfinishedPackages(catalog: readonly LauncherPackage[]): LauncherPackage[] {
    return catalog.filter(pkg => pkg.interrupted || !!pkg.sessionError);
}

/** The plain result of a repair, claimed only from the final state that proves it. */
export function repairResult(title: string, outcome: { last: ProgressStep | null } | { error: string }): string {
    if ('error' in outcome) return repairTexts.failed(title, outcome.error);
    if (outcome.last?.state === 'installed') return repairTexts.installed(title);
    if (outcome.last?.state === 'restored') return repairTexts.restored(title);
    return repairTexts.unconfirmed(title);
}

/** Runs the existing repair call with explicit confirmation and returns its plain result. */
export async function runRepair(api: Pick<LauncherApi, 'repair'>, pkg: Pick<LauncherPackage, 'id' | 'title'>, rollback: boolean): Promise<string> {
    if (!api.repair) return repairTexts.unconfirmed(pkg.title);
    try {
        let last: ProgressStep | null = null;
        for await (const step of api.repair(pkg.id, rollback, true)) last = step;
        return repairResult(pkg.title, { last });
    }
    catch (error) { return repairResult(pkg.title, { error: messageOf(error) }); }
}

export function RepairBannerContent({ packages, canRepair, busy, result, onRepair }: {
    packages: readonly LauncherPackage[];
    canRepair: boolean;
    busy: string | null;
    result: string;
    onRepair: (pkg: LauncherPackage) => void;
}) {
    if (packages.length === 0 && !result) return null;
    return <section className="repair-banner" aria-label={repairTexts.label}>
        {packages.map(pkg => pkg.sessionError
            ? <div key={pkg.id} className="repair-row"><p><b>{repairTexts.sessionTitle(pkg.title)}</b> {repairTexts.sessionBody}</p>
                <details className="disclosure"><summary>{repairTexts.sessionHow}</summary><p>{repairTexts.sessionCommand} <code>nosblox recover-sessions {pkg.id} --confirm-closed</code></p></details></div>
            : <div key={pkg.id} className="repair-row"><p><b>{repairTexts.interrupted(pkg.title)}</b> {pkg.gameMissing ? repairTexts.interruptedMissingBody : repairTexts.interruptedBody}</p>
                {canRepair && !pkg.gameMissing && <button className="btn" disabled={busy !== null} onClick={() => onRepair(pkg)}>{busy === pkg.id ? repairTexts.repairing : repairTexts.repair}</button>}</div>)}
        {result && <p role="status" className="repair-result">{result}</p>}
    </section>;
}

export function RepairBanner({ api, revision, changed, notify }: { api: LauncherApi; revision: number; changed: () => void; notify: Notify }) {
    const [load] = useLoad(() => api.listCatalog(), revision, { api, memo: 'catalog' });
    const [asking, setAsking] = useState<LauncherPackage | null>(null);
    const [rollback, setRollback] = useState(false);
    const [busy, setBusy] = useState<string | null>(null);
    const [result, setResult] = useState('');
    const packages = load.status === 'ready' ? unfinishedPackages(load.data) : [];
    const repair = (pkg: LauncherPackage, back: boolean) => {
        setAsking(null);
        setBusy(pkg.id);
        setResult('');
        void runRepair(api, pkg, back).then(message => {
            setBusy(null);
            setResult(message);
            notify(message, message === repairTexts.installed(pkg.title) || message === repairTexts.restored(pkg.title) ? 'success' : 'error');
            changed();
        });
    };
    return <>
        <RepairBannerContent packages={packages} canRepair={!!api.repair} busy={busy} result={result} onRepair={pkg => { setRollback(false); setAsking(pkg); }}/>
        {asking && <Dialog title={repairTexts.title(asking.title)} onClose={() => setAsking(null)}><p>{repairTexts.body}</p>
            <label className="check"><input type="checkbox" checked={rollback} onChange={e => setRollback(e.target.checked)}/>{repairTexts.rollback}</label>
            <div className="actions"><button className="btn btn-play" onClick={() => repair(asking, rollback)}>{repairTexts.confirm}</button><button className="btn" onClick={() => setAsking(null)}>{repairTexts.cancel}</button></div>
        </Dialog>}
    </>;
}
