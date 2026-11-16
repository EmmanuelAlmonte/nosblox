import type { InstallConfirmation, InstallPlan } from '../../api/types';
import { reportTexts } from '../../api/reports';
import { untrustedText } from '../../api/socialMapping';
import { EvidenceList, ReportBlock, ReportList } from '../CapabilityReports';
import { CheckPanel } from '../checks/CheckBadges';
import type { CheckFact } from '../checks/checkFacts';
import { canAgree, canDownloadFirst, consentView, type ConsentView } from './consent';
import { consentTexts } from './setupTexts';
// "Here's exactly what will happen" (hub redesign 5.3, D10): one screen per new hash. It shows
// what will download, what changes on the PC, what each file to approve can do and what nosblox
// checked; "Details" holds the whole plan with its digest. One click sends one install call.

/** The separate download step: runs `fetch` for the reviewed digest, then the plan is read again. */
export interface DownloadStep { start: () => void; busy: boolean; error: string; }

const bytes = (size: number) => size.toLocaleString('en-US');
const MAX_SOURCE = 300;

/** The whole plan: every write, overwrite, kept file, outside folder, download, native file and the digest. */
export function PlanDetails({ plan, view }: { plan: InstallPlan; view: ConsentView }) {
    const t = consentTexts.details;
    const kept = plan.keptInPlace ?? [];
    const notes = plan.componentNotes ?? [];
    const downloads = plan.downloads ?? [];
    const paths = (items: string[], empty: string) => items.length ? <ul className="list">{items.map(path => <li key={path}><code>{path}</code></li>)}</ul> : <p>{empty}</p>;
    return <div className="confirm-box plan-details">
        <p>{t.lead}</p>
        <h3>{t.gameFolder}</h3><code>{plan.gameRoot ?? t.notDetected}</code>
        <h3>{t.adds}</h3>{paths(plan.adds, t.noAdds)}
        <h3>{t.overwrites}</h3>{paths(plan.overwrites, t.noOverwrites)}
        {kept.length > 0 && <><h3>{t.kept}</h3><p>{t.keptNote}</p>{paths(kept, '')}</>}
        {notes.length > 0 && <><h3>{t.tools}</h3><ul className="list">{notes.map(item => <li key={item.id}>{item.note}</li>)}</ul></>}
        <h3>{t.outside}</h3>{plan.externalState.length ? <ul className="list">{plan.externalState.map(item => <li key={item}>{item}</li>)}</ul> : <p>{t.none}</p>}
        {plan.firstLaunch.length > 0 && <><h3>{t.firstLaunch}</h3><ul className="list">{plan.firstLaunch.map(note => <li key={note}>{note}</li>)}</ul></>}
        {downloads.length > 0 && <><h3>{t.downloads}</h3><ul className="list">{downloads.map(file => <li key={`${file.filename}-${file.sha256}`}><b>{file.filename}</b> · {consentTexts.download.bytes(bytes(file.size))}<br/>{t.from} <code>{untrustedText(file.source_url, MAX_SOURCE)}</code><br/>{t.sha256} <code>{file.sha256}</code></li>)}</ul></>}
        {view.native.length > 0 && <><h3>{reportTexts.panel.approveHeading}</h3><ul className="list">{view.native.map(file => <li key={`${file.name}-${file.sha256}`}><b>{file.name}</b> · {consentTexts.download.bytes(bytes(file.size))}<br/>{t.sha256} <code>{file.sha256}</code><br/>{t.from} <code>{file.source}</code></li>)}</ul></>}
        {view.others.length > 0 && <><h3>{reportTexts.panel.otherHeading}</h3><ReportList views={view.others}/></>}
        {plan.evidence !== undefined && plan.evidence !== null && <><h3>{reportTexts.panel.checksHeading}</h3><EvidenceList evidence={plan.evidence}/></>}
        <h3>{t.digest}</h3>{plan.digest ? <><code>{plan.digest}</code><p className="hint">{t.digestNote}</p></> : <p>{t.notDetected}</p>}
        <p>{t.uninstall}</p>
    </div>;
}

export function ConsentScreen({ plan, mock, pending = false, busy = false, facts, onHowChecks, onAgree, onGoBack, onNotNow, download }: {
    plan: InstallPlan;
    mock: boolean;
    /** The plan is being read again after a download: no file state is on screen, so consent stays off. */
    pending?: boolean;
    busy?: boolean;
    facts: readonly CheckFact[];
    onHowChecks: () => void;
    /** The one click: the exact confirmation for this plan. */
    onAgree: (confirmation: InstallConfirmation) => void;
    /** Missing requirements: back to Get the files. */
    onGoBack: () => void;
    onNotNow: () => void;
    download?: DownloadStep;
}) {
    const t = consentTexts;
    const view = consentView(plan, { pending, mock });
    const downloads = plan.downloads ?? [];
    const agree = canAgree(view) && !busy && !download?.busy;
    const gate = view.gate;
    const outside = plan.externalState.length;
    return <div className="consent">
        <h3 className="consent-title">{t.title}</h3>
        <div className="consent-cards">
            <div className="consent-card"><span className="consent-label">{t.download.label}</span>
                {downloads.length > 0 ? <ul className="consent-list">{downloads.map(file => <li key={`${file.filename}-${file.sha256}`}><b>{file.filename}</b><span>{t.download.bytes(bytes(file.size))}</span><span><bdi>{t.download.from(untrustedText(file.source_url, MAX_SOURCE))}</bdi></span></li>)}</ul>
                    : <><b>{t.download.none}</b><span>{t.download.noneNote}</span></>}
            </div>
            <div className="consent-card"><span className="consent-label">{t.pc.label}</span>
                <b>{t.pc.adds(plan.adds.length)}</b>
                <span>{plan.overwrites.length ? t.pc.overwrites(plan.overwrites.length) : t.pc.noOverwrites}</span>
                {outside > 0 && <span>{t.pc.outside(outside)}</span>}
                <span>{t.pc.note}</span>
            </div>
            <div className="consent-card"><span className="consent-label">{t.run.label}</span>
                {view.native.length > 0 ? <><b>{t.run.needs(view.native.length)}</b><ul className="consent-list">{view.native.map(file => <li key={`${file.name}-${file.sha256}`}><bdi>{file.name}</bdi></li>)}</ul></>
                    : <><b>{plan.trustApprovalRequired ? t.agreeVersion : t.run.none}</b>{!plan.trustApprovalRequired && <span>{t.run.noneNote}</span>}</>}
            </div>
        </div>
        {view.native.length > 0 && <section className="consent-caps"><h4>{t.capsTitle}</h4>
            <ul className="list report-files">{view.native.map(file => <li key={`${file.name}-${file.sha256}`}><b><bdi>{file.name}</bdi></b>{file.view && <ReportBlock view={file.view}/>}</li>)}</ul>
            {pending && <p role="status">{reportTexts.state.pending}</p>}
        </section>}
        {view.native.length === 0 && pending && <p role="status">{reportTexts.state.pending}</p>}
        {view.needsDownload && <div className="notice"><p>{reportTexts.downloadFirst}</p><p className="hint">{t.downloadNote}</p>
            {download && <button className="btn" disabled={!canDownloadFirst(plan, view) || download.busy || busy} onClick={download.start}>{download.busy ? reportTexts.downloading : reportTexts.downloadButton}</button>}
        </div>}
        {download?.error && <p className="error-text" role="alert">{download.error}</p>}
        <CheckPanel facts={facts} onHowChecks={onHowChecks} headingLevel={3}/>
        <details className="disclosure consent-details"><summary>{t.details.title}</summary><PlanDetails plan={plan} view={view}/></details>
        {gate.kind === 'missing' && <div className="warn-text consent-missing"><b>{t.missingTitle}</b><ul className="list">{gate.items.map(item => <li key={item}>{item}</li>)}</ul></div>}
        {gate.kind === 'blocked' && <p className="warn-text">{reportTexts.evidence.blockedNotice}</p>}
        {gate.kind === 'reports' && <p className="hint">{reportTexts.panel.consentOff}</p>}
        {gate.kind === 'digest' && <p className="hint">{t.noDigest}</p>}
        {gate.kind !== 'missing' && gate.kind !== 'blocked' && <div className="consent-agree-text"><p>{t.agreeLead}</p><ul className="list">
            {plan.downloadApprovalRequired && <li>{t.agreeDownload}</li>}
            <li>{t.agreeWrite}</li>
            {plan.trustApprovalRequired && <li>{view.native.length > 0 ? t.agreeNative : t.agreeVersion}</li>}
        </ul>{plan.trustApprovalRequired && <p className="hint">{t.consentNote}</p>}</div>}
        <div className="actions consent-actions">
            {gate.kind === 'missing' ? <button className="btn btn-play" onClick={onGoBack}>{t.goBack}</button>
                : <button className="btn btn-play" disabled={!agree} onClick={() => { if (view.gate.kind === 'ready') onAgree(view.gate.confirmation); }}>{t.agree}</button>}
            <button className="btn" onClick={onNotNow}>{t.notNow}</button>
        </div>
    </div>;
}
