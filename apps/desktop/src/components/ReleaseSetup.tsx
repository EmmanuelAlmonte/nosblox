import { useEffect, useRef, useState } from 'react';
import type { LauncherApi, ReleaseApproval, ReleasePlan } from '../api/types';
import { manualFiles, needsDownload, releaseApproved, releaseSetUp, toApprove } from '../api/release';
import { portError } from '../api/ports';
import { reportTexts } from '../api/reports';
import { CheckPanel } from './checks/CheckBadges';
import { checksBlock, type CheckFact } from './checks/checkFacts';
import { SetupStepper, currentStep, type SetupStep } from './setup/SetupStepper';
import { consentTexts, releaseTexts } from './setup/setupTexts';
import './setup/stepper.css';
// A pinned release on its item page (ports-m4.md, "Amendment: pinned releases"; HX14). Every fact
// comes from `release plan`; every action runs one CLI step after its own click:
// set-up (obtain and unpack, which may delete what the program wrote in its folder), then the one
// consent screen that approves exactly the files of the plan on screen, by its digest. Removal has
// its own confirmation. Nothing here starts the program.

export type ReleaseStepId = 'files' | 'review' | 'ready';
export type ReleasePhase = 'setup' | 'approve' | 'remove' | null;

export function releaseSteps(plan: ReleasePlan): SetupStep<ReleaseStepId>[] {
    return [
        { id: 'files', title: releaseTexts.titles.files, done: releaseSetUp(plan) },
        { id: 'review', title: releaseTexts.titles.review, done: releaseApproved(plan) },
        { id: 'ready', title: releaseTexts.titles.ready, done: false },
    ];
}

const bytes = (size: number) => size.toLocaleString('en-US');
/** Why a file needs approval, in plain words; an unknown reason is shown as the CLI sent it. */
export const reasonText = (reason: string): string => Object.hasOwn(releaseTexts.review.reasons, reason) ? releaseTexts.review.reasons[reason]! : reason;
const capabilityText = (id: string): string => Object.hasOwn(reportTexts.capabilities, id) ? reportTexts.capabilities[id as keyof typeof reportTexts.capabilities] : id;

export interface ReleaseActions {
    /** Set-up of exactly this plan: its `setupReplaces` are the files the player agreed to delete. */
    setup: (plan: ReleasePlan) => void;
    /** Approval of exactly this plan, by its digest. */
    approve: (plan: ReleasePlan) => void;
    remove: () => void;
}

/** Step 1: what is obtained, from where, where it unpacks, and what a fresh unpack deletes. */
export function ReleaseFilesStep({ plan, phase, blocked, setup }: { plan: ReleasePlan; phase: ReleasePhase; blocked: boolean; setup: (plan: ReleasePlan) => void }) {
    const t = releaseTexts.files;
    if (releaseSetUp(plan)) return <p>{t.done}</p>;
    const download = needsDownload(plan);
    const manual = manualFiles(plan);
    return <div className="consent">
        <p>{t.lead}</p>
        <ul className="list release-files">{plan.obtain.map(item => <li key={item.id}>
            <b><bdi>{item.filename}</bdi></b> · {t.bytes(bytes(item.size))}<br/>
            <bdi>{t.from(item.sourceUrl)}</bdi><br/>
            SHA-256 <code>{item.sha256}</code>
            <p className="hint">{item.cached ? t.cached : item.acquisition === 'direct' ? t.direct : t.manual}</p>
            {!item.cached && item.steps && <p className="hint"><bdi>{item.steps}</bdi></p>}
        </li>)}</ul>
        {plan.unpack.length > 0 && <><h3>{t.into}</h3><ul className="list">{plan.unpack.map(item => <li key={item.artifact}><code>{item.into}</code></li>)}</ul></>}
        {plan.setupReplaces.length > 0 && <div className="notice warn-text"><b>{t.replacesTitle}</b><p>{t.replacesLead}</p>
            <ul className="list">{plan.setupReplaces.map(path => <li key={path}><code>{path}</code></li>)}</ul></div>}
        {download && <p className="hint">{t.downloadNote}</p>}
        {manual.length > 0 && <p className="hint">{t.manualFirst}</p>}
        <div className="actions"><button className="btn btn-play" disabled={phase !== null || blocked} onClick={() => setup(plan)}>{phase === 'setup' ? t.working : download ? t.agreeDownload : t.agree}</button></div>
    </div>;
}

const approvalTime = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });

/** Read only: exact files already in the selected pinned release's plan, never approval lineage. */
export function ReleaseApprovalHistory({ plan }: { plan: ReleasePlan | null }) {
    return <details className="disclosure"><summary>Local approval history</summary>
        <p className="hint">Original approval of each exact file in this release. This doesn’t check what is installed now.</p>
        {!plan?.approvalsKnown || !plan.digest ? <p>Original approval information is unavailable for this build.</p>
            : plan.approvals.length === 0 ? <p>No native files in this build require approval.</p>
                : <ul className="list">{plan.approvals.map(file => {
                    const date = file.approved && file.approvedAt != null ? new Date(file.approvedAt * 1000) : null;
                    return <li key={`${file.name}-${file.sha256}`}><bdi>{file.name}</bdi> · {releaseTexts.files.bytes(bytes(file.size))}<br/>
                        SHA-256 <code>{file.sha256}</code><br/>
                        {date && Number.isFinite(date.getTime()) ? <>Approved on this device: <time dateTime={date.toISOString()}>{approvalTime.format(date)}</time></>
                            : file.approved ? 'Original approval time unavailable.' : 'No matching local approval recorded.'}
                    </li>;
                })}</ul>}
    </details>;
}

function ApprovalItem({ file }: { file: ReleaseApproval }) {
    const t = releaseTexts.review;
    return <li><b><bdi>{file.name}</bdi></b> · {releaseTexts.files.bytes(bytes(file.size))}<br/>
        SHA-256 <code>{file.sha256}</code><br/>
        <span className="hint"><bdi>{t.sources} {file.source}</bdi></span>
        {file.reasons.length > 0 && <p className="hint">{file.reasons.map(reasonText).join(' · ')}</p>}
        <p>{t.caps}: {file.capabilities.length > 0 ? file.capabilities.map(capabilityText).join(', ') : t.capsNone}</p>
    </li>;
}

/**
 * Step 2, the one consent screen of a pinned release: the files to approve with why and what their
 * reports found, what Play starts, the player's own files and the runtime-download disclosure the
 * plan carries. Agree sends this plan's digest; the CLI refuses any other.
 */
export function ReleaseConsent({ plan, phase, facts, onHowChecks, approve }: {
    plan: ReleasePlan; phase: ReleasePhase; facts: readonly CheckFact[]; onHowChecks: () => void; approve: (plan: ReleasePlan) => void;
}) {
    const t = releaseTexts.review;
    if (!releaseSetUp(plan)) return <p>{t.notKnown}</p>;
    if (releaseApproved(plan)) return <p>{t.approved}</p>;
    const pending = toApprove(plan);
    const blocked = checksBlock(facts);
    const agree = plan.approvalsKnown && !!plan.digest && pending.length > 0 && !blocked && phase === null;
    const disclosure = plan.runtimeDownloads;
    return <div className="consent">
        <h3 className="consent-title">{consentTexts.title}</h3>
        <p>{t.lead}</p>
        {pending.length > 0 ? <ul className="list release-approvals">{pending.map(file => <ApprovalItem key={`${file.name}-${file.sha256}`} file={file}/>)}</ul> : <p>{t.none}</p>}
        <section className="consent-caps"><h4>{t.runTitle}</h4><p><code>{[plan.run.exe, ...plan.run.args].join(' ')}</code></p>
            {plan.run.userFiles.length > 0 && <><h4>{t.userFilesTitle}</h4><ul className="list">{plan.run.userFiles.map(file => <li key={file.id}><bdi>{file.label}</bdi>: {file.verified ? t.userFileChecked : t.userFileMissing}</li>)}</ul></>}
        </section>
        <section className="consent-caps"><h4>{t.runtimeTitle}</h4>
            {disclosure.declared ? <><p>{t.runtimeDeclared}</p>{disclosure.description && <p><bdi>{disclosure.description}</bdi></p>}
                {disclosure.sources.length > 0 && <ul className="list">{disclosure.sources.map(source => <li key={source}><code>{source}</code></li>)}</ul>}</>
                : <p>{t.runtimeNone}</p>}
        </section>
        <CheckPanel facts={facts} onHowChecks={onHowChecks} headingLevel={3}/>
        <details className="disclosure consent-details"><summary>{t.detailsTitle}</summary><div className="confirm-box plan-details">
            <h3>{t.writes}</h3><ul className="list">{plan.writes.map(path => <li key={path}><code>{path}</code></li>)}</ul>
            {plan.keeps.length > 0 && <><h3>{t.keeps}</h3><ul className="list">{plan.keeps.map(line => <li key={line}>{line}</li>)}</ul></>}
            <h3>{t.digest}</h3>{plan.digest ? <><code>{plan.digest}</code><p className="hint">{t.digestNote}</p></> : <p>{t.noDigest}</p>}
        </div></details>
        {blocked && <p className="warn-text">{reportTexts.evidence.blockedNotice}</p>}
        {!plan.digest && <p className="hint">{t.noDigest}</p>}
        <p className="hint">{t.note}</p>
        <div className="actions consent-actions"><button className="btn btn-play" disabled={!agree} onClick={() => approve(plan)}>{phase === 'approve' ? t.approving : t.agree}</button></div>
    </div>;
}

/** The release stepper: get the files, review and agree, ready. */
export function ReleaseStepper({ plan, phase, problem, notice, selected = null, title, facts, onHowChecks, actions }: {
    plan: ReleasePlan; phase: ReleasePhase; problem: string; notice: string; selected?: ReleaseStepId | null; title: string;
    facts: readonly CheckFact[]; onHowChecks: () => void; actions: ReleaseActions;
}) {
    const steps = releaseSteps(plan);
    const current = currentStep(steps, selected)!;
    const blocked = checksBlock(facts);
    return <SetupStepper title={title} steps={steps} current={current.id}>
        {problem && <div className="notice error" role="alert"><p>{problem}</p></div>}
        {notice && <p className="port-notice" role="status">{notice}</p>}
        {current.id === 'files' && <ReleaseFilesStep plan={plan} phase={phase} blocked={blocked} setup={actions.setup}/>}
        {current.id === 'review' && <ReleaseConsent plan={plan} phase={phase} facts={facts} onHowChecks={onHowChecks} approve={actions.approve}/>}
        {current.id === 'ready' && <div className="setup-play"><p>{releaseApproved(plan) ? releaseTexts.ready.text : releaseTexts.review.notKnown}</p><p className="hint">{releaseTexts.ready.noPlay}</p></div>}
    </SetupStepper>;
}

/** The release removal confirmation: what is deleted (with what the program wrote there) and what stays. */
export function ReleaseRemoveBody({ plan, phase, confirm, cancel }: { plan: ReleasePlan; phase: ReleasePhase; confirm: () => void; cancel: () => void }) {
    const t = releaseTexts.remove;
    const target = plan.remove.remove;
    return <>
        {target ? <><p>{t.lead}</p><p><code>{target.path}</code><br/>{t.counts(target.files, bytes(target.bytes))}</p>
            {target.unrecorded.length > 0 && <><p>{t.unrecordedTitle}</p><ul className="list">{target.unrecorded.map(path => <li key={path}><code>{path}</code></li>)}</ul></>}</>
            : <p>{t.nothing}</p>}
        {plan.remove.keep.length > 0 && <><h3>{t.keepsTitle}</h3><ul className="list">{plan.remove.keep.map(line => <li key={line}>{line}</li>)}</ul></>}
        <div className="actions"><button className="btn btn-danger" disabled={!target || phase !== null} onClick={confirm}>{phase === 'remove' ? t.removing : t.confirm}</button><button className="btn" onClick={cancel}>{t.cancel}</button></div>
    </>;
}

/**
 * The release removal confirmation without a plan: `release plan` refuses a revoked or blocklisted
 * pin, but `release remove` never asks the blocklist (ports-m4.md, "Removal"). Fixed wording only.
 */
export function ReleaseRemoveFixedBody({ phase, confirm, cancel }: { phase: ReleasePhase; confirm: () => void; cancel: () => void }) {
    const t = releaseTexts.remove;
    return <>
        <p>{t.fallbackDeletes}</p>
        <h3>{t.keepsTitle}</h3><ul className="list">{t.fallbackKeeps.map(line => <li key={line}>{line}</li>)}</ul>
        <div className="actions"><button className="btn btn-danger" disabled={phase !== null} onClick={confirm}>{phase === 'remove' ? t.removing : t.confirm}</button><button className="btn" onClick={cancel}>{t.cancel}</button></div>
    </>;
}

/** What `PLAN_CHANGED` and the other refusals say; the plan is read again after every step. */
export const releaseProblem = (error: unknown): string => {
    const problem = portError(error);
    return problem.code === 'PLAN_CHANGED' ? `${releaseTexts.review.changed} (${problem.text})` : problem.text;
};

export type ReleaseSetupState = ReturnType<typeof useReleaseSetup>;
/**
 * A pinned release's state on its item page: its plan, read when the page opens and again after
 * every step, the running step, and one function per CLI step. Off for every other package. A
 * refusal (for example PLAN_CHANGED) shows the plan as it is now; nothing is retried by itself.
 */
export function useReleaseSetup(api: LauncherApi, id: string, enabled: boolean, title: string) {
    const [plan, setPlan] = useState<ReleasePlan | null>(null);
    const [loadError, setLoadError] = useState('');
    const [revision, setRevision] = useState(0);
    const [phase, setPhase] = useState<ReleasePhase>(null);
    const [problem, setProblem] = useState('');
    const [notice, setNotice] = useState('');
    const mounted = useRef(true);
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
    const refresh = () => setRevision(n => n + 1);
    useEffect(() => {
        if (!enabled) return;
        let current = true;
        void api.getReleasePlan(id).then(next => { if (current) { setPlan(next); setLoadError(''); } }, error => { if (current) setLoadError(portError(error).text); });
        return () => { current = false; };
    }, [api, id, revision, enabled]);
    const run = (kind: Exclude<ReleasePhase, null>, work: () => Promise<string>) => {
        if (phase !== null) return;
        setPhase(kind);
        setProblem('');
        setNotice('');
        void work().then(text => { if (mounted.current) setNotice(text); }, error => { if (mounted.current) setProblem(releaseProblem(error)); })
            .finally(() => { if (mounted.current) { setPhase(null); refresh(); } });
    };
    const actions: ReleaseActions = {
        setup: shown => run('setup', async () => {
            const result = await api.setupRelease(id, { confirmed: true, approveDownload: needsDownload(shown), replaces: shown.setupReplaces });
            if (mounted.current) setPlan(result.plan);
            return result.replaced.length > 0 ? `${releaseTexts.files.done} ${releaseTexts.files.replaced(result.replaced.length)}` : releaseTexts.files.done;
        }),
        approve: shown => run('approve', async () => {
            if (!shown.digest) throw new Error(`PLAN_CHANGED: ${releaseTexts.review.noDigest}`);
            const result = await api.approveRelease(id, { confirmed: true, expectPlan: shown.digest });
            return releaseTexts.review.done(result.approved);
        }),
        remove: () => run('remove', async () => {
            const result = await api.removeRelease(id, { confirmed: true });
            return result.leftovers > 0 ? releaseTexts.remove.leftovers : releaseTexts.remove.done(title);
        }),
    };
    return { plan, loadError, phase, problem, notice, refresh, actions };
}

/** The release's setup section: a loading or error box until the plan answers, then the stepper. */
export function ReleaseSection({ release, title, selected = null, facts, onHowChecks }: {
    release: ReleaseSetupState; title: string; selected?: ReleaseStepId | null; facts: readonly CheckFact[]; onHowChecks: () => void;
}) {
    if (!release.plan) return <div className="panel">{release.loadError
        ? <div className="state-box error" role="alert"><p>{release.loadError}</p><button className="btn" onClick={release.refresh}>{releaseTexts.retry}</button></div>
        : <div className="state-box" role="status"><span className="loading-dot"/>{releaseTexts.checking}</div>}</div>;
    return <>
        {release.loadError && <div className="notice error" role="alert"><p>{release.loadError}</p></div>}
        <ReleaseStepper plan={release.plan} phase={release.phase} problem={release.problem} notice={release.notice} selected={selected} title={title} facts={facts} onHowChecks={onHowChecks} actions={release.actions}/>
    </>;
}
