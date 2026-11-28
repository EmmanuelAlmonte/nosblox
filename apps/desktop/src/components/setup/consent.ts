import type { InstallConfirmation, InstallPlan, LauncherPackage } from '../../api/types';
import { consentShown, readEvidence, reportViews, type ReportView } from '../../api/reports';
import { planViews } from '../CapabilityReports';
// The one consent screen per new hash (hub redesign D10, HX5): when "Agree and set up" may be
// pressed, and exactly what that one click sends. The click is one `install` call carrying the
// plan digest, the download approval and the native approval together, as the backend contract
// accepts them (src/api/tauri.ts). It never chains the download step into an install: native
// consent is only given while every file's report or fixed sentence is on screen.

/** Why Agree is off, or `ready`. */
export type ConsentGate =
    | { kind: 'ready'; confirmation: InstallConfirmation }
    /** Requirements are missing: the button leads back to Get the files. */
    | { kind: 'missing'; items: string[] }
    /** A file of the plan is on the local blocklist: nothing of it can be approved. */
    | { kind: 'blocked' }
    /** The plan is being read again after a download: no file state is on screen. */
    | { kind: 'pending' }
    /** Not every file to approve shows its report or fixed sentence. */
    | { kind: 'reports' }
    /** The real plan has no complete digest. */
    | { kind: 'digest' };

export interface ConsentView {
    gate: ConsentGate;
    /** Files to approve with their report states, in plan order. */
    native: { name: string; size: number; sha256: string; source: string; view: ReportView | undefined }[];
    /** Other files the plan has a report for. */
    others: ReportView[];
    /** A report is missing only because its archive is not on this PC yet, and a download is pending. */
    needsDownload: boolean;
    blocked: boolean;
}

/** The exact confirmation the one click sends for this plan. */
export function installConfirmation(plan: InstallPlan): InstallConfirmation {
    return { confirmed: true, expectPlan: plan.digest ?? '', expectApprovals: plan.approvalsDigest ?? '', approveDownload: plan.downloadApprovalRequired === true, approveNative: plan.trustApprovalRequired };
}

/**
 * The consent screen's state for one plan. Real mode: missing requirements first, then the
 * blocklist, then the per-file reports (only when native files need approval), then the digest.
 * Mock mode keeps its original rule: no digest and no reports are needed.
 */
export function consentView(plan: InstallPlan, options: { pending?: boolean; mock: boolean }): ConsentView {
    const nativeList = plan.nativeApprovals ?? [];
    const files = nativeList.map(file => ({ name: file.name, sha256: file.sha256 }));
    const views = options.pending ? [] : reportViews(files, plan.capabilityReports, plan.capabilityDiffs, plan.capabilityUnavailable);
    const native = nativeList.map(file => ({ ...file, view: views.find(view => view.sha256 === file.sha256 && view.name === file.name) }));
    const others = options.pending ? [] : planViews(plan).filter(view => !files.some(file => file.sha256 === view.sha256));
    const blocked = readEvidence(plan.evidence)?.level === 'blocked';
    const needsDownload = (plan.downloads ?? []).length > 0 && (!plan.approvalsDigest || [...views, ...others].some(view => view.needsDownload));
    const base = { native, others, needsDownload, blocked };
    if (plan.missing.length > 0) return { ...base, gate: { kind: 'missing', items: plan.missing } };
    if (blocked) return { ...base, gate: { kind: 'blocked' } };
    if (options.mock) return { ...base, gate: { kind: 'ready', confirmation: installConfirmation(plan) } };
    if (options.pending) return { ...base, gate: { kind: 'pending' } };
    if (files.length > 0 && !consentShown(files, views)) return { ...base, gate: { kind: 'reports' } };
    if (!plan.digest || !plan.approvalsDigest) return { ...base, gate: { kind: 'digest' } };
    return { ...base, gate: { kind: 'ready', confirmation: installConfirmation(plan) } };
}

/** Whether Agree may be pressed. */
export const canAgree = (view: ConsentView): boolean => view.gate.kind === 'ready';

/** The separate download offer: a complete plan with nothing missing, before native consent. */
export const canDownloadFirst = (plan: InstallPlan, view: ConsentView): boolean =>
    view.needsDownload && !!plan.digest && plan.missing.length === 0 && !view.blocked;

/** States in which the package is installed, for the stepper and the item page. */
export const installedStates: LauncherPackage['state'][] = ['installed', 'recovered', 'playing', 'starting'];
