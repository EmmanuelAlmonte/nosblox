export type PackageKind = 'passthrough' | 'port';
export type Trust = 'Blocked' | 'Unverified' | 'Scanned' | 'Source-matched' | 'Reviewed';
export type DeploymentState = 'fresh' | 'checking' | 'backing-up' | 'installing' | 'verifying' | 'installed' | 'starting' | 'playing' | 'rolling-back' | 'rolled-back' | 'drift-blocked' | 'restoring' | 'restored' | 'recovered';
export type Scenario = 'fresh' | 'manual-needed' | 'in-place' | 'installed' | 'playing' | 'drift' | 'game-missing' | 'install-failed' | 'game-running' | 'recovered';
export type ReviewState = 'normal' | 'loading' | 'empty' | 'error';
export type PaymentMethod = 'qr' | 'phone' | 'nwc' | 'handoff';
export type Visibility = 'public' | 'anonymous' | 'private';
export interface Component {
    id: string;
    title: string;
    instructions: string;
    /** The pinned archive is in the cache, or the exact pinned files are already in the game folder. */
    verified: boolean;
    /** Short name for buttons and messages, such as "SKSE". */
    name?: string;
    /** Plain steps from the component record: the exact file to click and what to avoid. */
    guide?: ComponentGuide;
    /** The pinned archive is in nosblox's cache. */
    cached?: boolean;
    /** Every target file is already in the game folder with the pinned hash. nosblox uses them as is and never removes them. */
    satisfiedInPlace?: boolean;
    /** Real API only: plain note when some (not all) of the component's files are already in the game folder. */
    presentNote?: string;
}
export interface ComponentGuide {
    /** The exact file name shown on the official page. */
    fileLabel: string;
    /** The page section that lists it, such as "Main files". */
    section: string;
    steps: string[];
    avoid: string[];
}
/** Where a scan found a matching archive: the Downloads folder, Vortex, Mod Organizer 2 or a folder the player added. */
export type ComponentSource = 'downloads' | 'vortex' | 'mo2' | 'dir';
export interface FoundComponentFile { path: string; source: ComponentSource; }
/** A file that looks related but is not the pinned archive, with a plain explanation. */
export interface ComponentDiagnosis { path: string; component: string | null; code: string; message: string; }
export interface ComponentScan {
    components: { id: string; cached: boolean; satisfiedInPlace: boolean; found: FoundComponentFile | null }[];
    diagnoses: ComponentDiagnosis[];
    searched: { source: ComponentSource; path: string; exists: boolean }[];
}
export interface ScanOptions {
    /** Copy matching archives into the nosblox cache. */
    import?: boolean;
    /** Extra folders to search, such as a dropped folder. */
    dirs?: string[];
}
export interface FileDropHandlers {
    hover(active: boolean): void;
    drop(paths: string[]): void;
}
export interface TipRecipient {
    name: string;
    npub: string;
    providerDomain: string;
    weight: number;
    role: string;
}
export type GameId = 'skyrim' | 'minecraft' | 'fallout4' | 'outerwilds' | 'gtasa' | 'skate3' | 'hl2' | 'bo2' | 'ror2' | 'dide';
export type Maturity = 'Prototype' | 'Partial campaign';
export interface Joinability { canJoin: boolean; label: string; }
/** Example header identity; no account or signer is accessed. */
export interface Profile { displayName: string; avatarInitial: string; npub: string; }
export type PrimaryAction =
    | { kind: 'play' }
    | { kind: 'setup'; steps: string[] }
    | { kind: 'get-game'; gameId: GameId; gameName: string }
    | { kind: 'blocked'; reason: string }
    | { kind: 'playing' };
export type CatalogPlatform = 'windows' | 'macos';
export interface LauncherPackage {
    id: string;
    /** Short product name for dialogs. */
    title: string;
    kind: PackageKind;
    /** Readable card/hero name, including the game name for ports. */
    displayTitle: string;
    /** Repository name only, never an inferred URL. */
    repo: string | null;
    /** Person/handle; unknown local authors use the example placeholder You. */
    author: string;
    maturity: Maturity | null;
    featured: boolean;
    /** ISO timestamps: example data, not measured play history. */
    addedAt: string;
    lastPlayedAt: string | null;
    version: string;
    /** Declared by the validated listing for this exact catalog version, if present. */
    listedPlatforms?: readonly CatalogPlatform[];
    licence: string;
    sha256: string | null;
    description: string;
    games: GameId[];
    /** Example ownership split, not an ownership grant from detection. */
    ownedGameIds: GameId[];
    missingGameIds: GameId[];
    /** Ownership line only; excludes maturity and setup instructions. */
    readiness: string;
    /** Per-release example consent; cleared by successful confirmed mock install. */
    trustApprovalPending: boolean;
    /** Legacy prerequisite summary, not permission to Play; use primaryAction. */
    ready: boolean;
    gamePresent: boolean;
    multiplayer: boolean;
    trust: Trust;
    example: boolean;
    isLocal: boolean;
    state: DeploymentState;
    components: Component[];
    /** Real API only: the CLI ledger reports an unfinished deploy or restore that needs repair. */
    interrupted?: boolean;
    /** Real API only: the CLI could not verify the last game session (for example SESSION_UNVERIFIED). Recovery is a CLI action. */
    sessionError?: string;
    /** Real API only (RV2): nosblox records the package as installed, but the game's executable is gone from that folder (uninstalled or moved). */
    gameMissing?: boolean;
    /** Real API only: measured executable file version of the detected game. */
    gameVersion?: string;
    /** Recorded deployment root for a current, non-missing managed installation. */
    installLocation?: string;
    /** Expected file categories from the validated deployed ledger, without file paths. */
    uninstallPreview?: { remove: number; restore: number; keep: number };
    /** The canonical manifest records a release page for this version. */
    hasOfficialReleasePage?: true;
    /** Game versions listed by the canonical package manifest, not installed-game results. */
    gameRequirements?: GameVersionRequirement[];
    /** Real API only: the exact loader path the CLI launches, for the confirmation dialog. */
    launchCommand?: string;
    /** Real API only: files that were already installed (kept, not owned) and changed after install; launch refuses until they match again. */
    keptChanged?: string[];
    runtimeDownloads: boolean;
    /** The manifest's own words about what it downloads at run time. Manifest text: shown bounded, never as a result. */
    runtimeDownloadDescription?: string;
    /** How many tip recipients the manifest lists. Names, npubs and provider domains arrive only when a tip is opened. */
    tipRecipientCount: number;
    /** What nosblox checked on this PC (verification-and-tips.md 2.4), as the CLI sent it; read through `readEvidence`. */
    evidence?: unknown;
    /** A pinned release (ports-m4.md HX11 amendment): its steps come from `release plan` on its page. */
    release?: true;
    port?: {
        ownedContent: string;
        build: string;
        host: string;
        join: string;
        saveLocation: string;
    };
}
export interface Game {
    id: string;
    title: string;
    version: string;
    source: string;
    policy: 'allowed' | 'mods-off';
    note: string;
    /** Folder reported by local game detection, never inferred from a store registration. */
    installLocation?: string;
}
export interface GameVersionRequirement {
    game: string;
    role: 'host' | 'companion' | 'content-source';
    versions: string[];
}
export interface InstallPlan {
    packageId: string;
    adds: string[];
    overwrites: string[];
    externalState: string[];
    firstLaunch: string[];
    missing: string[];
    trustApprovalRequired: boolean;
    /** Real API only: CLI plan digest that install must match; null while the plan is incomplete. */
    digest?: string | null;
    approvalsDigest?: string | null;
    gameRoot?: string;
    downloadApprovalRequired?: boolean;
    downloads?: { filename: string; size: number; source_url: string; sha256: string }[];
    nativeApprovals?: { name: string; size: number; sha256: string; source: string; approval?: string[] }[];
    /** Real API only: files already installed with the verified bytes; not written, not owned, never removed. */
    keptInPlace?: string[];
    /** Real API only: what install does with each manual component's existing files, in plain words. */
    componentNotes?: { id: string; title: string; satisfiedInPlace: boolean; note: string }[];
    /** Capability reports keyed by SHA-256, as the CLI sent them (2.5); read through `reportViews`. */
    capabilityReports?: ReportMap;
    /** Capability diffs against the version approved before, keyed by SHA-256 (2.3). */
    capabilityDiffs?: ReportMap;
    /** Files that have no report, each with a reason code (`{ name, sha256, reason }`). */
    capabilityUnavailable?: unknown;
    /** What nosblox checked for this plan (2.4). */
    evidence?: unknown;
    /** Every file the plan has a report or a no-report reason for, with the name the plan gives it. */
    reportFiles?: ReportFile[];
}
/** Report, diff and evidence members cross the IPC boundary as the CLI wrote them and are parsed where they are shown. */
export type ReportMap = Record<string, unknown>;
/** One file a capability report belongs to: its plan name and exact hash. */
export interface ReportFile { name: string; sha256: string; }
/** Explicit consent for the download step alone (`fetch`): the reviewed digest and the download approval. */
export interface DownloadConfirmation { confirmed: boolean; expectPlan: string; approveDownload: boolean; }
/** `nosblox fetch <package> --expect-plan <digest> --approve-download --json`. */
export interface DownloadResult { package: string; state: string; cached: { filename: string; size: number; sha256: string }[]; }
/** Explicit user consent for one reviewed plan. The real API refuses to install without it. */
export interface InstallConfirmation { confirmed: boolean; expectPlan: string; expectApprovals?: string; approveDownload: boolean; approveNative: boolean; }
/** `diagOp`: the diagnostics op of the player action (src/diag.ts); the backend logs with it. */
export interface ActionConfirmation { confirmed: boolean; diagOp?: string; }
/** A join's confirmation. A running game is never closed by a join: its window moves (ports-m4.md SD13). */
export type PortJoinConfirmation = ActionConfirmation;
export interface ProgressStep {
    state: DeploymentState;
    message: string;
    percent: number;
    /** The native bridge located its CLI and is about to run the launch command. */
    launchCommandStarted?: true;
}
export interface Friend {
    id: string;
    name: string;
    npub: string;
    presence: 'online' | 'offline' | 'unknown';
    activity: string;
    packageId?: string;
    /** Computed on every mock read when packageId is present. */
    joinability?: Joinability;
}
export interface Invite {
    id: string;
    friend: Friend;
    packageId: string;
    packageTitle: string;
    joinability: Joinability;
}
export interface RouteRule {
    id: string;
    over: number;
    action: 'device' | 'hello';
}
export interface Settings {
    enabled: Record<PaymentMethod, boolean>;
    defaultMethod: PaymentMethod;
    rules: RouteRule[];
    nwcConnected: boolean;
    perZapCap: number;
    perDayCap: number;
    allowance: boolean;
    identity: 'remote' | 'vault';
    friendsVisibility: 'private' | 'published';
    trustPolicy: 'approve-version' | 'reviewed-only';
    relays: string[];
}
export interface TipInput {
    amount: number;
    comment: string;
    visibility: Visibility;
}
export interface TipPart extends TipRecipient {
    amount: number;
}
export interface PreparedTip extends TipInput {
    packageId: string;
    recipients: TipPart[];
    visibilityText: string;
}
export type PaymentResult = {
    kind: 'qr';
    invoices: {
        recipient: string;
        amount: number;
        exampleCode: string;
    }[];
} | {
    kind: 'phone';
    message: string;
} | {
    kind: 'nwc';
    message: string;
} | {
    kind: 'handoff';
    message: string;
    exampleCode: string;
};
/** SL1 (docs/design/session-lifecycle.md section 5): what the backend tells the window about closing. */
export interface AppLifecycleHandlers {
    /** The close button kept nosblox open while a game runs (the window hid or minimized). */
    staysOpen(): void;
    /** Quit was chosen while a game runs: ask before quitting. */
    quitAsked(): void;
}
export interface AppLifecycleApi {
    /** The backend's `lifecycle://stays-open` and `lifecycle://quit-asked` events; returns the unsubscribe function. */
    onAppLifecycle?(handlers: AppLifecycleHandlers): () => void;
    /**
     * "Stop the game and quit": Stop for every running game, then nosblox exits the usual way.
     * Rejects with the error when Stop fails or a Play or Join is still starting; nosblox then stays open.
     */
    stopGameAndQuit?(diagOp?: string): Promise<void>;
}
export interface LauncherApi extends SocialApi, InviteApi, SignerApi, PortApi, ReleaseApi, AppLifecycleApi {
    /** Tips paid from the player's own wallet (verification-and-tips.md 3.9, 3.10). */
    zap: TipApi;
    getProfile(): Promise<Profile>;
    listCatalog(): Promise<LauncherPackage[]>;
    getPackage(id: string): Promise<LauncherPackage>;
    catalogShow?(id: string): Promise<unknown>;
    detectGames(): Promise<Game[]>;
    planInstall(id: string): Promise<InstallPlan>;
    importManualFile(componentId: string, path: string): Promise<Component>;
    /** Searches the usual download folders (and any added folders) for the pinned archives. */
    scanComponents(options?: ScanOptions): Promise<ComponentScan>;
    /** Checks one file against the recorded pins; without an id the file is identified by its hash. Refusals throw ComponentFileError. */
    importComponentFile(path: string, id?: string): Promise<Component>;
    /** Opens the official page of a listed component in the default browser. The window never supplies the address. */
    openComponentPage(id: string): Promise<void>;
    /** Opens a recorded package release page; no caller-supplied URL. */
    openPackageReleasePage?(id: string): Promise<void>;
    /** Successful native Internet Join command durations (ms), newest last, for this window only. */
    recentInternetJoinTimings?(): readonly number[];
    /** Files dropped on the window. Resolves to a function that stops listening. */
    onFileDrop(handlers: FileDropHandlers): Promise<() => void>;
    /**
     * The download step alone, so the capability reports can be shown before native consent.
     * Never installs and never approves native code. Done only when it resolves and a fresh
     * plan lists no download.
     */
    downloadFirst?(id: string, confirmation: DownloadConfirmation): Promise<DownloadResult>;
    install(id: string, confirmation?: InstallConfirmation): AsyncIterable<ProgressStep>;
    launch(id: string, confirmation?: ActionConfirmation): AsyncIterable<ProgressStep>;
    uninstall(id: string, options?: {
        removeExternalState: boolean;
        confirmed?: boolean;
    }): AsyncIterable<ProgressStep>;
    /** Real API only: resume or roll back an interrupted transaction. */
    repair?(id: string, rollback: boolean, confirmed: boolean): AsyncIterable<ProgressStep>;
    /** Real API only: CLI restore/deploy verification summary. */
    verify?(id: string): Promise<string>;
    /** HX14, read-only: `nosblox updates --json`, each installed entry against the catalog's listed pin. */
    getUpdates(): Promise<UpdatesReport>;
    listFriends(): Promise<Friend[]>;
    listInvites(): Promise<Invite[]>;
    // Mock-only preview of NWC, phone, caps and routing. The real API keeps stubs; real tips go through `zap`.
    resolveTipRecipients(id: string): Promise<TipRecipient[]>;
    prepareTip(input: TipInput): Promise<PreparedTip>;
    payTip(method: PaymentMethod): Promise<PaymentResult>;
    getSettings(): Promise<Settings>;
    saveSettings(settings: Settings): Promise<Settings>;
}
// ---- Updates (hub-redesign.md 3.3, HX14) ------------------------------------------------
/** The five statuses of `nosblox updates --json`, in the CLI's precedence order. */
export const updateStatuses = ['installed-pin-revoked', 'installed-pin-unknown', 'update-available', 'update-pending-review', 'up-to-date'] as const;
export type UpdateStatus = typeof updateStatuses[number];
/** One existing CLI command an update runs, as data. The window never runs it; it names the step. */
export interface UpdateStep { order: number; command: string; args: string[]; what: string; }
export interface UpdateArtifactPin { id: string; filename: string | null; previousSha256: string | null; sha256: string; }
/** One `items[]` record of `nosblox updates --json`, read by `readUpdates`. */
export interface UpdateItem {
    entry: string;
    title: string | null;
    status: UpdateStatus;
    /** The CLI's own sentence for this row. */
    message: string;
    /** An interrupted transaction: the only step is a repair. */
    interrupted: boolean;
    installedVersion: string | null;
    listedVersion: string | null;
    /** Newer upstream releases recorded but not reviewed or pinned. */
    pendingVersions: string[];
    /** Catalog pin changes reported for the candidate, not installed-file changes. */
    changedArtifacts: UpdateArtifactPin[];
    revocationReason: string | null;
    /** An exact installed hash or matched release explicitly named by the native Updates report. */
    revocationScope?: { kind: 'hash'; sha256: string } | { kind: 'release' };
    steps: UpdateStep[];
    /** What is installed is a pinned release set-up (`installed.source` is `pinned-release`). */
    release: boolean;
}
export interface UpdatesReport { catalog: boolean; items: UpdateItem[]; }
export interface ScenarioControl {
    setScenario(scenario: Scenario, review: ReviewState): void;
    /** Mock only: the BO2Rust page's state. */
    setPortScenario?(scenario: PortScenario): void;
    /** Mock only: a signaling state. */
    setSignalScenario?(scenario: SignalScenario): void;
}

// ---- Native ports (docs/design/ports-m4.md, slice 1 and slice 2 "join a friend") ----------
// Mirrors the CLI JSON of the slice 1 and slice 2 contracts. Change both together.
/** One built runtime file, as `port-status` and `prepare` list it. */
export interface PortOutput { path: string; size: number; sha256: string; }
/** `nosblox port-status <id> [--game-dir <p>] --json`. */
export interface PortStatus {
    package: string;
    content: { gameDir: string | null; missing: string[] };
    /**
     * `reports` and `diffs` are keyed by output SHA-256 (verification-and-tips.md 2.5, 2.7);
     * `unavailable` lists outputs with no report and why. The host admits only keys of `outputs`.
     */
    runtime: { rev: string; built: boolean; approved: boolean; outputs: PortOutput[]; reports: ReportMap; diffs: ReportMap; unavailable?: unknown;
        /** HX16: the CLI's plain sentences about the pinned commit's and tag's signatures (facts, not checked against a key). */
        sourceSignature?: unknown };
    /** The imported prepared folder, read from its receipt only (slice 2, JF1). */
    prepared: PortPrepared;
    session: PortSession;
    /** What nosblox checked on this PC (2.4); null until the CLI sends it. */
    evidence: unknown;
}
/** `complete`: the receipt says every product is present; `dropped`: products the folder leaves out on purpose. */
export interface PortPrepared { imported: boolean; complete: boolean; seeded: boolean; digest: string | null; dropped: string[]; }
/** The joiner's outcome so far (JF3). `failure` is `<ID>[:<arg>]`, for example `BAD_CODE:19`. */
export type PortJoinState = { state: 'joining' } | { state: 'admitted' } | { state: 'failed'; failure: string };
/**
 * Where a running lobby host's game window is (`bo2rust-client-control/v1`): its own lobby, a
 * friend's lobby at `server`, or the game's menu. Null until the window first reports it.
 */
export interface PortConnection { state: 'own' | 'remote' | 'menu'; server: string | null; player: number | null; }
/** The local lobby server's roster, published by the session host. */
export interface PortLobby {
    phase: 'lobby' | 'match'; max: number; host: number | null;
    players: { seat: number; name: string }[];
}
/** `kind`: Play (one PC, two windows), hosting for friends, or joining a friend. `address`: the hosted lobby or the joined host. */
export interface PortSession {
    running: boolean; id: string | null;
    hostLost?: boolean;
    kind: 'play' | 'host' | 'join' | null; address: string | null; join: PortJoinState | null;
    connection?: PortConnection | null;
    lobby?: PortLobby | null;
}
/** Folders saved in the desktop's own settings (never in a repository), and where nosblox keeps the imported prepared folder. */
export interface PortFolders { source: string | null; gameDir: string | null; assetsDir: string; }
export type PortFolderKind = 'source' | 'gameDir';
/** `nosblox prepare <id> --source <p> --yes [--approve-native] --json`. */
export interface PortPrepareResult { package: string; rev: string; runtimeDir: string; outputs: PortOutput[]; approved: boolean; }
/** `nosblox launch <id> --yes [--game-dir <p>] --json`. */
export interface PortLaunchResult { package: string; sessionId: string; server: string; clients: number; }
/** `nosblox port-assets <id> --import <folder> --yes --json`. */
export interface PortImportResult { package: string; prepared: PortPrepared; }
/** `nosblox launch <id> --host --lan-address <ip> --yes --json`: the lobby is open at `address`. */
export interface PortHostResult { package: string; sessionId: string; address: string; }
/** `nosblox port-switch <id> --join|--home|--leave --json`: the running window moved (SD13). */
export interface PortSwitchResult { package: string; sessionId: string; op: 'join' | 'home' | 'leave'; state: 'admitted' | 'left'; server: string | null; }
/** A join: the window is in the friend's lobby at `server` (it opened this PC's own lobby first when no game ran). */
export interface PortJoinResult extends PortSwitchResult { inviteId: string; }
/** `nosblox stop <id> --json`. */
export interface PortStopResult { package: string; stopped: boolean; exits: { role: string; code: number | null }[]; }
/** A long port action still running, or the last one's failure, kept while the page is closed. */
export type PortTaskKind = 'building' | 'approving' | 'importing' | 'starting' | 'hosting' | 'joining' | 'switching' | 'stopping' | 'removing';
/** One folder `remove` deleted: `runtime`, `assets`, `saves`, or an earlier leftover. */
export interface PortRemovedFolder { name: string; path: string; files: number; bytes: number; }
/** `nosblox remove <id> --yes [--remove-saves] --json`. */
export interface PortRemoveResult { package: string; removed: PortRemovedFolder[]; kept: string[]; leftovers: string[]; }

// ---- Pinned releases (ports-m4.md, "Amendment: pinned releases", HX11; HX14 window flows) ---
// Mirrors `nosblox release plan|setup|approve|remove --json`, as the desktop host projects it.
export type ReleaseStage = 'obtain' | 'setup' | 'approve' | 'ready' | 'running';
/** One pinned file and how it is obtained: `manual` (the player downloads it) or `direct` (nosblox's HTTPS fetch). */
export interface ReleaseObtain {
    id: string; filename: string; size: number; sha256: string; sourceUrl: string; checkedOn: string;
    acquiredBy: string; acquisition: string; format: string; cached: boolean; steps: string | null;
}
export interface ReleaseUnpack { artifact: string; sha256: string; into: string; unpacked: boolean; files: number | null; bytes: number | null; }
/** A file the player brings; only whether it was checked, never its path. */
export interface ReleaseUserFile { id: string; label: string; argument: string; verified: boolean; problem: string | null; }
/** One unpacked file that needs the player's per-hash approval, with why and what its report found. */
export interface ReleaseApproval {
    name: string; size: number; sha256: string; source: string; format: string;
    reasons: string[]; approved: boolean; capabilities: string[];
    /** Validated original local consent time in Unix seconds; older responses may omit it. */
    approvedAt?: number | null;
}
/** nosblox's own release folder, what `release remove` deletes; `unrecorded` were written there by the program. */
export interface ReleaseRemoval { path: string; files: number; bytes: number; unrecorded: string[]; }
export interface ReleasePlan {
    package: string; version: string; title: string | null; entryKind: string | null; licenceSpdx: string | null; repo: string;
    stage: ReleaseStage;
    obtain: ReleaseObtain[];
    unpack: ReleaseUnpack[];
    run: { exe: string; args: string[]; userFiles: ReleaseUserFile[] };
    /** False until every pinned file is cached: the files to approve are known only from the archives. */
    approvalsKnown: boolean;
    approvals: ReleaseApproval[];
    writes: string[];
    keeps: string[];
    /** The manifest's own disclosure of what the program may download when it runs. Manifest text. */
    runtimeDownloads: { declared: boolean; description: string; sources: string[] };
    /** Files a fresh unpack deletes (written by the program inside a folder unpacked fresh). */
    setupReplaces: string[];
    /** Over the pins, the run target, the runtime-download disclosure and the approval set; null until `approvalsKnown`. */
    digest: string | null;
    remove: { remove: ReleaseRemoval | null; keep: string[] };
}
export interface ReleaseSetupResult { package: string; unpacked: { artifact: string; files: number; bytes: number; reused: boolean }[]; replaced: string[]; plan: ReleasePlan; }
export interface ReleaseApproveResult { package: string; digest: string; approved: number; }
export interface ReleaseRemoveResult { package: string; removed: ReleaseRemoval | null; keep: string[]; leftovers: number; }
/** The setup consent: delete exactly `replaces` (the plan's `setupReplaces` on screen); download only with `approveDownload`. */
export interface ReleaseSetupConfirmation { confirmed: boolean; approveDownload: boolean; replaces: string[]; }
/** The approval consent: exactly the plan with this digest. */
export interface ReleaseApproveConfirmation { confirmed: boolean; expectPlan: string; }
export interface ReleaseApi {
    /** Read-only: `release plan --json`. */
    getReleasePlan(id: string): Promise<ReleasePlan>;
    setupRelease(id: string, confirmation: ReleaseSetupConfirmation): Promise<ReleaseSetupResult>;
    approveRelease(id: string, confirmation: ReleaseApproveConfirmation): Promise<ReleaseApproveResult>;
    removeRelease(id: string, confirmation: ActionConfirmation): Promise<ReleaseRemoveResult>;
}
export interface PortTask { kind: PortTaskKind; running: boolean; error: string | null; done: Promise<void>; }
export interface PortApi {
    getPortStatus(id: string): Promise<PortStatus>;
    verifyBuiltRuntime?(id: string, revision: string): Promise<number>;
    getPortFolders(id: string): Promise<PortFolders>;
    /** Saves an absolute, existing local folder; the host refuses anything else. */
    setPortFolder(id: string, kind: PortFolderKind, path: string, diagOp?: string, verifyRelink?: boolean): Promise<PortFolders>;
    /** Opens the system folder picker (macOS and Windows); null when the player cancels. Saves nothing. */
    pickPortFolder?(id: string, kind: PortFolderKind): Promise<string | null>;
    /**
     * Builds and verifies the pinned runtime from the saved BO2Rust folder.
     */
    preparePort(id: string, options: { confirmed: boolean; approve?: PortOutput[]; diagOp?: string }): Promise<PortPrepareResult>;
    /** Copies a prepared folder (made by BO2Rust's t6-prepare) into nosblox's data folder and verifies it. */
    importPrepared(id: string, path: string, confirmation: ActionConfirmation): Promise<PortImportResult>;
    /** Starts 1 server and 2 game windows; resolves once they are up. */
    launchPort(id: string, confirmation: ActionConfirmation): Promise<PortLaunchResult>;
    /** Hosts a lobby on this PC's home-network address; accepted invites get join details automatically. */
    hostPort(id: string, confirmation: ActionConfirmation): Promise<PortHostResult>;
    /** Native deployment capability only; examples and unsupported builds need not expose it. */
    internetHostAvailable?(): Promise<boolean>;
    /** Host for this accepted invitation. No credentials, addresses or config cross IPC. */
    hostPortInternet?(inviteId: string, confirmed: boolean, secondInviteId?: string): Promise<number | void>;
    /** Join the accepted Internet invite; resolves only after native admission. */
    joinPortInternet?(inviteId: string, confirmed: boolean): Promise<void>;
    /**
     * Joins the host of a joinable BO2Rust invite. The join code never reaches this window. A
     * running game is not closed: its window moves into the friend's lobby and this PC's own
     * lobby stays open; with no game running, this PC's lobby opens first (SD13).
     */
    joinPort(inviteId: string, confirmation: PortJoinConfirmation): Promise<PortJoinResult>;
    /** The running game window back to this PC's own lobby (`home`) or to the game's menu (`leave`). */
    switchPort(id: string, op: 'home' | 'leave', diagOp?: string): Promise<PortSwitchResult>;
    stopPort(id: string, diagOp?: string): Promise<PortStopResult>;
    /**
     * Deletes the built runtime and the prepared folder (ports-m4.md P4.4). Saves stay unless
     * `removeSaves`; session logs and native approvals always stay. Refused while a session runs.
     */
    removePort(id: string, options: { confirmed: boolean; removeSaves: boolean; diagOp?: string }): Promise<PortRemoveResult>;
    /** The running or last finished long action for this port, if any. */
    portTask(id: string): PortTask | null;
    /** Calls `listener` whenever a port action starts; returns the unsubscribe function. */
    onPortTask(listener: (id: string, task: PortTask) => void): () => void;
    /** Forgets a finished action's result once the page has shown it. */
    clearPortTask(id: string): void;
}
/** Mock only: signaling states the Play together and Profile pages show (S7.2a rule 4, S7.2b F3). */
export type SignalScenario = 'normal' | 'clock-behind' | 'relay-auth';
export type PortScenario = 'missing-files' | 'not-built' | 'building' | 'approval' | 'prepared-missing' | 'ready' | 'running' | 'hosting' | 'joining' | 'join-failed' | 'error';

// ---- Nostr identity and friends (docs/design/social-m2.md) ----------------
// Mirrors crates/nosblox-social/src/types.rs (serde camelCase). Change both together.
export type IdentityKind = 'local' | 'read-only' | 'remote';
export interface Identity { kind: IdentityKind; pubkey: string; npub: string; }
export interface RelayEntry { url: string; read: boolean; write: boolean; private?: boolean; plaintextConfirmed?: boolean; }
/** Claimed kind-0 fields only; nip05 is never verified in phase 1. No pictures. */
export interface SocialProfile { name: string | null; displayName: string | null; about: string | null; nip05: string | null; }
/** Per field: omitted = unchanged, '' = remove, text = set. */
export interface ProfileEdit { name?: string; displayName?: string; about?: string; }
/** `followsMe`: this person's follow list follows you back. A friend is a mutual follow (a contact with `followsMe`). */
export interface Contact { pubkey: string; npub: string; petname: string | null; relayHint: string | null; profile: SocialProfile | null; followsMe: boolean; }
export interface SocialSnapshot {
    owner: string;
    ownProfile: SocialProfile | null;
    contacts: Contact[];
    /** People who follow you but whom you don't follow yet ("Add back"). */
    followers: Contact[];
    relays: RelayEntry[];
    /** Unix seconds of the last sync where at least one relay answered. */
    syncedAt: number | null;
    relayListPublished: boolean;
    privateOnly: boolean;
}
export interface RelayFailure { url: string; error: string; }
export interface SyncReport { snapshot: SocialSnapshot; answered: string[]; failed: RelayFailure[]; }
export interface PublishReport { snapshot: SocialSnapshot; acceptedBy: string[]; rejectedBy: RelayFailure[]; }
export interface UnfollowReport extends PublishReport { offlineUndelivered: { pubkey: string; npub: string }[]; }
/** Stable error codes; errors arrive as "CODE: message". */
export type SocialErrorCode =
    | 'IDENTITY_EXISTS' | 'IDENTITY_MISSING' | 'IDENTITY_READ_ONLY' | 'IDENTITY_CORRUPT'
    | 'INVALID_KEY' | 'INVALID_PASSWORD' | 'PROTECT_FAILED' | 'KEYCHAIN_UNAVAILABLE' | 'INVALID_RELAY_URL'
    | 'INVALID_RELAY_LIST' | 'RELAY_UNREACHABLE' | 'FOLLOWS_UNKNOWN' | 'PUBLISH_FAILED'
    | 'SELF_FOLLOW' | 'TOO_MANY_FOLLOWS' | 'PROFILE_INVALID' | 'IO' | 'INTERNAL'
    | 'PRIVATE_RELAY_MENTIONED' | 'SIGNAL_FLOW' | 'SIGNAL_CLOCK_BEHIND' | 'RELAY_AUTH_REQUIRED' | 'RELAY_AUTH_REFUSED' | 'RELAY_RESTRICTED' | 'RELAY_RATE_LIMITED' | 'INSTALL_REQUIRED' | 'SIGNAL_NOT_CONTACT'
    | 'SIGNAL_INVALID' | 'SIGNAL_STATE_CORRUPT' | 'INVALID_ADDRESS' | 'UNUSABLE_ADDRESS'
    | 'PRESENCE_SETTINGS' | 'PRESENCE_DELIVERY'
    | 'INVALID_SIGNER_URI' | 'REMOTE_SIGNER_UNREACHABLE' | 'REMOTE_SIGNER_REJECTED'
    | 'REMOTE_SIGNER_MISMATCH' | 'IDENTITY_REMOTE'
    // A regtest lab build that was started without its own data folder and local relays (desktop backend only).
    | 'LAB_ENV_REQUIRED';
/** The signer asks the player to approve in a browser (NIP-46 auth_url). */
export interface SignerAuthRequest { host: string; url: string; }
export interface SocialApi {
    getPresence(): Promise<PresenceView>;
    /** The one global choice: true hides your status from every friend. */
    setPresence(appearOffline: boolean): Promise<PresenceSetResult>;
    getIdentity(): Promise<Identity | null>;
    createIdentity(): Promise<Identity>;
    /** nsec1… or 64-hex secret. */
    importIdentity(secret: string): Promise<Identity>;
    importEncryptedIdentity(ncryptsec: string, password: string): Promise<Identity>;
    /** Watch-only: npub1…, nprofile1… or 64-hex public key. */
    watchIdentity(publicKey: string): Promise<Identity>;
    /** NIP-49 ncryptsec1… backup; password at least 8 characters. */
    exportIdentityBackup(password: string): Promise<string>;
    removeIdentity(confirmed: boolean): Promise<void>;
    /** Cached state, no network; null when no identity. */
    getSocial(): Promise<SocialSnapshot | null>;
    syncSocial(): Promise<SyncReport>;
    follow(target: string, petname?: string): Promise<PublishReport>;
    unfollow(pubkey: string): Promise<UnfollowReport>;
    updateProfile(edit: ProfileEdit): Promise<PublishReport>;
    setRelays(relays: RelayEntry[]): Promise<PublishReport>;
}

/** Friends see Online or Offline only. `unknown`: no status received yet. */
export type PresenceState = 'online' | 'offline' | 'unknown';
/** Received presence is memory-only. Timestamps are Unix seconds. */
export interface ContactPresence {
    npub: string;
    state: PresenceState;
    packageId: string | null;
    packageTitle: string | null;
    sentAt: number;
    expiresAt: number;
}
/** Friends (mutual follows) see your status automatically unless you appear offline. */
export interface PresenceView {
    appearOffline: boolean;
    /** Friends' received status; still received while you appear offline. */
    contacts: ContactPresence[];
    live: boolean;
    /** Per read relay: whether it carries friends' status and, if not, why (`RELAY_AUTH_REQUIRED: …`, `RELAY_AUTH_REFUSED: …` or a plain reason).
     *  The back end sends it for a local identity. The mock sends it too; PresenceSettings lists the relays that are not live. Optional so a view without it still renders. */
    relays?: { url: string; live: boolean; error: string | null }[];
    settingsError: string | null;
}
export interface PresenceSetResult {
    presence: PresenceView;
    offlineUndelivered: { pubkey: string; npub: string }[];
    statusError: string | null;
}

// Typed desktop invite contract. Public keys are hex with an npub for display.
/** `port-lobby` (M3 D8): the backend keeps its code, protocol, rev and digest; this window sees only where to join. */
export type Join = { kind: 'address'; host: string; port: number } | { kind: 'game-link'; value: string }
    | { kind: 'port-lobby'; host: string; port: number };
export interface SessionDescriptor {
    sessionId: string; packageId: string; packageVersion: string;
    packageSha256?: string; gameVersion?: string; join: Join;
}
export type Compat = { status: 'ready' } | { status: 'installRequired' }
    | { status: 'updateRequired'; installed: string; wanted: string } | { status: 'hashMismatch' };
export type HostedInviteState = 'invited' | 'accepted' | 'sessionSent' | 'declined' | 'revoked' | 'expired';
export interface HostedInvite {
    inviteId: string; invitee: string; inviteeNpub: string; packageId: string;
    packageVersion: string; packageSha256: string | null; createdAt: number; expiresAt: number;
    state: HostedInviteState;
}
export type ReceivedInviteState = { state: 'pending' | 'accepted' | 'declined' | 'revoked' | 'expired' }
    | { state: 'joinable'; descriptor: SessionDescriptor; sessionExpiresAt: number }
    /**
     * SL2: `sessionExpiresAt` is the session's end, as for joinable. Live (joinable again) before it,
     * history after. A joined invite stored by a build before SL2 arrives with 0 (ended).
     */
    | { state: 'joined'; descriptor: SessionDescriptor; sessionExpiresAt: number };
export interface ReceivedInvite {
    inviteId: string; host: string; hostNpub: string; packageId: string; packageVersion: string;
    packageSha256: string | null; note: string | null; expiresAt: number;
    state: ReceivedInviteState; compat: Compat | null;
}
export interface InviteLists { hosted: HostedInvite[]; received: ReceivedInvite[]; }
export interface SignalSendReport {
    messageId: string; recipientNpub: string; acceptedBy: string[]; rejectedBy: RelayFailure[];
    inboxSource: string;
}
export interface SentInvite<T> { invite: T; delivery: SignalSendReport; }
export interface InviteSyncReport extends InviteLists {
    summary: {
        accepted: number; rejected: Record<string, number>; flowApplied: number;
        flowRefused: Record<string, number>; answered: string[]; failed: RelayFailure[];
        relays: { url: string; answered: boolean; complete: boolean; eose: boolean; pages: number; events: number;
            bytes: number; stoppedBy: 'byteBudget' | 'eventCap' | 'stalledPage' | 'windowBoundary' | 'pageFailed' | null;
            error: string | null }[];
        truncated: boolean;
    };
}
export type JoinAddressCheck = { status: 'reachable'; elapsedMs: number } | { status: 'refused' | 'timedOut' }
    | { status: 'failed'; error: string };
export interface InviteApi {
    getInvites(): Promise<InviteLists>;
    /**
     * `manual` (the Sync button) asks the relays now and retries a busy relay for about 10 s.
     * A background poll (the default) asks them only when the live subscription saw a new message,
     * when it is not live, or every 5 minutes (relay budget, 2026-11-30).
     */
    syncInvites(manual?: boolean, diagOp?: string): Promise<InviteSyncReport>;
    /** Only a contact's hex public key and package id are supplied. Rust owns package facts. */
    sendInvite(friend: string, packageId: string, note?: string, diagOp?: string): Promise<SentInvite<HostedInvite>>;
    respondInvite(id: string, accept: boolean, diagOp?: string): Promise<SentInvite<ReceivedInvite>>;
    sendJoinDetails(id: string, join: Join): Promise<SentInvite<HostedInvite>>;
    revokeInvite(id: string, diagOp?: string): Promise<SentInvite<HostedInvite>>;
    /** Local bookkeeping only. Never launches a game. */
    markJoined(id: string): Promise<ReceivedInvite>;
    joinCandidates(port: number): Promise<Extract<Join, { kind: 'address' }>[]>;
    checkJoinAddress(host: string, port: number): Promise<JoinAddressCheck>;
    /**
     * S7.2b F3: after the player fixed a fast PC clock, lower a saved signaling time that is
     * ahead of the clock. Call only after the player confirmed. Received messages stay received.
     */
    resetSignalClockFloor(confirmed: true): Promise<void>;
    /**
     * LX5: calls `listener` when the invite book changed without a window request (join details
     * arrived, or this host sent them); returns the unsubscribe function. Absent in the mock.
     */
    onInvitesChanged?(listener: () => void): () => void;
    /**
     * SL4 rule 2: calls `listener` when the backend's session watcher saw the BO2Rust session start
     * or end, its window move (own lobby, a friend's lobby, the menu) or its lobby open or close
     * (`ports://session-changed`). Port-status reads after it are fresh. Returns the unsubscribe
     * function. Absent where the host sends no events; pages then keep their own timers.
     */
    onSessionChanged?(listener: () => void): () => void;
}
/** NIP-46 remote signer (docs/design/social-m2-signer.md). */
export interface SignerApi {
    /** Connect a signer app with its bunker:// string; resolves after the player approves (up to 60 s). */
    connectRemoteSigner(uri: string): Promise<Identity>;
    /** Approval URLs sent by the connected signer. Resolves to a function that stops listening. */
    onSignerAuthUrl(handler: (request: SignerAuthRequest) => void): Promise<() => void>;
    /** Opens the most recent approval URL in the default browser; the backend refuses any other URL. */
    openSignerAuthUrl(url: string): Promise<void>;
}

// ---- Zap tips (docs/design/verification-and-tips.md 3.9 and 3.10) ----------
// Mirrors the desktop backend's `zap_*` commands (serde camelCase). Change both together.
// The window never holds a key and never supplies a URL, an address or a share.
export type ZapTarget = { kind: 'contact'; pubkey: string } | { kind: 'package'; packageId: string };
/** Public zap, anonymous zap or private tip (3.1). */
export type ZapMode = 'public' | 'anonymous' | 'private';
/** One recipient as `zap_open` returns it. `name`, `address` and `providerDomain` are remote text. */
export interface ZapRecipient {
    pubkey: string; npub: string; name: string; role: string; weight: number;
    /** The Lightning address (`lud16`), or the decoded `lud06` address. */
    address: string;
    providerDomain: string;
}
export interface ZapSession { sessionId: string; recipients: ZapRecipient[]; }
/** Per recipient after the pay-request step, in `zap_open` order. `callbackDomain` is remote text. */
export interface ZapRange { canZap: boolean; minSat: number; maxSat: number; commentMax: number; callbackDomain: string; }
export interface ZapResolved { recipients: ZapRange[]; modes: ZapMode[]; }
export interface ZapReviewInput { sessionId: string; totalSat: number; comment: string; mode: ZapMode; }
export interface ZapShare { recipientIndex: number; amountSat: number; }
export interface ZapReview { shares: ZapShare[]; }
/** Rows of `0` and `1` characters, `size` of them, each `size` long, without a quiet zone. */
export interface QrMatrix { size: number; rows: string[]; }
export interface ZapInvoice {
    zapId: string; amountSat: number;
    /** The invoice the backend checked; for display and copy only. */
    invoice: string;
    /** Null when the invoice does not fit a QR code; copy and the wallet handoff remain. */
    qr: QrMatrix | null;
    /** Unix seconds. */
    expiresAt: number;
    receiptExpected: boolean;
    /** Mock only: example data, not a real invoice. */
    example?: boolean;
}
/**
 * The invoice network of this build, as `zap_network` names it. `regtest` is a lab build: a private
 * Lightning test network on this PC, with coins that have no value. Any other answer is refused.
 */
export type ZapNetwork = 'mainnet' | 'regtest';
/** nosblox never pays and never learns whether the player paid; no state is a payment result (3.7). */
export type ZapReceiptState = 'waiting' | 'receipt-seen' | 'watch-ended' | 'invoice-expired' | 'no-receipt-expected';
/** One invoice that was shown (3.8). No invoice string and no secret. */
export interface ZapHistoryEntry {
    /** Unix seconds. */
    time: number;
    targetKind: 'contact' | 'package';
    /** The recipient's public key, hex. */
    recipient: string;
    amountSat: number; mode: ZapMode; providerDomain: string; paymentHash: string;
    state: ZapReceiptState;
}
export interface TipApi {
    /** Reads the recipients' profiles from the player's relays. Contacts no Lightning provider. */
    open(target: ZapTarget): Promise<ZapSession>;
    /** After Continue only: asks each provider for its pay request. */
    resolve(sessionId: string): Promise<ZapResolved>;
    /** Fixes total, comment and mode; the backend computes every share. No network. */
    review(input: ZapReviewInput): Promise<ZapReview>;
    /** One recipient at a time, in index order: signs the request, gets and checks the invoice. */
    prepare(sessionId: string, recipientIndex: number): Promise<ZapInvoice>;
    /** Hands the backend-held invoice to a wallet app on this PC. Only the id leaves the window. */
    openWallet(zapId: string): Promise<void>;
    status(zapId: string): Promise<ZapReceiptState>;
    /** Ends the session and stops its receipt watches. */
    close(sessionId: string): Promise<void>;
    history(): Promise<ZapHistoryEntry[]>;
    /** The invoice network this build accepts. Fixed when the app is built; contacts nothing. */
    network(): Promise<ZapNetwork>;
}
