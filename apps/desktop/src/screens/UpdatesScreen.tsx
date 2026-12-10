import type { LauncherApi, UpdateItem, UpdatesReport } from '../api/types';
import { hasWindowFlow, rowFlow, stepLabel, updateBadgeKind, updateTexts } from '../api/updates';
import type { ItemFlow } from '../router';
import { Badge, Status, useLoad, type LoadState } from '../components/shared';
import './updates.css';
// HX14 Updates view (hub-redesign.md 3.3, 5.7): one row per installed entry, read from
// `nosblox updates --json`. It reads only. Each step that changes something runs in the flows of
// the item page (its setup stepper, consent screen and confirmations); a row's one button opens
// that page at the first step, which asks first. There is never a one-click apply here.

type UpdatesData = { report: UpdatesReport; openable: string[] };
/** Opens the item page, at `flow`'s first step when given. */
type Open = (id: string, flow: ItemFlow | null) => void;
export function UpdatesScreen({ api, revision, open, back, backLabel }: {
    api: LauncherApi; revision: number; open: Open; back: () => void; backLabel: string;
}) {
    const [load, retry] = useLoad(async (): Promise<UpdatesData> => {
        const [report, catalog] = await Promise.all([api.getUpdates(), api.listCatalog().catch(() => [])]);
        return { report, openable: catalog.map(pkg => pkg.id) };
    }, revision);
    return <UpdatesContent load={load} retry={retry} open={open} back={back} backLabel={backLabel}/>;
}

export function UpdatesContent({ load, retry, open, back, backLabel }: {
    load: LoadState<UpdatesData>; retry: () => void; open: Open; back: () => void; backLabel: string;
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
            <li key={item.entry}><UpdateRow item={item} openable={item.release || data.openable.includes(item.entry)} open={open}/></li>)}</ul>}
    </section>;
}

export function UpdateRow({ item, openable, open }: { item: UpdateItem; openable: boolean; open: Open }) {
    const status = updateTexts.status[item.status];
    const name = item.title ?? item.entry;
    const flow = openable ? rowFlow(item) : null;
    return <article className="panel update-row" aria-label={name}>
        <div className="update-head"><h2><bdi>{name}</bdi></h2><Badge kind={updateBadgeKind[item.status]}>{status.label}</Badge></div>
        <p>{status.description}</p>
        {item.revocationReason && <p className="warn-text"><bdi>{updateTexts.revokedReason(item.revocationReason)}</bdi></p>}
        {item.revocationScope?.kind === 'release' && <p className="hint">{updateTexts.revokedRelease}</p>}
        {item.status === 'installed-pin-unknown' && item.message && <p className="hint"><bdi>{item.message}</bdi></p>}
        <dl className="update-versions">
            <div><dt>{updateTexts.installed}</dt><dd><bdi>{item.installedVersion ?? updateTexts.none}</bdi></dd></div>
            <div><dt>{updateTexts.listed}</dt><dd><bdi>{item.listedVersion ?? updateTexts.none}</bdi></dd></div>
            {item.pendingVersions.length > 0 && <div><dt>{updateTexts.notReviewed}</dt><dd><bdi>{item.pendingVersions.join(', ')}</bdi></dd></div>}
            {item.revocationScope?.kind === 'hash' && <div><dt>{updateTexts.revokedHash}</dt><dd><code>{item.revocationScope.sha256}</code></dd></div>}
        </dl>
        {item.changedArtifacts.length > 0 && <details className="disclosure">
            <summary>{updateTexts.artifactPins}</summary>
            <p className="hint">{updateTexts.artifactScope}</p>
            <ul className="update-steps">{item.changedArtifacts.map(artifact => <li key={artifact.id}>
                <bdi>{artifact.filename ?? artifact.id}</bdi>
                <dl className="update-versions">
                    <div><dt>{updateTexts.previousPin}</dt><dd>{artifact.previousSha256 ? <code>{artifact.previousSha256}</code> : updateTexts.none}</dd></div>
                    <div><dt>{updateTexts.nextPin}</dt><dd><code>{artifact.sha256}</code></dd></div>
                </dl>
            </li>)}</ul>
        </details>}
        {item.interrupted && <p className="warn-text">{updateTexts.interrupted}</p>}
        {item.steps.length > 0 && <><h3>{updateTexts.stepsTitle}</h3><ol className="update-steps">{item.steps.map(step =>
            <li key={step.order}><bdi>{stepLabel(step)}</bdi></li>)}</ol></>}
        {openable && <div className="actions">{flow
            ? <button className="btn" onClick={() => open(item.entry, flow)}>{updateTexts.flows[flow]}</button>
            : <button className="btn" onClick={() => open(item.entry, null)}>{updateTexts.openEntry(name)}</button>}</div>}
        {flow && <p className="hint">{updateTexts.flowNote}</p>}
        {item.steps.length > 0 && (!openable ? <p className="hint">{updateTexts.noFlow}</p>
            : item.steps.some(step => !hasWindowFlow(step)) && <p className="hint">{updateTexts.someNoFlow}</p>)}
    </article>;
}
