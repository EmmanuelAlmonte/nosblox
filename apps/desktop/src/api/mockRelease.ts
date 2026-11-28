import type { ActionConfirmation, ReleaseApproveConfirmation, ReleaseApproveResult, ReleasePlan, ReleaseRemoveResult, ReleaseSetupConfirmation, ReleaseSetupResult } from './types';
// EXAMPLE DATA (HX14, mock mode only): pinned releases as `release plan --json` shows them, for the
// item page's release steps. No real project is pinned (HX12 waits for its gate-1 approvals): every
// version, size, hash, URL, folder and capability here is made up, and nothing is read or written.

const copy = <T,>(value: T): T => structuredClone(value);
const folder = (id: string) => `C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\${id}\\release`;
const keeps = ['The cached files', 'Your approvals and reports', 'Session logs', 'Your own files and everything the program writes outside its folder'];

function examplePlan(id: string, title: string, version: string, sha: string): ReleasePlan {
    return {
        package: id, version, title, entryKind: 'source-port', licenceSpdx: 'GPL-3.0-or-later', repo: `example.invalid/${id}/${id}`, stage: 'obtain',
        obtain: [{ id: 'windows-x64', filename: `${id}-${version}-windows-x64.zip`, size: 48_211_337, sha256: sha, sourceUrl: `example.invalid/${id}/releases/${version}/${id}-${version}-windows-x64.zip`,
            checkedOn: '2026-11-20', acquiredBy: 'Example curator', acquisition: 'direct', format: 'zip', cached: false, steps: null }],
        unpack: [{ artifact: 'windows-x64', sha256: sha, into: `${folder(id)}\\${sha}`, unpacked: false, files: null, bytes: null }],
        run: { exe: `${title.replace(/\s+/g, '')}.exe`, args: [], userFiles: [] },
        approvalsKnown: false, approvals: [], writes: [folder(id)], keeps,
        runtimeDownloads: { declared: false, description: '', sources: [] },
        setupReplaces: [], digest: null,
        remove: { remove: null, keep: keeps },
    };
}
/** EXAMPLE DATA: the files the made-up archive would hold once unpacked. */
function exampleApprovals(id: string, title: string): ReleasePlan['approvals'] {
    return [
        { name: `windows-x64/${title.replace(/\s+/g, '')}.exe`, size: 22_118_400, sha256: '6f'.repeat(32), source: `example.invalid/${id}/releases`, format: 'pe', reasons: ['run-target', 'native-code'], approved: false, capabilities: ['network', 'process-start'] },
        { name: 'windows-x64/SDL2.dll', size: 1_617_920, sha256: '7a'.repeat(32), source: `example.invalid/${id}/releases`, format: 'pe', reasons: ['native-code', 'native-name'], approved: false, capabilities: [] },
    ];
}
/** The release folder; the program wrote `settings.cfg` there itself, so removal deletes it too. */
const removal = (id: string) => ({ path: folder(id), files: 412, bytes: 131_204_096, unrecorded: ['windows-x64/settings.cfg'] });

/** The mock's pinned releases: one update to set up and approve, one listed and ready, one revoked. */
export class MockReleases {
    private plans = new Map<string, ReleasePlan>();
    private revoked = new Set<string>();
    constructor() { this.reset(); }
    reset(): void {
        this.plans.clear();
        this.revoked.clear();
        // OpenMW: a newer listed version, not obtained yet (an update through set-up and consent).
        this.plans.set('openmw', { ...examplePlan('openmw', 'OpenMW', '0.49.0', '8b'.repeat(32)), runtimeDownloads: { declared: true, description: 'Example: the launcher may check a project page for news when it starts.', sources: ['example.invalid/openmw/news'] } });
        // OpenTTD: the listed version, set up and approved.
        const ready = examplePlan('openttd', 'OpenTTD', '15.0', '9c'.repeat(32));
        this.plans.set('openttd', { ...ready, stage: 'ready', approvalsKnown: true, digest: 'ad'.repeat(32), obtain: ready.obtain.map(item => ({ ...item, cached: true })),
            unpack: ready.unpack.map(item => ({ ...item, unpacked: true, files: 412, bytes: 131_204_096 })), approvals: exampleApprovals('openttd', 'OpenTTD').map(item => ({ ...item, approved: true })),
            remove: { remove: removal('openttd'), keep: keeps } });
        // OpenRCT2: set up, then revoked by the catalog. Removal still works.
        const gone = examplePlan('openrct2', 'OpenRCT2', '0.4.20', 'be'.repeat(32));
        this.plans.set('openrct2', { ...gone, stage: 'ready', approvalsKnown: true, digest: 'cf'.repeat(32), obtain: gone.obtain.map(item => ({ ...item, cached: true })),
            unpack: gone.unpack.map(item => ({ ...item, unpacked: true, files: 300, bytes: 90_000_000 })), approvals: exampleApprovals('openrct2', 'OpenRCT2').map(item => ({ ...item, approved: true })),
            remove: { remove: removal('openrct2'), keep: keeps } });
        this.revoked.add('openrct2');
    }
    has(id: string): boolean { return this.plans.has(id); }
    private find(id: string): ReleasePlan {
        const plan = this.plans.get(id);
        if (!plan) throw new Error(`UNSUPPORTED_PACKAGE: No entry ${id} in the catalog`);
        return plan;
    }
    private gate(id: string): void {
        if (this.revoked.has(id)) throw new Error(`NOT_LISTED: ${id} is revoked in the catalog. Remove still works.`);
    }
    /** As the CLI: a plan checks the pinned hashes against the blocklist and revocations; removal never does. */
    plan(id: string): ReleasePlan {
        const plan = this.find(id);
        if (this.revoked.has(id)) throw new Error(`REVOKED_HASH: SHA-256 ${plan.obtain[0]?.sha256 ?? ''} is revoked by the nosblox catalog (example reason).`);
        return copy(plan);
    }
    setup(id: string, confirmation: ReleaseSetupConfirmation): ReleaseSetupResult {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the set-up first.');
        const plan = this.find(id);
        this.gate(id);
        const replaces = [...(confirmation.replaces ?? [])].sort();
        if (JSON.stringify(replaces) !== JSON.stringify([...plan.setupReplaces].sort()))
            throw new Error('PLAN_CHANGED: the files set-up would delete are not the ones you saw. Review the plan again');
        if (plan.obtain.some(item => !item.cached && item.acquisition === 'direct') && !confirmation.approveDownload)
            throw new Error('DOWNLOAD_APPROVAL_REQUIRED: approve the download first.');
        const title = plan.title ?? id;
        const next: ReleasePlan = {
            ...plan, stage: 'approve', approvalsKnown: true, digest: 'e1'.repeat(32), setupReplaces: [],
            obtain: plan.obtain.map(item => ({ ...item, cached: true })), unpack: plan.unpack.map(item => ({ ...item, unpacked: true, files: 412, bytes: 131_204_096 })),
            approvals: exampleApprovals(id, title), remove: { remove: removal(id), keep: plan.remove.keep },
        };
        this.plans.set(id, next);
        return { package: id, unpacked: next.unpack.map(item => ({ artifact: item.artifact, files: 412, bytes: 131_204_096, reused: false })), replaced: [...plan.setupReplaces], plan: copy(next) };
    }
    approve(id: string, confirmation: ReleaseApproveConfirmation): ReleaseApproveResult {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the approval first.');
        const plan = this.find(id);
        this.gate(id);
        if (!plan.digest || confirmation.expectPlan !== plan.digest) throw new Error('PLAN_CHANGED: the plan changed; review it again.');
        const count = plan.approvals.filter(item => !item.approved).length;
        this.plans.set(id, { ...plan, stage: 'ready', approvals: plan.approvals.map(item => ({ ...item, approved: true })) });
        return { package: id, digest: plan.digest, approved: count };
    }
    remove(id: string, confirmation: ActionConfirmation): ReleaseRemoveResult {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the removal first.');
        const plan = this.find(id);
        const removed = plan.remove.remove;
        this.plans.set(id, { ...plan, stage: plan.obtain.every(item => item.cached) ? 'setup' : 'obtain', approvalsKnown: false, approvals: [], digest: null,
            unpack: plan.unpack.map(item => ({ ...item, unpacked: false, files: null, bytes: null })), remove: { remove: null, keep: plan.remove.keep } });
        return { package: id, removed: removed ? copy(removed) : null, keep: [...plan.remove.keep], leftovers: 0 };
    }
}
