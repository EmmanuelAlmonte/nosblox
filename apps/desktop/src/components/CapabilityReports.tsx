import { useState } from 'react';
import type { InstallPlan, LauncherApi, LauncherPackage } from '../api/types';
import { MAX_NAME_TEXT, readEvidence, reportTexts, reportViews, type ReportView } from '../api/reports';
import { untrustedText } from '../api/socialMapping';
import { messageOf } from './shared';
import './reports.css';
// What nosblox read in a file, and what it checked (docs/design/verification-and-tips.md 2.4, 2.5, 2.7).
// A report says what code can do; an approval is consent. Nothing here is drawn as a verdict:
// no tick, no "ok" colour, and a file nosblox could not read never shows an empty list.

/** One file's state: the capability list with counts, the notes, the fixed sentence and the diff. */
export function ReportBlock({ view }: { view: ReportView }) {
    const notes = view.notes.length > 0 && <p className="report-notes">{reportTexts.state.notesLead} {view.notes.map((note, index) => <span key={index}>{index > 0 && '; '}<bdi>{note}</bdi></span>)}.</p>;
    const sentence = view.sentence && <p className="report-state">{view.sentence}</p>;
    return <div className="report" data-report={view.state}>
        {view.lead && <p className="report-lead">{view.lead}</p>}
        {view.capabilities.length > 0 && <ul className="list report-caps">{view.capabilities.map((capability, index) => <li key={`${capability.id}-${index}`}>
            <b><bdi>{capability.text}</bdi></b> ({capability.count.toLocaleString('en-US')})
            {capability.evidence.length > 0 && <details className="report-evidence">
                <summary>{reportTexts.state.evidenceLead}{capability.count > capability.evidence.length && ` (${capability.evidence.length} of ${capability.count.toLocaleString('en-US')})`}</summary>
                <ul>{capability.evidence.map((entry, at) => <li key={at}><code><bdi>{entry}</bdi></code></li>)}</ul>
            </details>}
        </li>)}</ul>}
        {/* A full report with no capability says so first, then its notes (2.5). */}
        {view.state === 'full-none' ? <>{sentence}{notes}</> : <>{notes}{sentence}</>}
        {view.diff.map((line, index) => <p className="report-diff" key={index}>{line}</p>)}
    </div>;
}

/** Files by name and exact hash, each with its state. Names come from the plan or a file: shown bounded. */
export function ReportList({ views }: { views: readonly ReportView[] }) {
    return <ul className="list report-files">{views.map(view => <li key={`${view.name}-${view.sha256}`}>
        <b><bdi>{untrustedText(view.name, MAX_NAME_TEXT)}</bdi></b><br/>SHA-256 <code>{view.sha256}</code>
        <ReportBlock view={view}/>
    </li>)}</ul>;
}

/** The local records behind the trust badge. Every outcome is plain text in one colour. */
export function EvidenceList({ evidence }: { evidence: unknown }) {
    const view = readEvidence(evidence);
    return <div className="evidence">
        <p className="evidence-title">{reportTexts.evidence.title}</p>
        {view ? <dl className="evidence-rows">{view.rows.map((row, index) => <div key={`${row.id}-${index}`}><dt><bdi>{row.name}</bdi></dt><dd><bdi>{row.outcome}</bdi></dd></div>)}</dl>
            : <p className="hint">{reportTexts.evidence.none}</p>}
    </div>;
}

/** The views of every file a plan covers, for a list of the whole package. */
export const planViews = (plan: InstallPlan): ReportView[] =>
    reportViews(plan.reportFiles ?? [], plan.capabilityReports, plan.capabilityDiffs, plan.capabilityUnavailable);

/**
 * "What this mod's code can do" on the package page: the manifest's runtime-download
 * declaration, and the capability reports from the plan. The plan is read only when the
 * player asks; opening the page starts nothing.
 */
export function PackageCapabilities({ api, pkg }: { api: Pick<LauncherApi, 'planInstall'>; pkg: Pick<LauncherPackage, 'id' | 'runtimeDownloads' | 'runtimeDownloadDescription'> }) {
    const [plan, setPlan] = useState<InstallPlan | null>(null);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState('');
    const show = async () => {
        setBusy(true); setError('');
        try { setPlan(await api.planInstall(pkg.id)); }
        catch (e) { setError(messageOf(e)); }
        finally { setBusy(false); }
    };
    const views = plan ? planViews(plan) : [];
    return <div className="cap">
        {pkg.runtimeDownloads && <p><b>{reportTexts.runtimeDownloads}</b> {reportTexts.runtimeDownloadsLimit}</p>}
        {pkg.runtimeDownloads && pkg.runtimeDownloadDescription && <p>{reportTexts.ownWords} <bdi>{untrustedText(pkg.runtimeDownloadDescription, 500)}</bdi></p>}
        {!plan && <><p>{reportTexts.panel.lead}</p><button className="btn" disabled={busy} onClick={() => void show()}>{busy ? reportTexts.panel.reading : reportTexts.panel.show}</button></>}
        {error && <p className="error-text" role="alert">{error}</p>}
        {plan && (views.length > 0 ? <ReportList views={views}/> : <p>{reportTexts.state.missing(reportTexts.unavailableOther)}</p>)}
    </div>;
}
