import type { HostedInvite, Identity, InviteLists, InviteSyncReport, Join, JoinAddressCheck, ProfileEdit, PublishReport, ReceivedInvite, RelayEntry, SentInvite, SignerAuthRequest, SocialSnapshot, SyncReport } from './types';
import { contactFriend, identityProfile, inviteCard } from './socialMapping';
import type { ActionConfirmation, CatalogPlatform, PortJoinConfirmation, Component, ComponentScan, DeploymentState, DownloadConfirmation, DownloadResult, FileDropHandlers, Friend, Game, InstallConfirmation, InstallPlan, Invite, LauncherApi, LauncherPackage, PaymentMethod, PaymentResult, PreparedTip, ProgressStep, Profile, ReportFile, ReportMap, ScanOptions, Settings, TipApi, TipInput, TipRecipient } from './types';
import { evidenceTrust, unavailableFiles } from './reports';
import { readHistory, readInvoice, readNetwork, readReceiptState, readResolved, readReview, readSession } from './zap';
import { ComponentFileError, componentError, dropPaths, isSource } from './components';
import type { PortFolderKind, PortFolders, PortHostResult, PortImportResult, PortJoinResult, PortLaunchResult, PortOutput, PortPrepareResult, PortStatus, PortStopResult, PortSwitchResult, PortTask } from './types';
import { PORT_ID, PortTasks, afterOpening } from './ports';
import { ReadCache, type DataCache } from './cache';
import { readUpdates } from './updates';
import { readPortRemove, readReleaseApprove, readReleasePlan, readReleaseRemove, readReleaseSetup, releasePackage } from './release';
import type { AppLifecycleHandlers } from './types';
import type { PortRemoveResult, ReleaseApproveConfirmation, ReleaseApproveResult, ReleasePlan, ReleaseRemoveResult, ReleaseSetupConfirmation, ReleaseSetupResult } from './types';
import { resetSignalClockFloor } from './signal';
// Real API for the Tauri window only. It talks to the Rust host through the global
// window.__TAURI__ (app.withGlobalTauri); the host runs the tested nosblox CLI.
interface ProgressEvent { event: 'start' | 'finished' | 'failed' }
interface IpcChannel { onmessage: (event: ProgressEvent) => void }
interface TauriCore {
    invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
    Channel: new () => IpcChannel;
}
/** Tauri's global event API; window drag and drop arrives as tauri://drag-* events. */
interface TauriEvents {
    listen<T>(event: string, handler: (event: { payload: T }) => void): Promise<() => void | Promise<void>>;
}
declare global { interface Window { __TAURI__?: { core?: TauriCore; event?: TauriEvents } } }
/** `nosblox catalog skycraft`: manifests/skycraft.json as written. */
interface Manifest {
    id: string; version: string; creator: string; repo: string; license: string;
    runtimeDownloads: boolean; runtimeDownloadDescription?: string;
    artifacts: { id: string; sha256: string; checked_on?: string }[];
    passthrough: { launch: { exe: string } } | null;
    provenance?: { checked_on?: string; source_repo?: string; source_url?: string }[];
    requires?: unknown;
    port?: unknown;
    listedPlatforms?: unknown;
    /** Attribution and package-tip recipients. Only the count reaches the window; a tip reads them in the backend. */
    tipRecipients?: unknown[];
}
/** How many tip recipients a manifest lists; anything that is not a list counts as none. */
const tipRecipientCount = (m: Manifest): number => Array.isArray(m.tipRecipients) ? m.tipRecipients.length : 0;
const listedPlatforms = (raw: unknown): CatalogPlatform[] | undefined =>
    Array.isArray(raw) && raw.length > 0 && raw.length <= 2 && new Set(raw).size === raw.length &&
    raw.every(value => value === 'windows' || value === 'macos') ? raw : undefined;
const hasOfficialReleasePage = (m: Manifest): boolean => {
    const atom = /^(?!\.{1,2}$)[A-Za-z0-9_.-]{1,100}$/;
    const repo = /^https:\/\/github\.com\/([^/]+)\/([^/]+)$/.exec(m.repo);
    if (!repo || !atom.test(repo[1]!) || !atom.test(repo[2]!) || !atom.test(m.version)) return false;
    const pages = new Set(m.provenance?.filter(entry => entry.source_repo === m.repo
        && (entry.source_url === `${m.repo}/releases/tag/${m.version}` || entry.source_url === `${m.repo}/releases/tag/v${m.version}`))
        .map(entry => entry.source_url));
    return pages.size === 1;
};
/** `nosblox status --json` item. */
export interface CliStatus {
    package: string; state: string; game_root?: string; native_approved?: boolean;
    game_drift?: boolean; game_missing?: boolean; session_active?: boolean; session_error?: string | null;
    approval_error?: string | null;
    uninstall_preview?: unknown;
    /** What nosblox checked for this ledger (verification-and-tips.md 2.4): `{ level, checks[] }`. */
    evidence?: unknown;
    /** Per manual component: kept in place (not owned) and kept files that no longer match. */
    components?: { id: string; satisfied_in_place: boolean; kept_files: number; kept_changed: string[] }[];
}
/** `nosblox games`. */
interface CliGames {
    games: { game_id: string; store: string; policy: { offline_modding_allowed: boolean; online_anti_cheat: boolean }; path: string; fingerprint?: { file_version: string | null }; ownership_evidence: string }[];
    minecraft_java: { registered: boolean; note?: string };
}
/** `nosblox components list --json`. */
interface CliComponents {
    components: {
        id: string; version: string; instructions?: string[];
        /** Older CLI field: the pinned archive is cached. */
        verified?: boolean;
        cached?: boolean; satisfied_in_place?: boolean;
        in_place?: { total: number; matching: number; different: number; missing: number; note: string } | null;
        guide?: { file_label: string; section: string; steps: string[]; avoid: string[] };
    }[];
}
/** `nosblox components scan --json`. */
interface CliScan {
    components: { id: string; cached: boolean; satisfied_in_place: boolean; found: { path: string; source: string } | null; import_error?: string | null }[];
    diagnoses: { path: string; component: string | null; code: string; message: string }[];
    searched: { source: string; path: string; exists: boolean }[];
}
/** `nosblox components import --json`. */
interface CliImport { component: string; cached: boolean; source_path?: string }
/** `nosblox plan skycraft --json`. */
interface CliPlan {
    package: string; digest: string | null; approvals_digest: string | null; game_root: string;
    adds: string[]; overwrites: string[]; created_directories: string[]; external_state: string[]; missing_components: string[];
    required_approvals: { download: NonNullable<InstallPlan['downloads']>; native: NonNullable<InstallPlan['nativeApprovals']> };
    components?: { id: string; title: string; satisfied_in_place: boolean; note: string }[];
    kept_in_place?: string[];
    /** Verification members next to `required_approvals`, outside the digest (2.5). All optional. */
    capability_reports?: unknown;
    capability_diffs?: unknown;
    capability_unavailable?: unknown;
    evidence?: unknown;
    /** The plan itself; read only to name the files that reports belong to. */
    plan?: unknown;
}
const record = (value: unknown): ReportMap => typeof value === 'object' && value !== null && !Array.isArray(value) ? value as ReportMap : {};
function uninstallPreview(status: CliStatus | undefined): LauncherPackage['uninstallPreview'] {
    if (status?.state !== 'deployed' || status.game_missing) return undefined;
    const { remove, restore, keep } = record(status.uninstall_preview);
    const count = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
    return count(remove) && count(restore) && count(keep) ? { remove, restore, keep } : undefined;
}
const list = (value: unknown): Record<string, unknown>[] => Array.isArray(value) ? value.filter(item => typeof item === 'object' && item !== null) as Record<string, unknown>[] : [];
/**
 * Every file the plan has a report or a no-report reason for, named as the plan names it:
 * files to approve first, then source archives (by file name), written files and kept files.
 */
function planReportFiles(p: CliPlan): ReportFile[] {
    const reports = record(p.capability_reports);
    const plan = record(p.plan);
    const named: ReportFile[] = [
        ...p.required_approvals.native.map(file => ({ name: file.name, sha256: file.sha256 })),
        ...list(plan.source_artifacts).map(a => ({ name: typeof a.filename === 'string' ? a.filename : `artifact:${String(a.id)}`, sha256: String(a.sha256) })),
        ...list(plan.writes).map(w => ({ name: String(w.path), sha256: String(w.post_sha256) })),
        ...list(plan.verified_present).map(k => ({ name: String(k.path), sha256: String(k.sha256) })),
    ];
    const missing = unavailableFiles(p.capability_unavailable);
    const files: ReportFile[] = [];
    const seen = new Set<string>();
    const add = (file: ReportFile) => { if (!seen.has(file.sha256)) { seen.add(file.sha256); files.push(file); } };
    for (const file of named) if (Object.hasOwn(reports, file.sha256) || missing.some(entry => entry.sha256 === file.sha256)) add(file);
    for (const file of missing) add(file);
    // A report whose file the plan does not name is still listed, under its hash.
    for (const sha256 of Object.keys(reports)) add({ name: sha256, sha256 });
    return files;
}
/** `nosblox verify skycraft`. */
interface CliVerification { state: string; baseline_files: number; touched_paths: number; full: boolean }
/** Final JSON of install/uninstall/repair; launch returns a session report without a state. */
interface CliResult { state?: string }
const unsupported = (): never => { throw new Error('This feature has no real backend in Milestone 1.'); };
/** Adds the player action's diagnostics op (src/diag.ts) to a command's arguments; calls without one keep their exact arguments. */
const withOp = <T extends Record<string, unknown>>(args: T, diagOp: string | undefined): T | (T & { diagOp: string }) => typeof diagOp === 'string' && diagOp ? { ...args, diagOp } : args;
const names: Record<string, string> = { 'skyrim-se': 'Skyrim Special Edition', 'rainbow-six-siege': 'Rainbow Six Siege', deadlock: 'Deadlock', 'helldivers-2': 'HELLDIVERS 2' };
function gameRequirements(manifest: Manifest): LauncherPackage['gameRequirements'] {
    const rows = [
        ...list(record(manifest.requires).games),
        ...list(record(manifest.port).content_modes).flatMap(mode => list(mode.requires)),
    ].slice(0, 32);
    const seen = new Set<string>();
    const requirements = rows.flatMap(({ game_id, role, versions }): NonNullable<LauncherPackage['gameRequirements']> => {
        if (typeof game_id !== 'string' || !/^[a-z0-9][a-z0-9-]{0,63}$/.test(game_id)
            || (role !== 'host' && role !== 'companion' && role !== 'content-source')
            || !Array.isArray(versions) || !versions.length || versions.length > 32
            || !versions.every(value => typeof value === 'string' && /^(?:\*|[A-Za-z0-9][A-Za-z0-9._+*-]{0,63})$/.test(value))) return [];
        const key = JSON.stringify([game_id, role, versions]);
        if (seen.has(key)) return [];
        seen.add(key);
        const game = game_id === 'black-ops-2' ? 'Black Ops II' : Object.hasOwn(names, game_id) ? names[game_id]! : game_id;
        return [{ game, role, versions }];
    });
    return requirements.length ? requirements : undefined;
}
const componentNames: Record<string, string> = { skse64: 'SKSE', 'address-library': 'Address Library' };
const component = (c: CliComponents['components'][number]): Component => {
    const cached = c.cached ?? c.verified ?? false;
    const satisfiedInPlace = c.satisfied_in_place === true;
    const name = componentNames[c.id] ?? c.id;
    // Some, but not all, files already present: say plainly what install will do with them.
    const partial = !satisfiedInPlace && c.in_place && c.in_place.matching + c.in_place.different > 0;
    return {
        id: c.id, title: `${name} ${c.version}`, name, instructions: (c.instructions ?? []).join(' '), verified: cached || satisfiedInPlace, cached, satisfiedInPlace,
        ...(c.guide ? { guide: { fileLabel: c.guide.file_label, section: c.guide.section, steps: c.guide.steps ?? [], avoid: c.guide.avoid ?? [] } } : {}),
        ...(partial && c.in_place?.note ? { presentNote: c.in_place.note } : {}),
    };
};
const scan = (s: CliScan): ComponentScan => ({
    components: s.components.map(c => ({ id: c.id, cached: c.cached, satisfiedInPlace: c.satisfied_in_place, found: c.found ? { path: c.found.path, source: isSource(c.found.source) ? c.found.source : 'dir' } : null })),
    // A verified match that still could not be cached is explained like any other refused file.
    diagnoses: [
        ...s.components.flatMap(c => c.found && c.import_error ? [{ path: c.found.path, component: c.id, code: componentError(c.import_error).code, message: componentError(c.import_error).message }] : []),
        ...s.diagnoses.map(d => ({ path: d.path, component: d.component ?? null, code: d.code, message: d.message })),
    ],
    searched: s.searched.filter(entry => isSource(entry.source)).map(entry => ({ source: entry.source as ComponentScan['searched'][number]['source'], path: entry.path, exists: entry.exists })),
});
/** Ledger states other than deployed/restored are unfinished; the CLI's repair handles exactly these. */
const settled = ['deployed', 'restored'];
const messages: Record<string, { start: string; end: string }> = {
    install: { start: 'Installing through the nosblox CLI. Changes roll back if any step fails.', end: 'Installed and verified. Every change is recorded.' },
    launch: { start: 'Launching through the nosblox CLI. This stays active until the game exits.', end: 'Session ended. The CLI collected the available logs.' },
    uninstall: { start: 'Restoring the original files through the nosblox CLI.', end: 'Uninstalled. Original files restored and verified.' },
    repair: { start: 'Repairing the interrupted transaction through the nosblox CLI.', end: 'Repair finished.' },
};
/** BO2Rust's card from its manifest. Its checklist (files, build, approval, assets) comes from port-status on its page. */
function portPackage(m: Manifest): LauncherPackage {
    const repo = m.repo.split('/').filter(Boolean).at(-1)?.replace(/\.git$/, '') ?? null;
    return {
        id: m.id, title: repo ?? m.id, displayTitle: 'Black Ops II · Rust port', kind: 'port', repo, author: m.creator,
        maturity: 'Prototype', featured: false, addedAt: m.provenance?.at(-1)?.checked_on ?? '', lastPlayedAt: null,
        version: m.version, licence: m.license, sha256: null,
        listedPlatforms: listedPlatforms(m.listedPlatforms),
        description: 'Black Ops II multiplayer, rebuilt in Rust. Play opens your lobby in one game window, and friends on your network join with an invite. It uses your own Black Ops II files and never copies or shares them.',
        games: ['bo2'], ownedGameIds: [], missingGameIds: [], readiness: 'Set up on its page',
        // Approval and readiness live on the port page; the card only opens it.
        trustApprovalPending: true, ready: false, gamePresent: true, multiplayer: true, trust: 'Unverified', example: false,
        isLocal: true, state: 'fresh', components: [], runtimeDownloads: m.runtimeDownloads ?? false, tipRecipientCount: tipRecipientCount(m),
        gameRequirements: gameRequirements(m),
        ...(m.runtimeDownloadDescription ? { runtimeDownloadDescription: m.runtimeDownloadDescription } : {}),
    };
}
export class TauriApi implements LauncherApi, DataCache {
    /** Launcher reads (catalog, games, components, status, port status and folders); see cache.ts. */
    private cache = new ReadCache();
    private internetJoinTimings: number[] = [];
    dataGeneration(): number { return this.cache.dataGeneration(); }
    onDataChange(listener: () => void): () => void { return this.cache.onDataChange(listener); }
    private read<T>(command: string, args?: Record<string, unknown>, key = command): Promise<T> { return this.cache.read(key, () => this.invoke<T>(command, args)); }
    /** After a SkyCraft or component action: its ledger, session and component state may have changed. */
    private changedPackages(): void { this.cache.invalidate(key => key === 'status' || key === 'components_list' || key.startsWith('package_get:')); }
    /** After a BO2Rust action: its port status (and folders, which a folder change or import can move). */
    private changedPort(id: string): void { this.cache.invalidate(key => key === `port_status:${id}` || key === `port_folders:${id}`); }
    private afterPort<T>(id: string, work: () => Promise<T>): () => Promise<T> { return () => work().finally(() => this.changedPort(id)); }
    private core(): TauriCore {
        const core = typeof window === 'undefined' ? undefined : window.__TAURI__?.core;
        if (!core) throw new Error('Tauri IPC is unavailable.');
        return core;
    }
    /** Host errors arrive as strings such as "PLAN_CHANGED: … (CLI exit 1)"; keep them verbatim. */
    private async invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
        try { return await this.core().invoke<T>(command, args); }
        catch (error) { throw error instanceof Error ? error : new Error(typeof error === 'string' ? error : JSON.stringify(error)); }
    }
    getIdentity(): Promise<Identity | null> { return this.invoke('identity_get'); }
    createIdentity(): Promise<Identity> { return this.invoke('identity_create'); }
    importIdentity(secret: string): Promise<Identity> { return this.invoke('identity_import', { secret }); }
    importEncryptedIdentity(ncryptsec: string, password: string): Promise<Identity> { return this.invoke('identity_import_encrypted', { ncryptsec, password }); }
    watchIdentity(publicKey: string): Promise<Identity> { return this.invoke('identity_watch', { publicKey }); }
    connectRemoteSigner(uri: string): Promise<Identity> { return this.invoke('identity_connect_remote', { uri }); }
    async openSignerAuthUrl(url: string): Promise<void> { await this.invoke<null>('signer_open_auth_url', { url }); }
    async onSignerAuthUrl(handler: (request: SignerAuthRequest) => void): Promise<() => void> {
        const events = typeof window === 'undefined' ? undefined : window.__TAURI__?.event;
        if (!events) return () => {};
        const stop = await events.listen<unknown>('social://auth-url', event => {
            const payload = event?.payload;
            if (!payload || typeof payload !== 'object' || !('host' in payload) || !('url' in payload)) return;
            if (typeof payload.host !== 'string' || typeof payload.url !== 'string') return;
            try {
                const url = new URL(payload.url);
                if (url.protocol !== 'https:' || !url.hostname) return;
            }
            catch { return; }
            handler({ host: payload.host, url: payload.url });
        });
        let listening = true;
        return () => { if (listening) { listening = false; void stop(); } };
    }
    exportIdentityBackup(password: string): Promise<string> { return this.invoke('identity_export_backup', { password }); }
    removeIdentity(confirmed: boolean): Promise<void> { return this.invoke('identity_remove', { confirmed }); }
    getSocial(): Promise<SocialSnapshot | null> { return this.invoke('social_get'); }
    getPresence(): Promise<import('./types').PresenceView> { return this.invoke('presence_get'); }
    setPresence(appearOffline: boolean): Promise<import('./types').PresenceSetResult> { return this.invoke('presence_set', { appearOffline }); }
    syncSocial(): Promise<SyncReport> { return this.invoke('social_sync'); }
    follow(target: string, petname?: string): Promise<PublishReport> { return this.invoke('social_follow', { target, petname }); }
    unfollow(pubkey: string): Promise<import('./types').UnfollowReport> { return this.invoke('social_unfollow', { pubkey }); }
    updateProfile(edit: ProfileEdit): Promise<PublishReport> { return this.invoke('social_profile_update', { edit }); }
    setRelays(relays: RelayEntry[]): Promise<PublishReport> { return this.invoke('social_relays_set', { relays }); }
    async getProfile(): Promise<Profile> {
        const identity = await this.getIdentity();
        return identityProfile(identity, identity ? await this.getSocial() : null);
    }
    async listCatalog(): Promise<LauncherPackage[]> {
        const manifests = await this.read<Manifest[]>('catalog_list');
        const skycraft = await Promise.all(manifests.filter(m => m.id === 'skycraft').map(m => this.mapPackage(m)));
        return [...skycraft, ...manifests.filter(m => m.id === PORT_ID).map(portPackage)];
    }
    catalogShow(id: string): Promise<unknown> { return this.invoke('catalog_show', { id }); }
    async getPackage(id: string): Promise<LauncherPackage> {
        // The host admits BO2Rust only for its four port commands, so its card comes from the catalog listing.
        if (id === PORT_ID) {
            const manifest = (await this.read<Manifest[]>('catalog_list')).find(m => m.id === PORT_ID);
            if (!manifest) throw new Error('BO2Rust is not in the catalog.');
            return portPackage(manifest);
        }
        // Any other entry can only be a pinned release: its card comes from its read-only plan.
        // The host admits SkyCraft alone for the Milestone 1 commands.
        if (id !== 'skycraft') return releasePackage(await this.getReleasePlan(id));
        return this.mapPackage(await this.read<Manifest>('package_get', { package: id }, `package_get:${id}`));
    }
    private async mapPackage(m: Manifest): Promise<LauncherPackage> {
        const [inventory, records, statuses] = await Promise.all([this.read<CliGames>('games_detect'), this.read<CliComponents>('components_list'), this.status()]);
        const game = inventory.games.find(g => g.game_id === 'skyrim-se');
        const status = statuses.find(s => s.package === m.id);
        const preview = uninstallPreview(status);
        const interrupted = !!status && !settled.includes(status.state);
        const state: DeploymentState = status?.session_active ? 'playing'
            : interrupted ? (status.state === 'restoring' ? 'restoring' : 'installing')
                : status?.state === 'deployed' ? (status.game_drift ? 'drift-blocked' : 'installed')
                    : status?.state === 'restored' ? 'restored' : 'fresh';
        const artifact = m.artifacts.find(a => a.id === m.id);
        const repo = m.repo.split('/').filter(Boolean).at(-1) ?? null;
        return {
            id: m.id, title: repo ?? m.id, displayTitle: repo ?? m.id, kind: 'passthrough', repo, author: m.creator,
            maturity: null, featured: true,
            // SkyCraft 0.1.2 GitHub release publication time, recorded in docs/recon-m1.md; other versions use the manifest check date.
            addedAt: m.version === '0.1.2' ? '2026-10-01T01:37:22Z' : artifact?.checked_on ?? '',
            lastPlayedAt: null, version: m.version, licence: m.license,
            listedPlatforms: listedPlatforms(m.listedPlatforms),
            sha256: artifact?.sha256 ?? null, description: m.runtimeDownloadDescription ?? '', games: ['skyrim'],
            // Detection is a store record, not proof of ownership.
            ownedGameIds: game ? ['skyrim'] : [], missingGameIds: game ? [] : ['skyrim'],
            readiness: game ? 'Skyrim Special Edition found in a Steam library.' : 'Needs Skyrim Special Edition',
            // Local native-hash approval is consent for these hashes, never a trust verdict.
            trustApprovalPending: !status?.native_approved, ready: !!game && records.components.every(c => component(c).verified), gamePresent: !!game,
            // The level comes from the CLI's evidence: Blocked only for a hash on the local blocklist, else Unverified.
            multiplayer: false, trust: evidenceTrust(status?.evidence, status?.approval_error?.startsWith('REVOKED_HASH') ? 'Blocked' : 'Unverified'), example: false, isLocal: false,
            state, components: records.components.map(component), runtimeDownloads: m.runtimeDownloads, tipRecipientCount: tipRecipientCount(m), interrupted,
            ...(m.runtimeDownloadDescription ? { runtimeDownloadDescription: m.runtimeDownloadDescription } : {}),
            ...(status?.evidence !== undefined ? { evidence: status.evidence } : {}),
            // status --json reports session_active=false when the session cannot be verified; never show that as idle.
            sessionError: status?.session_error || undefined,
            // RV3: also for an interrupted ledger, whose repair needs the game folder; a removed package has no game to miss.
            ...(status && status.state !== 'restored' && status.game_missing ? { gameMissing: true } : {}),
            gameVersion: game?.fingerprint?.file_version ?? 'Unknown',
            ...(status?.state === 'deployed' && !status.game_missing && status.game_root ? { installLocation: status.game_root } : {}),
            ...(preview ? { uninstallPreview: preview } : {}),
            gameRequirements: gameRequirements(m),
            ...(hasOfficialReleasePage(m) ? { hasOfficialReleasePage: true as const } : {}),
            launchCommand: status?.game_root && m.passthrough ? `${status.game_root}\\${m.passthrough.launch.exe}` : undefined,
            keptChanged: status?.components?.flatMap(c => c.kept_changed ?? []) ?? [],
        };
    }
    async detectGames(): Promise<Game[]> {
        const report = await this.read<CliGames>('games_detect');
        const games: Game[] = report.games.map(g => ({ id: g.game_id === 'skyrim-se' ? 'skyrim' : g.game_id, title: names[g.game_id] ?? g.game_id, version: g.fingerprint?.file_version ?? 'Unknown', source: g.store === 'steam' ? 'Steam' : g.store, policy: g.policy.offline_modding_allowed && !g.policy.online_anti_cheat ? 'allowed' : 'mods-off', note: g.ownership_evidence,
            ...(g.path ? { installLocation: g.path } : {}),
        }));
        if (report.minecraft_java.registered) games.push({ id: 'minecraft', title: 'Minecraft Java', version: 'Not checked', source: 'Microsoft Store', policy: 'allowed', note: report.minecraft_java.note ?? 'Store registration is informational only.' });
        return games;
    }
    async planInstall(id: string): Promise<InstallPlan> {
        const p = await this.invoke<CliPlan>('install_plan', { package: id });
        return {
            packageId: p.package, digest: p.digest, approvalsDigest: p.approvals_digest, gameRoot: p.game_root,
            adds: [...p.adds, ...p.created_directories.map(d => `${d}/ (new folder)`)], overwrites: p.overwrites, externalState: p.external_state,
            firstLaunch: ['Bundled Prism may ask for Microsoft sign-in and download Minecraft, Fabric and Java.'], missing: p.missing_components,
            trustApprovalRequired: p.required_approvals.native.length > 0, downloadApprovalRequired: p.required_approvals.download.length > 0,
            downloads: p.required_approvals.download, nativeApprovals: p.required_approvals.native,
            keptInPlace: p.kept_in_place ?? [],
            componentNotes: (p.components ?? []).map(c => ({ id: c.id, title: c.title, satisfiedInPlace: c.satisfied_in_place, note: c.note })),
            // Passed on as the CLI wrote them; the dialog reads them through reports.ts.
            capabilityReports: record(p.capability_reports), capabilityDiffs: record(p.capability_diffs),
            capabilityUnavailable: p.capability_unavailable, evidence: p.evidence, reportFiles: planReportFiles(p),
        };
    }
    /**
     * The download step alone: the host runs exactly
     * `nosblox fetch <package> --expect-plan <digest> --approve-download --json`, never `--yes`
     * and never `--approve-native`. IPC: command `fetch`, arguments `{ package, expectPlan, approveDownload: true }`.
     */
    async downloadFirst(id: string, confirmation: DownloadConfirmation): Promise<DownloadResult> {
        if (!confirmation?.confirmed || confirmation.approveDownload !== true || !/^[0-9a-f]{64}$/.test(confirmation.expectPlan ?? ''))
            throw new Error('Approve the download of a complete, reviewed plan first.');
        try { return await this.invoke<DownloadResult>('fetch', { package: id, expectPlan: confirmation.expectPlan, approveDownload: true }); }
        finally { this.changedPackages(); }
    }
    /** Checks the user's own downloaded file against the recorded pin. Never establishes a pin. */
    importManualFile(componentId: string, path: string): Promise<Component> { return this.importComponentFile(path, componentId); }
    /** Scans and imports share the CLI's operation lock, so they run one at a time. */
    private componentQueue: Promise<unknown> = Promise.resolve();
    private serial<T>(task: () => Promise<T>): Promise<T> {
        const next = this.componentQueue.then(task, task);
        this.componentQueue = next.catch(() => undefined);
        return next;
    }
    /**
     * Checks one file against the recorded pins; the host admits only absolute local paths and the
     * CLI accepts only the pinned bytes. Without an id the CLI identifies the component by hash.
     */
    async importComponentFile(path: string, id?: string): Promise<Component> {
        const file = typeof path === 'string' ? path.trim() : '';
        if (!file) throw new ComponentFileError('PATH_REQUIRED', 'Enter the absolute path of the downloaded file.');
        return this.serial(async () => {
            let result: CliImport;
            try { result = await this.invoke<CliImport>('component_import_any', id ? { path: file, component: id } : { path: file }); }
            catch (error) { throw componentError(error); }
            finally { this.changedPackages(); }
            const records = await this.invoke<CliComponents>('components_list');
            const found = records.components.find(c => c.id === (result?.component ?? id));
            if (!found) throw new Error('The CLI did not report this component.');
            return component(found);
        });
    }
    async scanComponents(options: ScanOptions = {}): Promise<ComponentScan> {
        const dirs = (options.dirs ?? []).filter(dir => typeof dir === 'string' && dir.trim()).map(dir => dir.trim());
        return this.serial(async () => {
            try { return scan(await this.invoke<CliScan>('components_scan', { import: options.import === true, dirs })); }
            // An importing scan may have cached files.
            finally { if (options.import === true) this.changedPackages(); }
        });
    }
    /** The host reads the page address from the CLI's component list; only the id leaves the window. */
    async openComponentPage(id: string): Promise<void> { await this.invoke<null>('component_open_page', { component: id }); }
    async openPackageReleasePage(id: string): Promise<void> { await this.invoke<null>('package_open_release_page', { package: id }); }
    /** Window drops arrive as tauri://drag-enter, tauri://drag-leave and tauri://drag-drop ({ paths, position }). */
    async onFileDrop(handlers: FileDropHandlers): Promise<() => void> {
        const events = typeof window === 'undefined' ? undefined : window.__TAURI__?.event;
        if (!events) return () => {};
        const stops: (() => void | Promise<void>)[] = [];
        const stopAll = () => { for (const stop of stops.splice(0)) void stop(); };
        try {
            stops.push(await events.listen('tauri://drag-enter', () => handlers.hover(true)));
            stops.push(await events.listen('tauri://drag-leave', () => handlers.hover(false)));
            stops.push(await events.listen<unknown>('tauri://drag-drop', event => {
                handlers.hover(false);
                const paths = dropPaths(event?.payload);
                if (paths.length) handlers.drop(paths);
            }));
        }
        catch (error) {
            stopAll();
            throw error;
        }
        return stopAll;
    }
    install(id: string, confirmation?: InstallConfirmation): AsyncIterable<ProgressStep> {
        if (!confirmation?.confirmed || !confirmation.expectPlan || !confirmation.expectApprovals) throw new Error('Review and explicitly confirm a complete installation plan first.');
        return this.stream('install', { package: id, expectPlan: confirmation.expectPlan, expectApprovals: confirmation.expectApprovals, confirmed: true, approveDownload: confirmation.approveDownload === true, approveNative: confirmation.approveNative === true }, 'installing', 'installed');
    }
    launch(id: string, confirmation?: ActionConfirmation): AsyncIterable<ProgressStep> {
        if (!confirmation?.confirmed) throw new Error('Review and explicitly confirm the launch command first.');
        return this.stream('launch', { package: id, confirmed: true }, 'starting', 'installed');
    }
    uninstall(id: string, options?: { removeExternalState: boolean; confirmed?: boolean }): AsyncIterable<ProgressStep> {
        if (!options?.confirmed) throw new Error('Explicitly confirm uninstall first.');
        return this.stream('uninstall', { package: id, confirmed: true, removeExternalState: options.removeExternalState === true }, 'restoring', 'restored');
    }
    repair(id: string, rollback: boolean, confirmed: boolean): AsyncIterable<ProgressStep> {
        if (!confirmed) throw new Error('Explicitly confirm repair first.');
        return this.stream('repair', { package: id, confirmed: true, rollback }, rollback ? 'restoring' : 'installing', rollback ? 'restored' : 'installed');
    }
    status(): Promise<CliStatus[]> { return this.read<CliStatus[]>('status'); }
    async verify(id: string): Promise<string> {
        let v: CliVerification;
        try { v = await this.invoke<CliVerification>('verify', { package: id }); }
        finally { this.changedPackages(); }
        return `Verified ${v.state}: ${v.baseline_files} baseline files, ${v.touched_paths} touched paths${v.full ? ', full hash check' : ''}.`;
    }
    /**
     * The CLI does not stream, so the host sends start/finished events around one CLI run.
     * The start event becomes the first step; the final step comes from the CLI's JSON result,
     * so a missing channel event can neither hang the stream nor hide an error.
     */
    private async *stream(command: string, args: Record<string, unknown>, start: DeploymentState, end: DeploymentState): AsyncIterable<ProgressStep> {
        const channel = new (this.core().Channel)();
        const queue: ProgressStep[] = [];
        let wake: (() => void) | undefined;
        let complete = false;
        let started = false;
        let failure: { error: unknown } | undefined;
        const notify = () => { const resolve = wake; wake = undefined; resolve?.(); };
        channel.onmessage = event => {
            if (event?.event === 'start' && !started && !complete) {
                started = true;
                queue.push({
                    state: start, message: messages[command]?.start ?? `${command}: started.`, percent: 0,
                    ...(command === 'launch' ? { launchCommandStarted: true } : {}),
                });
                notify();
            }
        };
        const result = this.invoke<CliResult | null>(command, { ...args, progress: channel }).then(value => {
            // Launch returns a session report; only ledger commands report a ledger state.
            const ledger = command === 'launch' ? undefined : value?.state;
            const state = ledger === 'restored' ? 'restored' : ledger === 'deployed' ? 'installed' : end;
            queue.push({ state, message: messages[command]?.end ?? `${command}: finished.`, percent: 100 });
        }, error => { failure = { error }; }).finally(() => { this.changedPackages(); complete = true; notify(); });
        while (!complete || queue.length) {
            if (queue.length) yield queue.shift()!;
            else await new Promise<void>(resolve => { wake = resolve; });
        }
        await result;
        if (failure) throw failure.error;
    }
    // ---- BO2Rust (ports-m4.md slices 1 and 2). The host runs the CLI with the folders saved in its own settings. ----
    private portTasks = new PortTasks();
    private readPort<T>(command: string, id: string, key: string): Promise<T> {
        // Bound the shared read so Retry can start a new request even if IPC never replies.
        return this.cache.read(key, () => new Promise<T>((resolve, reject) => {
            const timer = setTimeout(() => reject(new Error('Checking BO2Rust took too long.')), 30_000);
            void this.invoke<T>(command, { package: id }).then(resolve, reject).finally(() => clearTimeout(timer));
        }), true);
    }
    getPortStatus(id: string): Promise<PortStatus> { return this.readPort('port_status', id, `port_status:${id}`); }
    async verifyBuiltRuntime(id: string, revision: string): Promise<number> {
        const files = await this.invoke<unknown>('port_verify_built_runtime', { package: id, revision });
        if (typeof files !== 'number' || !Number.isSafeInteger(files) || files <= 0) throw new Error('No verified build files reported.');
        return files;
    }
    getPortFolders(id: string): Promise<PortFolders> { return this.readPort('port_folders_get', id, `port_folders:${id}`); }
    setPortFolder(id: string, kind: PortFolderKind, path: string, diagOp?: string, verifyRelink?: boolean): Promise<PortFolders> {
        return this.afterPort(id, () => this.invoke<PortFolders>('port_folder_set', withOp({ package: id, kind, path: typeof path === 'string' ? path.trim() : '', ...(verifyRelink ? { verifyRelink: true } : {}) }, diagOp)))();
    }
    pickPortFolder(id: string, kind: PortFolderKind): Promise<string | null> {
        return this.invoke<{ path: string | null }>('port_folder_pick', { package: id, kind }).then(picked => picked.path);
    }
    preparePort(id: string, options: { confirmed: boolean; approve?: PortOutput[]; diagOp?: string }): Promise<PortPrepareResult> {
        if (!options?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm the build first.'));
        const approve = options.approve;
        // Only the checked files' path, size and hash leave the window; the host compares them with the CLI's.
        const args = withOp(approve ? { package: id, confirmed: true, approveNative: true, approved: approve.map(o => [o.path, o.size, o.sha256]) }
            : { package: id, confirmed: true, approveNative: false }, options.diagOp);
        // Reports, diffs and evidence are read from port_status only (verification-and-tips.md 2.7):
        // whatever else a prepare result carries stops here.
        const result = async (): Promise<PortPrepareResult> => {
            const r = await this.invoke<PortPrepareResult>('port_prepare', args);
            return { package: r.package, rev: r.rev, runtimeDir: r.runtimeDir, outputs: r.outputs, approved: r.approved };
        };
        return this.portTasks.run(id, approve ? 'approving' : 'building', this.afterPort(id, result));
    }
    launchPort(id: string, confirmation: ActionConfirmation): Promise<PortLaunchResult> {
        if (!confirmation?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm Play first.'));
        return this.portTasks.run(id, 'starting', this.afterPort(id, () => this.invoke<PortLaunchResult>('port_launch', withOp({ package: id, confirmed: true }, confirmation.diagOp))));
    }
    importPrepared(id: string, path: string, confirmation: ActionConfirmation): Promise<PortImportResult> {
        if (!confirmation?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm the import first.'));
        return this.portTasks.run(id, 'importing', this.afterPort(id, () => this.invoke<PortImportResult>('port_assets_import', withOp({ package: id, path: typeof path === 'string' ? path.trim() : '', confirmed: true }, confirmation.diagOp))));
    }
    hostPort(id: string, confirmation: ActionConfirmation): Promise<PortHostResult> {
        if (!confirmation?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm hosting first.'));
        return this.portTasks.run(id, 'hosting', this.afterPort(id, () => this.invoke<PortHostResult>('port_host', withOp({ package: id, confirmed: true }, confirmation.diagOp))));
    }
    internetHostAvailable(): Promise<boolean> {
        return this.invoke<unknown>('port_internet_host_available').then(value => value === true, () => false);
    }
    hostPortInternet(inviteId: string, confirmed: boolean, secondInviteId?: string): Promise<number> {
        if (confirmed !== true) return Promise.reject(new Error('CONFIRM_REQUIRED: confirm Internet hosting first.'));
        return this.afterPort(PORT_ID, () => this.invoke<number>('port_host_internet', { inviteId, confirmed: true, secondInviteId }))();
    }
    joinPortInternet(inviteId: string, confirmed: boolean): Promise<void> {
        if (confirmed !== true) return Promise.reject(new Error('CONFIRM_REQUIRED: confirm Internet joining first.'));
        return this.afterPort(PORT_ID, async () => {
            const started = performance.now();
            // This native command returns only after genuine lobby admission, not when signaling starts.
            await this.invoke<void>('port_join_internet', { inviteId, confirmed: true });
            const elapsed = Math.round(performance.now() - started);
            if (Number.isSafeInteger(elapsed) && elapsed >= 0) {
                this.internetJoinTimings = [...this.internetJoinTimings.slice(-7), elapsed];
            }
        })();
    }
    recentInternetJoinTimings(): readonly number[] { return [...this.internetJoinTimings]; }
    /** Only the invite id leaves the window; the host reads the stored descriptor and keeps its code. */
    async joinPort(inviteId: string, confirmation: PortJoinConfirmation): Promise<PortJoinResult> {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the join first.');
        // SD13: a Play still opening is waited for; then its window moves into the friend's lobby.
        const opening = afterOpening(this.portTasks);
        if (opening) await opening;
        return this.portTasks.run(PORT_ID, 'joining', this.afterPort(PORT_ID, () => this.invoke<PortJoinResult>('port_join', withOp({ inviteId, confirmed: true }, confirmation.diagOp))));
    }
    switchPort(id: string, op: 'home' | 'leave', diagOp?: string): Promise<PortSwitchResult> {
        if (op !== 'home' && op !== 'leave') return Promise.reject(new Error('UNKNOWN_SWITCH: choose home or leave.'));
        return this.portTasks.run(id, 'switching', this.afterPort(id, () => this.invoke<PortSwitchResult>('port_switch', withOp({ package: id, op }, diagOp))));
    }
    stopPort(id: string, diagOp?: string): Promise<PortStopResult> { return this.portTasks.run(id, 'stopping', this.afterPort(id, () => this.invoke<PortStopResult>('port_stop', withOp({ package: id }, diagOp)))); }
    /** P4.4: the host runs exactly `remove <id> --yes [--remove-saves] --json`. */
    removePort(id: string, options: { confirmed: boolean; removeSaves: boolean; diagOp?: string }): Promise<PortRemoveResult> {
        if (!options?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm the removal first.'));
        const removeSaves = options.removeSaves === true;
        return this.portTasks.run(id, 'removing', this.afterPort(id, async () => readPortRemove(await this.invoke<unknown>('port_remove', withOp({ package: id, confirmed: true, removeSaves }, options.diagOp)))));
    }
    /** Read-only, never cached: each consent screen shows the plan as it is now. */
    async getReleasePlan(id: string): Promise<ReleasePlan> { return readReleasePlan(await this.invoke<unknown>('release_plan', { package: id })); }
    /**
     * `release setup <id> --yes [--approve-download] --json`. The host first compares the plan's
     * `setupReplaces` with `replaces`, the files the player saw it delete.
     */
    async setupRelease(id: string, confirmation: ReleaseSetupConfirmation): Promise<ReleaseSetupResult> {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the set-up first.');
        const replaces = Array.isArray(confirmation.replaces) ? confirmation.replaces.filter((item): item is string => typeof item === 'string') : [];
        return readReleaseSetup(await this.invoke<unknown>('release_setup', { package: id, confirmed: true, approveDownload: confirmation.approveDownload === true, replaces }));
    }
    /** `release approve <id> --expect-plan <digest> --yes --json`: exactly the plan on screen. */
    async approveRelease(id: string, confirmation: ReleaseApproveConfirmation): Promise<ReleaseApproveResult> {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the approval first.');
        if (!/^[0-9a-f]{64}$/.test(confirmation.expectPlan ?? '')) throw new Error('PLAN_CHANGED: review a complete plan first.');
        return readReleaseApprove(await this.invoke<unknown>('release_approve', { package: id, expectPlan: confirmation.expectPlan, confirmed: true }));
    }
    async removeRelease(id: string, confirmation: ActionConfirmation): Promise<ReleaseRemoveResult> {
        if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the removal first.');
        return readReleaseRemove(await this.invoke<unknown>('release_remove', { package: id, confirmed: true }));
    }
    portTask(id: string): PortTask | null { return this.portTasks.current(id); }
    onPortTask(listener: (id: string, task: PortTask) => void): () => void { return this.portTasks.onStart(listener); }
    clearPortTask(id: string): void { this.portTasks.clear(id); }
    async listFriends(): Promise<Friend[]> { return (await this.getSocial())?.contacts.map(contactFriend) ?? []; }
    getInvites(): Promise<InviteLists> { return this.invoke('invites_get'); }
    syncInvites(manual = false, diagOp?: string): Promise<InviteSyncReport> { return this.invoke('invites_sync', withOp({ manual }, diagOp)); }
    sendInvite(friend: string, packageId: string, note?: string, diagOp?: string): Promise<SentInvite<HostedInvite>> { return this.invoke('invite_send', withOp({ friend, packageId, note }, diagOp)); }
    respondInvite(id: string, accept: boolean, diagOp?: string): Promise<SentInvite<ReceivedInvite>> { return this.invoke('invite_respond', withOp({ inviteId: id, accept }, diagOp)); }
    sendJoinDetails(id: string, join: Join): Promise<SentInvite<HostedInvite>> {
        // The host builds BO2Rust's port-lobby details itself and refuses them from this window.
        if (join.kind === 'port-lobby') return Promise.reject(new Error('SIGNAL_INVALID: BO2Rust join details are sent automatically while you host.'));
        // Copy only Join fields, even if JavaScript callers attach package facts.
        const details: Join = join.kind === 'address' ? { kind: 'address', host: join.host, port: join.port }
            : { kind: 'game-link', value: join.value };
        return this.invoke('invite_send_session', { inviteId: id, join: details });
    }
    revokeInvite(id: string, diagOp?: string): Promise<SentInvite<HostedInvite>> { return this.invoke('invite_revoke', withOp({ inviteId: id }, diagOp)); }
    /** The window's diagnostics batches (src/diag.ts) to `diag_ui`; a failure is dropped, never shown. */
    sendDiag(records: Record<string, string>[]): Promise<unknown> { return this.invoke('diag_ui', { records }).catch(() => undefined); }
    markJoined(id: string): Promise<ReceivedInvite> { return this.invoke('invite_mark_joined', { inviteId: id }); }
    /** The backend's `invites://changed` event (social.rs `invites_changed`); it carries nothing. */
    onInvitesChanged(listener: () => void): () => void {
        const events = typeof window === 'undefined' ? undefined : window.__TAURI__?.event;
        if (!events) return () => {};
        let live = true;
        let stop: (() => void | Promise<void>) | null = null;
        void events.listen('invites://changed', () => { if (live) listener(); })
            .then(unlisten => { if (live) stop = unlisten; else void unlisten(); }, () => { /* No event: pages still re-read on their own timers. */ });
        return () => { live = false; if (stop) void stop(); };
    }
    /**
     * SL4 rule 2: the backend watcher's `ports://session-changed` (ports.rs `SESSION_CHANGED`); it
     * carries nothing. One listener serves every page: it drops the cached port-status first (quietly,
     * without a data-generation change), so the reads the event starts wait for the CLI, then tells
     * each page.
     */
    private sessionListeners = new Set<() => void>();
    private sessionStop: Promise<(() => void | Promise<void>) | null> | null = null;
    onSessionChanged(listener: () => void): () => void {
        const events = typeof window === 'undefined' ? undefined : window.__TAURI__?.event;
        if (!events) return () => {};
        this.sessionListeners.add(listener);
        this.sessionStop ??= events.listen('ports://session-changed', () => {
            this.cache.forget(key => key === `port_status:${PORT_ID}`);
            for (const each of [...this.sessionListeners]) each();
        }).catch(() => null); // No event: pages keep their own timers.
        return () => {
            this.sessionListeners.delete(listener);
            if (this.sessionListeners.size || !this.sessionStop) return;
            const stopping = this.sessionStop; this.sessionStop = null;
            void stopping.then(stop => { if (stop) void stop(); });
        };
    }
    /** SL1: the backend's `lifecycle://stays-open` and `lifecycle://quit-asked` events (lifecycle.rs); they carry nothing. */
    onAppLifecycle(handlers: AppLifecycleHandlers): () => void {
        const events = typeof window === 'undefined' ? undefined : window.__TAURI__?.event;
        if (!events) return () => {};
        let live = true;
        const stops: (() => void | Promise<void>)[] = [];
        const listen = (name: string, handler: () => void) => void events.listen(name, () => { if (live) handler(); })
            .then(unlisten => { if (live) stops.push(unlisten); else void unlisten(); }, () => { /* No event: the window closes as before SL1. */ });
        listen('lifecycle://stays-open', () => handlers.staysOpen());
        listen('lifecycle://quit-asked', () => handlers.quitAsked());
        return () => { live = false; for (const stop of stops.splice(0)) void stop(); };
    }
    /** SL1 rule 3: `app_stop_and_quit`. On success nosblox exits and this may never resolve. */
    async stopGameAndQuit(diagOp?: string): Promise<void> {
        try { await this.invoke<null>('app_stop_and_quit', withOp({}, diagOp)); }
        finally { this.changedPort(PORT_ID); }
    }
    joinCandidates(port: number): Promise<Extract<Join, { kind: 'address' }>[]> { return this.invoke('connect_candidates', { port }); }
    checkJoinAddress(host: string, port: number): Promise<JoinAddressCheck> { return this.invoke('connect_probe', { host, port }); }
    /** S7.2b F3: host errors arrive as strings; keep them verbatim as Error messages, as `invoke` does. */
    async resetSignalClockFloor(confirmed: true): Promise<void> {
        try { await resetSignalClockFloor(confirmed); }
        catch (error) { throw error instanceof Error ? error : new Error(typeof error === 'string' ? error : JSON.stringify(error)); }
    }
    /** HX14: read-only, so nothing is cached or invalidated; each visit reads it fresh. */
    async getUpdates(): Promise<import('./types').UpdatesReport> { return readUpdates(await this.invoke<unknown>('updates_list')); }
    async listInvites(): Promise<Invite[]> {
        const social = await this.getSocial();
        if (!social) return [];
        const invites = await this.getInvites();
        return Promise.all(invites.received.filter(entry => entry.state.state === 'pending').map(async entry => {
            const pkg = await this.getPackage(entry.packageId);
            return inviteCard(entry, pkg, { canJoin: pkg.gamePresent, label: pkg.readiness }, social.contacts.find(contact => contact.pubkey === entry.host));
        }));
    }
    /**
     * Zap tips (verification-and-tips.md 3.9). The IPC command names and argument shapes, one place each.
     * The window sends ids, a total, a comment and a mode: never a key, a URL, an address or a share.
     */
    readonly zap: TipApi = {
        open: async target => readSession(await this.invoke('zap_open', { target: target.kind === 'contact' ? { kind: 'contact', pubkey: target.pubkey } : { kind: 'package', packageId: target.packageId } })),
        resolve: async sessionId => readResolved(await this.invoke('zap_resolve', { sessionId })),
        review: async input => readReview(await this.invoke('zap_review', { sessionId: input.sessionId, totalSat: input.totalSat, comment: input.comment, mode: input.mode })),
        prepare: async (sessionId, recipientIndex) => readInvoice(await this.invoke('zap_prepare', { sessionId, recipientIndex })),
        openWallet: async zapId => { await this.invoke<null>('zap_open_wallet', { zapId }); },
        status: async zapId => readReceiptState(await this.invoke('zap_status', { zapId })),
        close: async sessionId => { await this.invoke<null>('zap_close', { sessionId }); },
        history: async () => readHistory(await this.invoke('zap_history')),
        network: async () => readNetwork(await this.invoke('zap_network')),
    };
    // The trio below is the mock-only preview of NWC, phone, caps and routing; real tips go through `zap`.
    async resolveTipRecipients(_id: string): Promise<TipRecipient[]> { return []; }
    async prepareTip(_input: TipInput): Promise<PreparedTip> { return unsupported(); }
    async payTip(_method: PaymentMethod): Promise<PaymentResult> { return unsupported(); }
    async getSettings(): Promise<Settings> { return { enabled: { qr: false, phone: false, nwc: false, handoff: false }, defaultMethod: 'phone', rules: [], nwcConnected: false, perZapCap: 0, perDayCap: 0, allowance: false, identity: 'remote', friendsVisibility: 'private', trustPolicy: 'approve-version', relays: [] }; }
    async saveSettings(_settings: Settings): Promise<Settings> { return unsupported(); }
}
