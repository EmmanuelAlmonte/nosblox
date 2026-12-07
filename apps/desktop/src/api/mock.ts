import { MockSocialApi } from './mockSocial';
import { identityProfile, inviteCard } from './socialMapping';
import { catalogFixtures, defaultSettings, exampleDiffs, exampleReportFiles, exampleReports, friendFixtures, gameFixtures, portInviteFixtures, skycraftFiles, tipRecipientFixtures, updatesFixture } from './fixtures';
import { readUpdates } from './updates';
import { MockReleases } from './mockRelease';
import { releasePackage } from './release';
import type { PortRemoveResult, ReleaseApproveConfirmation, ReleaseApproveResult, ReleasePlan, ReleaseRemoveResult, ReleaseSetupConfirmation, ReleaseSetupResult } from './types';
import { MockZap } from './mockZap';
import { MockInvites } from './mockInvites';
import type { Compat, InviteLists, Join } from './types';
import type { SignalScenario } from './types';
import type { ActionConfirmation, PortJoinConfirmation, PortFolderKind, PortFolders, PortHostResult, PortImportResult, PortJoinResult, PortLaunchResult, PortOutput, PortPrepareResult, PortScenario, PortStatus, PortStopResult, PortSwitchResult, PortTask } from './types';
import { PORT_ID, PortTasks, afterOpening, emptyPortStatus, examplePortDiffs, examplePortEvidence, examplePortFolders, examplePortReports, exampleGameDir, exampleOutputs, examplePrepared, exampleSource, idleSession } from './ports';
import { joinability, missingGameMessage, primaryAction, routePayment, splitTip, validateSettings, visibilityText } from './policy';
import { ComponentFileError, fileName, plainMessages } from './components';
import type { AppLifecycleHandlers } from './types';
import type { Component, ComponentScan, DeploymentState, FileDropHandlers, FoundComponentFile, InstallPlan, LauncherApi, LauncherPackage, PaymentMethod, PaymentResult, PreparedTip, ProgressStep, ReviewState, ScanOptions, Scenario, ScenarioControl, Settings, TipInput, TipRecipient } from './types';
const copy = <T,>(value: T): T => structuredClone(value);
const terminalInstall: DeploymentState[] = ['fresh', 'restored', 'rolled-back'];
// EXAMPLE DATA: simulated download folders and file names. Mock mode reads, hashes and
// opens nothing; it never starts a browser.
const exampleFiles: Record<string, string> = {
    skse: 'Skyrim Script Extender (SKSE64) Steam 2.3.1.7z',
    'address-library': 'Address Library All in One (1.7.104.0) v13.zip',
};
const exampleFolders = { downloads: 'C:\\Users\\you\\Downloads', vortex: 'C:\\Users\\you\\AppData\\Roaming\\Vortex\\downloads\\skyrimse', mo2: 'C:\\Users\\you\\AppData\\Local\\ModOrganizer\\Skyrim Special Edition\\downloads' };
const exampleWrongFile = { path: `${exampleFolders.downloads}\\skse64_2_00_20_gog.7z`, component: 'skse', code: 'GOG_BUILD', message: 'This is SKSE for the GOG version of Skyrim. nosblox needs the Steam version.' };
/** EXAMPLE DATA: a made-up home-network lobby address. */
const exampleLobby = '192.168.1.20:52144';
export class MockApi extends MockSocialApi implements LauncherApi, ScenarioControl {
    private packages = copy(catalogFixtures);
    private settings = copy(defaultSettings);
    private inviteApi: MockInvites;
    private scenario: Scenario = 'fresh';
    private review: ReviewState = 'normal';
    private tipTarget: string | null = null;
    private prepared: PreparedTip | null = null;
    private spent = 0;
    private generation = 0;
    /** When the player pressed Get for each component (simulated download start). */
    private opened = new Map<string, number>();
    private found = new Map<string, FoundComponentFile>();
    private port: PortStatus = emptyPortStatus();
    private portFolders: PortFolders = copy(examplePortFolders);
    private portScenario: PortScenario = 'missing-files';
    private portTasks = new PortTasks();
    /** EXAMPLE DATA: pinned releases for the item page's release steps (HX14). */
    private releases = new MockReleases();
    /** EXAMPLE DATA: the tip flow of the desktop app, with made-up recipients and codes no wallet can read. */
    readonly zap = new MockZap({
        wait: () => this.wait(), now: () => this.presenceNow(), identity: () => this.getIdentity(),
        contacts: async () => (await this.getSocial())?.contacts ?? [],
        recipients: id => { this.find(id); return this.review === 'empty' ? [] : copy(tipRecipientFixtures(id)); },
    });
    constructor(private latency = 300, options?: { invites?: InviteLists; now?: () => number }) {
        super();
        if (options?.now) this.presenceNow = options.now;
        this.inviteApi = new MockInvites(this, id => this.find(id), options?.now, options?.invites, () => this.portCompat());
    }
    /** The simulated download finishes this long after Get: 3 s at the default latency, at once in tests. */
    private get downloadDelay(): number { return this.latency * 10; }
    private async wait(): Promise<void> { if (this.latency)
        await new Promise(resolve => setTimeout(resolve, this.latency)); }
    private async read(): Promise<void> {
        await this.wait();
        if (this.review === 'error')
            throw new Error('Could not load. Try again.');
        if (this.review === 'loading')
            await new Promise(() => { });
    }
    private find(id: string): LauncherPackage {
        const pkg = this.packages.find(p => p.id === id);
        if (!pkg)
            throw new Error('Package not found. Return to Discover.');
        return pkg;
    }
    setScenario(scenario: Scenario, review: ReviewState): void {
        this.generation++;
        this.scenario = scenario;
        this.review = review;
        this.packages = copy(catalogFixtures);
        this.inviteApi.reset();
        this.setPresenceRelayErrors({});
        this.tipTarget = null;
        this.prepared = null;
        this.zap.reset();
        this.opened.clear();
        this.found.clear();
        const pkg = this.find('skycraft');
        if (!['fresh', 'manual-needed', 'in-place'].includes(scenario))
            pkg.components.forEach(c => { c.verified = true; c.cached = true; });
        if (scenario === 'in-place') {
            const skse = pkg.components.find(c => c.id === 'skse')!;
            skse.verified = true;
            skse.satisfiedInPlace = true;
        }
        pkg.state = ({ installed: 'installed', playing: 'playing', drift: 'drift-blocked', 'game-running': 'playing', recovered: 'recovered', 'install-failed': 'rolled-back' } as Partial<Record<Scenario, DeploymentState>>)[scenario] ?? 'fresh';
        if (scenario === 'game-missing') {
            pkg.gamePresent = false;
            pkg.ownedGameIds = ['minecraft'];
            pkg.missingGameIds = ['skyrim'];
            pkg.readiness = 'Needs Skyrim Special Edition';
        }
        pkg.ready = pkg.components.every(c => c.verified) && pkg.gamePresent;
        this.releases.reset();
        this.setPortScenario('missing-files');
    }
    /** Mock only: a signaling state. `clock-behind` refuses sync and sends until a confirmed reset;
     *  `relay-auth` reports two read relays that do not carry friends' status. */
    setSignalScenario(scenario: SignalScenario): void {
        this.inviteApi.setClockBehind(scenario === 'clock-behind');
        // EXAMPLE DATA: the backend's codes with made-up reasons, on the example relays.
        const [first, second] = defaultSettings.relays;
        this.setPresenceRelayErrors(scenario === 'relay-auth' ? {
            [`wss://${first}`]: 'RELAY_AUTH_REQUIRED: the relay asked for a sign-in; it is not one of your relays, so nosblox did not sign in.',
            [`wss://${second}`]: 'RELAY_AUTH_REFUSED: the relay refused the sign-in.',
        } : {});
    }
    /** Mock only: puts the BO2Rust page in one state. Saved folders follow the state. */
    setPortScenario(scenario: PortScenario): void {
        this.portScenario = scenario;
        this.portTasks.reset();
        const port = emptyPortStatus();
        const folders = copy(examplePortFolders);
        const order: PortScenario[] = ['missing-files', 'not-built', 'building', 'approval', 'prepared-missing', 'ready', 'running', 'hosting', 'joining', 'join-failed', 'error'];
        const step = order.indexOf(scenario);
        if (step >= 1) { port.content = { gameDir: exampleGameDir, missing: [] }; folders.gameDir = exampleGameDir; }
        if (step >= 2) folders.source = exampleSource;
        if (step >= 3) { port.runtime.built = true; port.runtime.outputs = copy(exampleOutputs); port.runtime.reports = examplePortReports(); port.runtime.diffs = examplePortDiffs(); }
        if (step >= 4) port.runtime.approved = true;
        if (step >= 3) port.evidence = examplePortEvidence(port.runtime.approved);
        if (step >= 5) port.prepared = examplePrepared();
        if (scenario === 'running') port.session = { ...idleSession(), running: true, id: 'example-session-1', kind: 'play', address: '127.0.0.1:28960' };
        if (scenario === 'hosting') port.session = { ...idleSession(), running: true, id: 'example-session-2', kind: 'host', address: exampleLobby };
        if (scenario === 'joining') port.session = { ...idleSession(), running: true, id: 'example-session-3', kind: 'join', address: exampleLobby, join: { state: 'joining' } };
        if (scenario === 'join-failed') port.session = { ...idleSession(), id: 'example-session-3', kind: 'join', address: exampleLobby, join: { state: 'failed', failure: 'HOST_UNREACHABLE' } };
        this.port = port;
        this.portFolders = folders;
        if (scenario === 'building') void this.preparePort(PORT_ID, { confirmed: true }).catch(() => undefined);
        // From "ready" on, the invites panel shows a friend's BO2Rust lobby and an accepted BO2Rust invite you sent.
        if (step >= 5) this.inviteApi.addPreview(portInviteFixtures(this.presenceNow()));
    }
    private checkPort(id: string) {
        if (id !== PORT_ID) throw new Error('UNSUPPORTED_PACKAGE: only BO2Rust can be built and run here');
    }
    async getPortStatus(id: string): Promise<PortStatus> {
        await this.read();
        this.checkPort(id);
        return copy(this.port);
    }
    async getPortFolders(id: string): Promise<PortFolders> { await this.read(); this.checkPort(id); return copy(this.portFolders); }
    /** Mock mode reads no folder; it only requires an absolute drive path without "..", like the host's first check. */
    async setPortFolder(id: string, kind: PortFolderKind, path: string, _diagOp?: string): Promise<PortFolders> {
        await this.read();
        this.checkPort(id);
        const folder = typeof path === 'string' ? path.trim() : '';
        if (!/^[a-z]:[\\/]/i.test(folder) || /(^|[\\/])\.\.([\\/]|$)/.test(folder))
            throw new Error('PATH_REQUIRED: use the full path of the folder on this PC, starting with a drive letter such as C:\\');
        if (kind === 'gameDir') {
            this.portFolders.gameDir = folder;
            this.port.content = { gameDir: folder, missing: [] };
        }
        else this.portFolders.source = folder;
        return copy(this.portFolders);
    }
    preparePort(id: string, options: { confirmed: boolean; approve?: PortOutput[]; diagOp?: string }): Promise<PortPrepareResult> {
        const approve = options?.approve;
        return this.portTasks.run(id, approve ? 'approving' : 'building', async () => {
            this.checkPort(id);
            if (!options?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the build first');
            if (!this.portFolders.source) throw new Error('SOURCE_REQUIRED: choose your BO2Rust folder before building');
            const port = this.port;
            // A simulated build: about 6 s at the default latency, at once in tests.
            await new Promise(resolve => setTimeout(resolve, approve ? this.latency : this.latency * 20));
            if (port !== this.port) throw new Error('The review scenario changed. Start this action again.');
            port.runtime.built = true;
            port.runtime.outputs = copy(exampleOutputs);
            port.runtime.reports = examplePortReports();
            port.runtime.diffs = examplePortDiffs();
            port.evidence = examplePortEvidence(port.runtime.approved);
            if (approve) {
                const same = approve.length === port.runtime.outputs.length && approve.every(o => port.runtime.outputs.some(p => p.path === o.path && p.size === o.size && p.sha256 === o.sha256));
                if (!same) throw new Error('APPROVAL_CHANGED: the built files are not the ones you checked. Check the files again before approving');
                port.runtime.approved = true;
                port.evidence = examplePortEvidence(true);
            }
            else if (!port.runtime.approved) {
                throw new Error('NATIVE_APPROVAL_REQUIRED: approve these new files before they can run: release/t6-session.exe, release/t6-client.exe (CLI exit 1)');
            }
            return { package: PORT_ID, rev: port.runtime.rev, runtimeDir: `C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\runtime\\${port.runtime.rev}`, outputs: copy(port.runtime.outputs), approved: port.runtime.approved };
        });
    }
    launchPort(id: string, confirmation: ActionConfirmation): Promise<PortLaunchResult> {
        return this.portTasks.run(id, 'starting', async () => {
            this.checkPort(id);
            if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm Play first');
            await this.wait();
            const port = this.port;
            this.checkPrepared();
            if (this.portScenario === 'error') throw new Error('SERVER_NOT_READY: the server did not say it was ready within 60 seconds. Its log is in the session folder (CLI exit 1)');
            port.session = { ...idleSession(), running: true, id: 'example-session-1', kind: 'play', address: '127.0.0.1:28960' };
            return { package: PORT_ID, sessionId: 'example-session-1', server: '127.0.0.1:28960', clients: 2 };
        });
    }
    /** A BO2Rust invite is joinable when this PC's runtime is approved and its prepared folder is complete. */
    private portCompat(): Compat {
        const port = this.port;
        return port.runtime.approved && port.prepared.complete ? { status: 'ready' } : { status: 'installRequired' };
    }
    private checkPrepared() {
        const port = this.port;
        if (!port.content.gameDir) throw new Error('GAME_MISSING: choose the Black Ops 2 folder first (CLI exit 1)');
        if (!port.runtime.built || !port.runtime.approved) throw new Error('NATIVE_APPROVAL_REQUIRED: build and approve the runtime first (CLI exit 1)');
        if (!port.prepared.imported) throw new Error('PREPARED_MISSING: import a prepared BO2Rust folder first (CLI exit 1)');
        if (!port.prepared.complete) throw new Error('PREPARED_INCOMPLETE: import a complete prepared folder (CLI exit 3)');
        if (port.session.running) throw new Error('SESSION_RUNNING: stop the running BO2Rust session first (CLI exit 1)');
    }
    /** Mock mode reads no folder: an absolute drive path without ".." imports the example receipt. */
    importPrepared(id: string, path: string, confirmation: ActionConfirmation): Promise<PortImportResult> {
        return this.portTasks.run(id, 'importing', async () => {
            this.checkPort(id);
            if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the import first');
            await this.wait();
            const folder = typeof path === 'string' ? path.trim() : '';
            if (!/^[A-Za-z]:\\/.test(folder) || folder.split(/[\\/]/).includes('..')) throw new Error('PATH_INVALID: choose an absolute folder on a drive, such as C:\\BO2Rust-prepared');
            if (this.portScenario === 'error') throw new Error('PREPARED_VERIFY_FAILED: mp_raid/scene.json differs from the receipt (CLI exit 1)');
            this.port.prepared = examplePrepared();
            return { package: PORT_ID, prepared: copy(this.port.prepared) };
        });
    }
    hostPort(id: string, confirmation: ActionConfirmation): Promise<PortHostResult> {
        return this.portTasks.run(id, 'hosting', async () => {
            this.checkPort(id);
            if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm hosting first');
            await this.wait();
            this.checkPrepared();
            this.port.session = { ...idleSession(), running: true, id: 'example-session-2', kind: 'host', address: exampleLobby };
            return { package: PORT_ID, sessionId: 'example-session-2', address: exampleLobby };
        });
    }
    /**
     * Joins a joinable BO2Rust invite from the preview book, as the backend does (SD13): the
     * running lobby's window moves into the friend's lobby; with no game running, the lobby
     * opens first. A Test session cannot move. The invite reads joined at once.
     */
    async joinPort(inviteId: string, confirmation: PortJoinConfirmation): Promise<PortJoinResult> {
        const opening = afterOpening(this.portTasks);
        if (opening) await opening;
        return this.portTasks.run(PORT_ID, 'joining', async () => {
            if (!confirmation?.confirmed) throw new Error('CONFIRMATION_REQUIRED: confirm the join first');
            await this.read();
            const invite = (await this.inviteApi.getInvites()).received.find(entry => entry.inviteId === inviteId);
            // SL2 rule 2: joinable, or a live joined invite (joining again from it).
            const now = Math.floor(Date.now() / 1000);
            const usable = invite && (invite.state.state === 'joinable' || (invite.state.state === 'joined' && now < invite.state.sessionExpiresAt && now < invite.expiresAt));
            if (!invite || !usable || (invite.state.state !== 'joinable' && invite.state.state !== 'joined') || invite.state.descriptor.join.kind !== 'port-lobby')
                throw new Error('SIGNAL_FLOW: this invite cannot be joined');
            if (invite.compat?.status !== 'ready') throw new Error('PREPARED_MISMATCH: this invite needs a matching BO2Rust (CLI exit 1)');
            if (this.port.session.running && this.port.session.kind !== 'host')
                throw new Error('SWITCH_UNSUPPORTED: Session example-session-1 is not a lobby host (CLI exit 1)');
            // Only a new lobby needs the setup checks (they refuse a running session, as Play does).
            if (!this.port.session.running) {
                this.checkPrepared();
                await this.wait();
                this.port.session = { ...idleSession(), running: true, id: 'example-session-2', kind: 'host', address: exampleLobby };
            }
            const join = invite.state.descriptor.join;
            const server = `${join.host}:${join.port}`;
            this.port.session = { ...this.port.session, connection: { state: 'remote', server, player: 2 } };
            await this.inviteApi.markJoined(inviteId).catch(() => undefined);
            this.emitSessionChanged();
            return { package: PORT_ID, sessionId: this.port.session.id ?? 'example-session-2', op: 'join', state: 'admitted', server, inviteId };
        });
    }
    /** The running lobby's window back home or to the menu; its lobby keeps running. */
    switchPort(id: string, op: 'home' | 'leave', _diagOp?: string): Promise<PortSwitchResult> {
        return this.portTasks.run(id, 'switching', async () => {
            this.checkPort(id);
            if (op !== 'home' && op !== 'leave') throw new Error('UNKNOWN_SWITCH: choose home or leave');
            await this.wait();
            const session = this.port.session;
            if (!session.running || session.kind !== 'host') throw new Error('SESSION_NOT_RUNNING: No bo2rust game is running (CLI exit 1)');
            const connection = op === 'home'
                ? { state: 'own' as const, server: session.address, player: 0 }
                : { state: 'menu' as const, server: null, player: null };
            this.port.session = { ...session, connection };
            this.emitSessionChanged();
            return { package: PORT_ID, sessionId: session.id ?? 'example-session-2', op, state: op === 'home' ? 'admitted' : 'left', server: connection.server };
        });
    }
    stopPort(id: string, _diagOp?: string): Promise<PortStopResult> {
        return this.portTasks.run(id, 'stopping', async () => {
            this.checkPort(id);
            await this.wait();
            this.port.session = idleSession();
            return { package: PORT_ID, stopped: true, exits: [{ role: 'server', code: 0 }, { role: 'client', code: 0 }, { role: 'client', code: 0 }] };
        });
    }
    /** SL4 rule 2 listeners: `emitSessionChanged` plays the backend watcher's `ports://session-changed`. */
    private sessionListeners = new Set<() => void>();
    onSessionChanged(listener: () => void): () => void {
        this.sessionListeners.add(listener);
        return () => { this.sessionListeners.delete(listener); };
    }
    /** EXAMPLE DATA: the backend's `ports://session-changed` (the mock's own moves send it too). */
    emitSessionChanged(): void { for (const listener of [...this.sessionListeners]) listener(); }
    /** SL1 listeners. Mock mode has no window to close: `emitAppLifecycle` plays the backend's events. */
    private lifecycle = new Set<AppLifecycleHandlers>();
    onAppLifecycle(handlers: AppLifecycleHandlers): () => void {
        this.lifecycle.add(handlers);
        return () => { this.lifecycle.delete(handlers); };
    }
    /** EXAMPLE DATA: the backend's `lifecycle://stays-open` or `lifecycle://quit-asked`. */
    emitAppLifecycle(event: 'stays-open' | 'quit-asked'): void {
        for (const handlers of [...this.lifecycle]) {
            if (event === 'stays-open') handlers.staysOpen();
            else handlers.quitAsked();
        }
    }
    /** SL1 rule 3: stops a running example session; mock mode never exits. */
    async stopGameAndQuit(diagOp?: string): Promise<void> {
        if (this.port.session.running) await this.stopPort(PORT_ID, diagOp);
    }
    /** Mock mode deletes nothing: the runtime and the prepared folder read as gone; saves are named kept unless chosen. */
    removePort(id: string, options: { confirmed: boolean; removeSaves: boolean; diagOp?: string }): Promise<PortRemoveResult> {
        if (!options?.confirmed) return Promise.reject(new Error('CONFIRMATION_REQUIRED: confirm the removal first.'));
        return this.portTasks.run(id, 'removing', async () => {
            this.checkPort(id);
            await this.wait();
            if (this.port.session.running) throw new Error('SESSION_RUNNING: Stop BO2Rust first. Nothing was removed.');
            const base = 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust';
            const removed = [
                ...(this.port.runtime.built ? [{ name: 'runtime', path: `${base}\\runtime`, files: 214, bytes: 61_204_480 }] : []),
                ...(this.port.prepared.imported ? [{ name: 'assets', path: `${base}\\assets`, files: 1_903, bytes: 2_104_557_312 }] : []),
                ...(options.removeSaves ? [{ name: 'saves', path: `${base}\\saves`, files: 3, bytes: 40_960 }] : []),
            ];
            const rev = this.port.runtime.rev;
            this.port = { ...emptyPortStatus(), content: this.port.content, runtime: { ...emptyPortStatus().runtime, rev } };
            return { package: PORT_ID, removed, kept: [...(options.removeSaves ? [] : [`${base}\\saves`]), `${base}\\sessions`], leftovers: [] };
        });
    }
    async getReleasePlan(id: string): Promise<ReleasePlan> { await this.read(); return this.releases.plan(id); }
    async setupRelease(id: string, confirmation: ReleaseSetupConfirmation): Promise<ReleaseSetupResult> { await this.wait(); return this.releases.setup(id, confirmation); }
    async approveRelease(id: string, confirmation: ReleaseApproveConfirmation): Promise<ReleaseApproveResult> { await this.wait(); return this.releases.approve(id, confirmation); }
    async removeRelease(id: string, confirmation: ActionConfirmation): Promise<ReleaseRemoveResult> { await this.wait(); return this.releases.remove(id, confirmation); }
    portTask(id: string): PortTask | null { return this.portTasks.current(id); }
    onPortTask(listener: (id: string, task: PortTask) => void): () => void { return this.portTasks.onStart(listener); }
    clearPortTask(id: string): void { this.portTasks.clear(id); }
    async getProfile() { await this.read(); return identityProfile(await this.getIdentity(), await this.getSocial()); }
    async listCatalog() { await this.read(); return this.review === 'empty' ? [] : copy(this.packages); }
    async catalogShow(_id: string): Promise<unknown> { return { current_pin: { artifacts: [] }, records_state: { imported: 'none' } }; }
    async getPackage(id: string) { await this.read(); if (this.review === 'empty')
        throw new Error('No package available. Return to Discover.');
        // A pinned release has no catalog card in mock mode: its page is built from its plan, as in the real window.
        if (!this.packages.some(p => p.id === id) && this.releases.has(id)) return releasePackage(this.releases.plan(id));
        return copy(this.find(id)); }
    async detectGames() { await this.read(); return this.review === 'empty' ? [] : copy(gameFixtures.filter(g => this.scenario !== 'game-missing' || g.id !== 'skyrim')); }
    async planInstall(id: string): Promise<InstallPlan> {
        await this.read();
        const pkg = this.find(id);
        this.checkTrust(pkg);
        if (!pkg.gamePresent)
            throw new Error(missingGameMessage(pkg));
        return {
            packageId: id, adds: pkg.kind === 'passthrough' ? (id === 'skycraft' ? copy(skycraftFiles) : ['Package files']) : ['Port runtime and prepared assets in nosblox data'],
            overwrites: [], externalState: pkg.kind === 'passthrough' ? ['%LOCALAPPDATA%\\SkyCraft · worlds, account data and bundled Prism', 'Documents\\My Games\\Skyrim Special Edition · saves, configuration and SKSE logs'] : [pkg.port!.saveLocation],
            firstLaunch: pkg.kind === 'passthrough' ? ['Bundled Prism 11.1.1 asks for Microsoft sign-in.', 'Prism downloads Minecraft, Fabric and Java.'] : ['Prepare owned assets. Start the server role, then the client role.'],
            missing: pkg.components.filter(c => !c.verified).map(c => c.title), trustApprovalRequired: pkg.trust === 'Unverified',
            // EXAMPLE DATA: what the capability reports of the real plan look like.
            ...(id === 'skycraft' ? { reportFiles: copy(exampleReportFiles), capabilityReports: copy(exampleReports), capabilityDiffs: copy(exampleDiffs), evidence: copy(pkg.evidence) } : {}),
        };
    }
    async importManualFile(componentId: string, path: string): Promise<Component> {
        await this.read();
        // Mock mode reads no file; it only requires an absolute Windows-looking path (drive or UNC).
        if (!/^(?:[a-z]:[\\/]|\\\\[^\\/]+\\[^\\/]+\\).+/i.test(typeof path === 'string' ? path.trim() : ''))
            throw new Error('Enter a non-empty absolute Windows file path.');
        const pkg = this.find('skycraft');
        const component = pkg.components.find(c => c.id === componentId);
        if (!component)
            throw new Error('Unknown component. Choose a listed manual file.');
        component.verified = true;
        component.cached = true;
        pkg.ready = pkg.gamePresent && pkg.components.every(c => c.verified);
        return copy(component);
    }
    /**
     * Simulated scan: a component is "downloaded" a few seconds after its Get button, the
     * manual-needed scenario finds Address Library in Vortex and a GOG SKSE in Downloads,
     * and an added folder holds every missing file.
     */
    async scanComponents(options: ScanOptions = {}): Promise<ComponentScan> {
        await this.read();
        const pkg = this.find('skycraft');
        const dir = options.dirs?.find(d => typeof d === 'string' && d.trim());
        for (const c of pkg.components) {
            if (c.verified || this.found.has(c.id)) continue;
            const opened = this.opened.get(c.id);
            const file = exampleFiles[c.id] ?? `${c.id}.7z`;
            if (dir) this.found.set(c.id, { path: `${dir.trim()}\\${file}`, source: 'dir' });
            else if (opened !== undefined && Date.now() - opened >= this.downloadDelay) this.found.set(c.id, { path: `${exampleFolders.downloads}\\${file}`, source: 'downloads' });
            else if (this.scenario === 'manual-needed' && c.id === 'address-library') this.found.set(c.id, { path: `${exampleFolders.vortex}\\${file}`, source: 'vortex' });
        }
        if (options.import) {
            for (const c of pkg.components) {
                if (!c.verified && this.found.has(c.id)) { c.verified = true; c.cached = true; }
            }
            pkg.ready = pkg.gamePresent && pkg.components.every(c => c.verified);
        }
        return copy({
            components: pkg.components.map(c => ({ id: c.id, cached: !!c.cached, satisfiedInPlace: !!c.satisfiedInPlace, found: this.found.get(c.id) ?? null })),
            diagnoses: this.scenario === 'manual-needed' && !pkg.components.find(c => c.id === 'skse')?.verified ? [exampleWrongFile] : [],
            searched: [
                { source: 'downloads' as const, path: exampleFolders.downloads, exists: true },
                { source: 'vortex' as const, path: exampleFolders.vortex, exists: this.scenario === 'manual-needed' },
                { source: 'mo2' as const, path: exampleFolders.mo2, exists: false },
                ...(dir ? [{ source: 'dir' as const, path: dir.trim(), exists: true }] : []),
            ],
        });
    }
    /** Simulated check by file name only: the mock never reads the file. */
    async importComponentFile(path: string, id?: string): Promise<Component> {
        await this.read();
        const file = typeof path === 'string' ? path.trim() : '';
        if (!/^[a-z]:[\\/]./i.test(file))
            throw new ComponentFileError('PATH_REQUIRED', plainMessages.PATH_REQUIRED!);
        const name = fileName(file).toLowerCase();
        if (/\.(crdownload|part|tmp|download|!ut)$/.test(name))
            throw new ComponentFileError('INCOMPLETE_DOWNLOAD', plainMessages.INCOMPLETE_DOWNLOAD!);
        if (!/\.(7z|zip)$/.test(name))
            throw new ComponentFileError('NOT_AN_ARCHIVE', plainMessages.NOT_AN_ARCHIVE!);
        const guess = /skse|script extender/.test(name) ? 'skse' : /address|versionlib/.test(name) ? 'address-library' : undefined;
        if (guess === 'skse' && name.includes('gog'))
            throw new ComponentFileError(exampleWrongFile.code, exampleWrongFile.message);
        const pkg = this.find('skycraft');
        const component = pkg.components.find(c => c.id === (guess ?? id));
        if (!component || (id && guess && id !== guess))
            throw new ComponentFileError('WRONG_FILE', plainMessages.WRONG_FILE!);
        component.verified = true;
        component.cached = true;
        pkg.ready = pkg.gamePresent && pkg.components.every(c => c.verified);
        return copy(component);
    }
    /** Records the simulated download start; no browser is opened in mock mode. */
    async openComponentPage(id: string): Promise<void> {
        await this.read();
        if (!this.find('skycraft').components.some(c => c.id === id))
            throw new Error('Unknown component. Choose a listed manual file.');
        this.opened.set(id, Date.now());
    }
    /** Browser drops give file names only; mock mode turns them into example Downloads paths. */
    async onFileDrop(handlers: FileDropHandlers): Promise<() => void> {
        if (typeof window === 'undefined' || typeof window.addEventListener !== 'function')
            return () => {};
        const over = (event: DragEvent) => { event.preventDefault(); handlers.hover(true); };
        const leave = (event: DragEvent) => { if (!event.relatedTarget) handlers.hover(false); };
        const drop = (event: DragEvent) => {
            event.preventDefault();
            handlers.hover(false);
            const names = Array.from(event.dataTransfer?.files ?? []).map(f => f.name).filter(Boolean);
            if (names.length) handlers.drop(names.map(n => `${exampleFolders.downloads}\\${n}`));
        };
        window.addEventListener('dragover', over);
        window.addEventListener('dragleave', leave);
        window.addEventListener('drop', drop);
        return () => { window.removeEventListener('dragover', over); window.removeEventListener('dragleave', leave); window.removeEventListener('drop', drop); };
    }
    private checkTrust(pkg: LauncherPackage) {
        if (pkg.trust === 'Blocked')
            throw new Error('This release is blocked. Choose another release.');
        if (this.settings.trustPolicy === 'reviewed-only' && pkg.trust !== 'Reviewed')
            throw new Error('Your trust policy allows Reviewed releases only. Choose a reviewed release or change the policy in Settings.');
    }
    private guardGeneration(generation: number) { if (generation !== this.generation)
        throw new Error('The review scenario changed. Start this action again.'); }
    private async *steps(pkg: LauncherPackage, steps: ProgressStep[], generation: number): AsyncIterable<ProgressStep> {
        for (const step of steps) {
            await this.wait();
            this.guardGeneration(generation);
            pkg.state = step.state;
            yield copy(step);
        }
    }
    async *install(id: string): AsyncIterable<ProgressStep> {
        const pkg = this.find(id);
        const generation = this.generation;
        this.checkTrust(pkg);
        if (!terminalInstall.includes(pkg.state))
            throw new Error('This package is already installed or busy. Wait for the current action.');
        if (!pkg.gamePresent)
            throw new Error(missingGameMessage(pkg));
        if (pkg.components.some(c => !c.verified))
            throw new Error('Manual files still needed. Choose both Nexus files in What you need.');
        pkg.state = 'checking';
        const steps: ProgressStep[] = [
            { state: 'checking', message: 'Checking', percent: 15 },
            { state: 'backing-up', message: 'Backing up', percent: 35 },
            { state: 'installing', message: pkg.kind === 'passthrough' ? 'Installing 5 SkyCraft files · manual components staged separately' : 'Preparing port runtime and assets', percent: 70 },
        ];
        yield* this.steps(pkg, steps, generation);
        if (this.scenario === 'install-failed' && id === 'skycraft') {
            yield* this.steps(pkg, [{ state: 'rolling-back', message: 'Install failed. Putting every file back.', percent: 80 }, { state: 'rolled-back', message: 'Install failed and was rolled back. Original files restored. Try again.', percent: 0 }], generation);
            return;
        }
        pkg.trustApprovalPending = false;
        yield* this.steps(pkg, [{ state: 'verifying', message: 'Verifying', percent: 88 }, { state: 'installed', message: 'Installed. Every change is recorded.', percent: 100 }], generation);
    }
    async *launch(id: string): AsyncIterable<ProgressStep> {
        const pkg = this.find(id);
        this.checkTrust(pkg);
        const generation = this.generation;
        if (pkg.state === 'drift-blocked')
            throw new Error('Version mismatch: Skyrim updated after install. Uninstall to restore, then resolve components for the new game version before reinstalling.');
        if (!pkg.gamePresent)
            throw new Error(missingGameMessage(pkg));
        if (!['installed', 'recovered'].includes(pkg.state))
            throw new Error('The package is not ready to launch. Install it first or wait for the current session.');
        if (primaryAction(pkg).kind !== 'play')
            throw new Error('Setup still needed. Verify components and approve this release before launching.');
        pkg.state = 'starting';
        yield* this.steps(pkg, [{ state: 'starting', message: 'Starting game', percent: 100 }, { state: 'playing', message: 'Playing', percent: 100 }], generation);
    }
    async *uninstall(id: string, options = { removeExternalState: false }): AsyncIterable<ProgressStep> {
        const pkg = this.find(id);
        const generation = this.generation;
        if (['playing', 'starting'].includes(pkg.state))
            throw new Error('The game is still running. Close the game, then uninstall.');
        if (!['installed', 'drift-blocked', 'recovered'].includes(pkg.state))
            throw new Error('There is no completed install to restore. Wait for the current action.');
        pkg.state = 'restoring';
        yield* this.steps(pkg, [{ state: 'restoring', message: pkg.kind === 'port' ? 'Removing the port runtime. Original game content stays in place.' : 'Restoring every original file', percent: 50 }, { state: 'restored', message: options.removeExternalState ? 'Uninstalled. AppData state removed by your choice.' : 'Uninstalled. Worlds, accounts and saves kept.', percent: 100 }], generation);
    }
    private packageJoinability(id: string) {
        return joinability(this.find(id).games, gameFixtures.filter(g => this.scenario !== 'game-missing' || g.id !== 'skyrim').map(g => g.id));
    }
    /** HX14, read-only: the example rows go through the same reader as the CLI's JSON. */
    async getUpdates() { await this.read(); return readUpdates(this.review === 'empty' ? { schema: 'nosblox-updates/v1', catalog: true, items: [] } : updatesFixture()); }
    async listFriends() { await this.read(); return this.review === 'empty' ? [] : copy(friendFixtures.map(friend => ({ ...friend, ...(friend.packageId ? { joinability: this.packageJoinability(friend.packageId) } : {}) }))); }
    async getInvites() { await this.read(); const book = await this.inviteApi.getInvites(); return this.review === 'empty' ? { hosted: [], received: [] } : book; }
    async syncInvites() { await this.read(); return this.inviteApi.syncInvites(); }
    // `diagOp` is accepted like the desktop's; mock mode writes no diagnostics.
    async sendInvite(friend: string, packageId: string, note?: string, _diagOp?: string) { await this.read(); return this.inviteApi.sendInvite(friend, packageId, note); }
    async respondInvite(id: string, accept: boolean, _diagOp?: string) { await this.read(); return this.inviteApi.respondInvite(id, accept); }
    async sendJoinDetails(id: string, join: Join) { await this.read(); return this.inviteApi.sendJoinDetails(id, join); }
    async revokeInvite(id: string, _diagOp?: string) { await this.read(); return this.inviteApi.revokeInvite(id); }
    async markJoined(id: string) { await this.read(); return this.inviteApi.markJoined(id); }
    async resetSignalClockFloor(confirmed: true) { await this.wait(); return this.inviteApi.resetSignalClockFloor(confirmed); }
    async joinCandidates(port: number) { await this.read(); return this.inviteApi.joinCandidates(port); }
    async checkJoinAddress(host: string, port: number) { await this.read(); return this.inviteApi.checkJoinAddress(host, port); }
    override async removeIdentity(confirmed: boolean) { await super.removeIdentity(confirmed); this.inviteApi.clear(); }
    async listInvites() {
        if (!await this.getIdentity()) return [];
        const book = await this.getInvites(); const social = await this.getSocial();
        return book.received.filter(entry => entry.state.state === 'pending').map(entry => inviteCard(entry, this.find(entry.packageId), this.packageJoinability(entry.packageId), social?.contacts.find(contact => contact.pubkey === entry.host)));
    }
    async resolveTipRecipients(id: string): Promise<TipRecipient[]> { await this.read(); this.prepared = null; this.tipTarget = id; this.find(id); return this.review === 'empty' ? [] : copy(tipRecipientFixtures(id)); }
    async prepareTip(input: TipInput): Promise<PreparedTip> {
        await this.read();
        this.prepared = null;
        if (!this.tipTarget)
            throw new Error('Choose a package before preparing a tip.');
        if (input.comment.length > 280)
            throw new Error('Keep the comment to 280 characters.');
        const recipients = splitTip(input.amount, tipRecipientFixtures(this.find(this.tipTarget).id));
        if (recipients.some(r => r.amount < 1))
            throw new Error('The amount is too small for this split. Increase it so each recipient gets at least 1 sat.');
        this.prepared = { ...input, packageId: this.tipTarget, recipients, visibilityText: visibilityText(input.visibility, { recipients: recipients.map(r => r.name).join(' and '), amount: input.amount, package: this.find(this.tipTarget).title }) };
        return copy(this.prepared);
    }
    async payTip(method: PaymentMethod): Promise<PaymentResult> {
        // Consume synchronously: concurrent clicks cannot pay the same preparation twice.
        const tip = this.prepared;
        this.prepared = null;
        if (!tip)
            throw new Error('Review and confirm the recipients and amount before paying.');
        const route = routePayment(method, tip.amount, this.settings);
        if (route.method !== method)
            throw new Error('A routing rule changed the method. Review the phone method and confirm again.');
        if (method === 'nwc') {
            if (!this.settings.nwcConnected)
                throw new Error('The tip wallet is disconnected. Choose a phone method.');
            if (tip.amount > this.settings.perZapCap || this.spent + tip.amount > this.settings.perDayCap)
                throw new Error('This tip exceeds the local wallet cap. Choose a phone method or lower the amount.');
            this.spent += tip.amount;
        }
        await this.read();
        switch (method) {
            case 'qr': return { kind: 'qr', invoices: tip.recipients.map((r, i) => ({ recipient: r.name, amount: r.amount, exampleCode: `EXAMPLE-NOT-AN-INVOICE-${i + 1}-${r.amount}` })) };
            case 'phone': return { kind: 'phone', message: 'Invoices sent to your phone. Pay each recipient there.' };
            case 'nwc': return { kind: 'nwc', message: 'Paid. Payment proof checked.' };
            case 'handoff': return { kind: 'handoff', message: 'Invoice ready for lightning: / copy.', exampleCode: 'EXAMPLE-NOT-AN-INVOICE' };
        }
    }
    async getSettings() { await this.read(); return copy(this.settings); }
    async saveSettings(settings: Settings) { await this.read(); validateSettings(settings); this.settings = copy(settings); return copy(this.settings); }
}
