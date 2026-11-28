import type { LauncherApi, UpdateItem, UpdatesReport } from '../api/types';
import { hasWindowFlow, stepLabel, updateBadgeKind, updateTexts } from '../api/updates';
import { Badge, Status, useLoad, type LoadState } from '../components/shared';
import './updates.css';
// HX14 Updates view (hub-redesign.md 3.3, 5.7): one row per installed entry, read from
// `nosblox updates --json`. It reads only. Each step that changes something runs in the existing
// flows of the item page (its setup stepper and consent screen); this page links there.

type UpdatesData = { report: UpdatesReport; openable: string[] };
export function UpdatesScreen({ api, revision, open, back, backLabel }: {
    api: LauncherApi; revision: number; open: (id: string) => void; back: () => void; backLabel: string;
}) {
    const [load, retry] = useLoad(async (): Promise<UpdatesData> => {
        const [report, catalog] = await Promise.all([api.getUpdates(), api.listCatalog().catch(() => [])]);
        return { report, openable: catalog.map(pkg => pkg.id) };
    }, revision);
    return <UpdatesContent load={load} retry={retry} open={open} back={back} backLabel={backLabel}/>;
}

export function UpdatesContent({ load, retry, open, back, backLabel }: {
    load: LoadState<UpdatesData>; retry: () => void; open: (id: string) => void; back: () => void; backLabel: string;
}) {
    const data = load.status === 'ready' ? load.data : null;
    return <section className="updates" aria-labelledby="updates-title">
        <button className="btn back" onClick={back}>← {backLabel}</button>
        <div className="page-head"><h1 id="updates-title" className="display">{updateTexts.title}</h1></div>
        <p className="updates-intro">{updateTexts.intro}</p>
        <p className="hint">{updateTexts.route}</p>
        <Status state={load} retry={retry}/>
        {data && !data.report.catalog && <div className="state-box"><p>{updateTexts.noCatalog}</p></div>}
        {data && data.report.catalog && data.report.items.length === 0 && <div className="state-box"><p>{updateTexts.empty}</p></div>}
        {data && data.report.items.length > 0 && <ul className="update-list">{data.report.items.map(item =>
            <li key={item.entry}><UpdateRow item={item} openable={data.openable.includes(item.entry)} open={open}/></li>)}</ul>}
    </section>;
}

export function UpdateRow({ item, openable, open }: { item: UpdateItem; openable: boolean; open: (id: string) => void }) {
    const status = updateTexts.status[item.status];
    const name = item.title ?? item.entry;
    return <article className="panel update-row" aria-label={name}>
        <div className="update-head"><h2><bdi>{name}</bdi></h2><Badge kind={updateBadgeKind[item.status]}>{status.label}</Badge></div>
        <p>{status.description}</p>
        {item.revocationReason && <p className="warn-text"><bdi>{updateTexts.revokedReason(item.revocationReason)}</bdi></p>}
        {item.status === 'installed-pin-unknown' && item.message && <p className="hint"><bdi>{item.message}</bdi></p>}
        <dl className="update-versions">
            <div><dt>{updateTexts.installed}</dt><dd><bdi>{item.installedVersion ?? updateTexts.none}</bdi></dd></div>
            <div><dt>{updateTexts.listed}</dt><dd><bdi>{item.listedVersion ?? updateTexts.none}</bdi></dd></div>
            {item.pendingVersions.length > 0 && <div><dt>{updateTexts.notReviewed}</dt><dd><bdi>{item.pendingVersions.join(', ')}</bdi></dd></div>}
        </dl>
        {item.status === 'update-available' && item.changedFiles > 0 && <p className="hint">{updateTexts.changedFiles(item.changedFiles)}</p>}
        {item.interrupted && <p className="warn-text">{updateTexts.interrupted}</p>}
        {item.steps.length > 0 && <><h3>{updateTexts.stepsTitle}</h3><ol className="update-steps">{item.steps.map(step =>
            <li key={step.order}><bdi>{stepLabel(step)}</bdi></li>)}</ol></>}
        {openable && <div className="actions"><button className="btn" onClick={() => open(item.entry)}>{updateTexts.openEntry(name)}</button></div>}
        {item.steps.length > 0 && (!openable ? <p className="hint">{updateTexts.noFlow}</p>
            : item.steps.some(step => !hasWindowFlow(step)) && <p className="hint">{updateTexts.someNoFlow}</p>)}
    </article>;
}
