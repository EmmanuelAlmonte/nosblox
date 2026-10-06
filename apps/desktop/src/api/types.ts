export type PackageKind = 'passthrough' | 'port';
export type Trust = 'Blocked' | 'Unverified' | 'Scanned' | 'Source-matched' | 'Reviewed';
export type DeploymentState = 'fresh' | 'checking' | 'backing-up' | 'installing' | 'verifying' | 'installed' | 'starting' | 'playing' | 'rolling-back' | 'rolled-back' | 'drift-blocked' | 'restoring' | 'restored' | 'recovered';
export type Scenario = 'fresh' | 'manual-needed' | 'installed' | 'playing' | 'drift' | 'game-missing' | 'install-failed' | 'game-running' | 'recovered';
export type ReviewState = 'normal' | 'loading' | 'empty' | 'error';
export type PaymentMethod = 'qr' | 'phone' | 'nwc' | 'handoff';
export type Visibility = 'public' | 'anonymous' | 'private';
export interface Component {
    id: string;
    title: string;
    instructions: string;
    verified: boolean;
}
export interface TipRecipient {
    name: string;
    npub: string;
    providerDomain: string;
    weight: number;
    role: string;
}
export interface LauncherPackage {
    id: string;
    title: string;
    kind: PackageKind;
    creator: string;
    version: string;
    licence: string;
    sha256: string | null;
    description: string;
    games: string[];
    readiness: string;
    ready: boolean;
    gamePresent: boolean;
    multiplayer: boolean;
    trust: Trust;
    example: boolean;
    local: boolean;
    state: DeploymentState;
    components: Component[];
    runtimeDownloads: boolean;
    recipients: TipRecipient[];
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
}
export interface InstallPlan {
    packageId: string;
    adds: string[];
    overwrites: string[];
    externalState: string[];
    firstLaunch: string[];
    missing: string[];
    trustApprovalRequired: boolean;
}
export interface ProgressStep {
    state: DeploymentState;
    message: string;
    percent: number;
}
export interface Friend {
    id: string;
    name: string;
    npub: string;
    presence: 'playing' | 'online' | 'offline';
    activity: string;
    packageId?: string;
}
export interface Invite {
    id: string;
    friend: Friend;
    packageId: string;
    packageTitle: string;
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
export interface LauncherApi {
    listCatalog(): Promise<LauncherPackage[]>;
    getPackage(id: string): Promise<LauncherPackage>;
    detectGames(): Promise<Game[]>;
    planInstall(id: string): Promise<InstallPlan>;
    importManualFile(componentId: string): Promise<Component>;
    install(id: string): AsyncIterable<ProgressStep>;
    launch(id: string): AsyncIterable<ProgressStep>;
    uninstall(id: string, options?: {
        removeExternalState: boolean;
    }): AsyncIterable<ProgressStep>;
    listFriends(): Promise<Friend[]>;
    listInvites(): Promise<Invite[]>;
    sendInvite(friend: string, id: string): Promise<string>;
    respondInvite(id: string, accept: boolean): Promise<string | null>;
    resolveTipRecipients(id: string): Promise<TipRecipient[]>;
    prepareTip(input: TipInput): Promise<PreparedTip>;
    payTip(method: PaymentMethod): Promise<PaymentResult>;
    getSettings(): Promise<Settings>;
    saveSettings(settings: Settings): Promise<Settings>;
}
export interface ScenarioControl {
    setScenario(scenario: Scenario, review: ReviewState): void;
}
