// The generic item page, the setup stepper and the one consent screen (hub redesign HX5, D10).
// Every guard of the old plan, launch and uninstall dialogs is checked on the new UI: the consent
// click sends the plan digest and the per-hash approval in one install call, a blocked package
// reaches neither Install nor Play but can be removed, an unchanged approved hash launches with no
// dialog through the launch call, a changed hash goes to consent, and the external-state opt-in
// starts off. No file is read and nothing is installed: MockApi and spies only.
import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pendingDiag, resetDiag } from '../src/diag';
import { PackageScreen, itemPrimary } from '../src/screens/PackageScreen';
import { focusPackagePlay } from '../src/playShortcut';
import { ConsentScreen } from '../src/components/setup/ConsentScreen';
import { ComponentSetupExtras } from '../src/components/ComponentSetup';
import { SetupStepper, currentStep } from '../src/components/setup/SetupStepper';
import { canDownloadFirst, consentView, installConfirmation } from '../src/components/setup/consent';
import { installSteps } from '../src/components/setup/steps';
import { consentTexts, itemTexts, stepTexts } from '../src/components/setup/setupTexts';
import { packageExtraTexts } from '../src/components/setup/packageConfig';
import { FolderField, PortFailureNotice, PortSection } from '../src/components/PortSetup';
import { Dialog } from '../src/components/shared';
import { checkStrings, deriveCheckFacts } from '../src/components/checks/checkFacts';
import { MockApi } from '../src/api/mock';
import { PORT_ID } from '../src/api/ports';
import { DEV_MODE_KEY } from '../src/devMode';
import { catalogFixtures } from '../src/api/fixtures';
import type { DownloadResult, InstallPlan, LauncherPackage } from '../src/api/types';
import packageScreenSource from '../src/screens/PackageScreen.tsx?raw';
import consentSource from '../src/components/setup/ConsentScreen.tsx?raw';

const approvalsDigest = '9'.repeat(64);

const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
const mode = vi.hoisted(() => ({ mock: false }));
vi.mock('../src/features', () => ({ get mockMode() { return mode.mock; },
    features: { invites: true, social: false, tips: false, zapTips: true, create: false, friends: true, identity: true, settings: true, exampleCatalog: false } }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.states[index], (value: T | ((old: T) => T)) => { hooks.states[index] = typeof value === 'function' ? (value as (old: T) => T)(hooks.states[index] as T) : value; }];
        },
        useEffect: (effect: () => void | (() => void), dependencies?: readonly unknown[]) => {
            if (!hooks.enabled) return;
            const index = hooks.effectCursor++;
            const previous = hooks.dependencies[index];
            if (previous && dependencies && previous.length === dependencies.length && dependencies.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.dependencies[index] = dependencies;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
        useRef: <T,>(value: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = { current: value };
            return hooks.states[index];
        },
        useId: () => 'item-page-id',
    };
});
type Element = ReactElement<Record<string, unknown>>;
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return text(node.props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const settle = async () => { for (let i = 0; i < 80; i++) await Promise.resolve(); };
function mount(component: () => React.ReactElement) {
    const render = () => {
        hooks.cursor = 0; hooks.effectCursor = 0; hooks.enabled = true;
        const root = component(); const tree = (root.type as (props: unknown) => React.ReactElement)(root.props);
        hooks.enabled = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
    };
    let tree = render();
    const buttons = (name: string) => elements(tree).filter(el => el.type === 'button' && text(el) === name);
    return {
        render: () => { tree = render(); return tree; }, tree: () => tree, buttons,
        button: (name: string) => buttons(name)[0],
        click: (name: string) => { expect(buttons(name)[0], name).toBeDefined(); (buttons(name)[0]!.props.onClick as () => void)(); },
        find: <P,>(type: unknown) => elements(tree).find(el => el.type === type)?.props as P | undefined,
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
function reset() { mounted?.unmount(); mounted = undefined; hooks.states = []; hooks.dependencies = []; hooks.cleanups = []; hooks.effects = []; hooks.enabled = false; }
beforeEach(() => { reset(); mode.mock = false; });
afterEach(() => { reset(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

const sha = (pair: string) => pair.repeat(32);
const A = sha('a1'); const B = sha('b2'); const C = sha('c3'); const digest = sha('d4');
const report = (sha256: string) => ({ schema_version: 1, analyzer: 1, sha256, size: 4096, format: 'pe', analysis: 'full', reason: null,
    pe: { machine: 'x64', kind: 'dll', imported_dlls: 2, imported_functions: 9 }, capabilities: [{ id: 'network', count: 9, evidence: ['winhttp.dll!WinHttpOpen'] }], notes: [], members: null });
const native = [{ name: 'Data/SKSE/Plugins/SkyCraft.dll', size: 4036608, sha256: A, source: 'SkyCraft-0.1.2.zip' }, { name: 'skse64_loader.exe', size: 300000, sha256: B, source: 'SKSE' }];
const download = { filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'https://github.com/chasmlol/SkyCraft/releases', sha256: C };
/** A complete real plan: a download, two native files with reports, and a digest. */
const realPlan = (over: Partial<InstallPlan> = {}): InstallPlan => ({ packageId: 'skycraft', adds: ['Data/SKSE/Plugins/SkyCraft.dll'], overwrites: ['Data/existing.ini'], externalState: ['%LOCALAPPDATA%\\SkyCraft'],
    firstLaunch: ['Prism may ask for sign-in.'], missing: [], trustApprovalRequired: true, digest, approvalsDigest, gameRoot: 'C:\\Fixture', downloadApprovalRequired: true, downloads: [download],
    nativeApprovals: native, capabilityReports: { [A]: report(A), [B]: report(B) }, ...over });

async function screen(over: Partial<LauncherPackage> = {}, options: { autoPlay?: boolean; id?: string; api?: MockApi } = {}) {
    const api = options.api ?? new MockApi(0);
    const id = options.id ?? 'skycraft';
    // The mock's own state matches the package shown, so its streams accept the action.
    if (!options.api && over.state === 'installed') api.setScenario('installed', 'normal');
    const pkg = await api.getPackage(id);
    vi.spyOn(api, 'getPackage').mockResolvedValue({ ...pkg, ...over });
    const spies = {
        launch: vi.spyOn(api, 'launch'), install: vi.spyOn(api, 'install'), uninstall: vi.spyOn(api, 'uninstall'), plan: vi.spyOn(api, 'planInstall'),
        scan: vi.spyOn(api, 'scanComponents'), host: vi.spyOn(api, 'hostPort'), prepare: vi.spyOn(api, 'preparePort'),
    };
    mounted = mount(() => React.createElement(PackageScreen, { api, id, revision: 0, autoPlay: options.autoPlay ?? false, back: vi.fn(), invite: vi.fn(), tip: vi.fn(), refresh: vi.fn(), notify: vi.fn() }));
    await settle(); mounted.render(); await settle(); mounted.render();
    return { api, ...spies };
}
const installedApproved: Partial<LauncherPackage> = { state: 'installed', trustApprovalPending: false, launchCommand: 'C:\\Fixture\\skse64_loader.exe' };
const dialogs = () => elements(mounted!.tree()).filter(el => el.type === Dialog);

describe('item page: opening it starts nothing', () => {
    it.each([true, false])('hands off setup focus and restores it to an available trigger (%s)', async enabled => {
        const { install } = await screen({ ...installedApproved, trustApprovalPending: true });
        const focusBack = vi.fn();
        const focusTrigger = vi.fn();
        const backRef = mounted!.button(itemTexts.back('Discover'))!.props.ref as { current: unknown } | undefined;
        const triggerRef = mounted!.button('Set up')!.props.ref as { current: unknown } | undefined;
        if (backRef) backRef.current = { focus: focusBack };
        expect(focusBack).not.toHaveBeenCalled();
        mounted!.click('Set up'); mounted!.render();
        expect(focusBack).toHaveBeenCalledTimes(1);
        await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(focusBack).toHaveBeenCalledTimes(1);
        const review = mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        expect(review).toBeDefined();
        if (triggerRef) {
            const ownerDocument = { activeElement: null as unknown, defaultView: { getComputedStyle: () => ({ visibility: 'visible' }) } };
            const trigger = {
                focus: () => { focusTrigger(); ownerDocument.activeElement = trigger; },
                disabled: !enabled, isConnected: true, closest: () => null,
                getClientRects: () => [{}], ownerDocument,
            };
            triggerRef.current = trigger; // Reattached before the post-commit effect.
        }
        review.onNotNow(); mounted!.render();
        expect(focusTrigger).toHaveBeenCalledTimes(enabled ? 1 : 0);
        expect(focusBack).toHaveBeenCalledTimes(enabled ? 1 : 2);
        expect(install).not.toHaveBeenCalled();
    });
    it('reads no plan, scans no folder and launches nothing on open', async () => {
        const { plan, scan, launch, install } = await screen();
        for (const spy of [plan, scan, launch, install]) expect(spy).not.toHaveBeenCalled();
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain('What nosblox checked');
        expect(html).toContain('You’ll need');
        expect(html).toContain('Mod · for Skyrim Special Edition + Minecraft · Windows');
    });
    it('has exactly one primary button', async () => {
        await screen();
        expect(renderToStaticMarkup(mounted!.tree()).match(/class="btn btn-play/g)).toHaveLength(1);
    });
    it('resumes at the unfinished files step using previously cached component evidence', async () => {
        const api = new MockApi(0);
        const pkg = await api.getPackage('skycraft');
        const components = pkg.components.map((component, index) => ({ ...component, verified: index === 0, cached: index === 0 }));
        const { plan, install, launch } = await screen({ state: 'fresh', gamePresent: true, components }, { api });
        mounted!.click(itemTexts.primary.resumeSetup); mounted!.render();
        expect(mounted!.find<{ current: string }>(SetupStepper)!.current).toBe('files');
        expect(plan).not.toHaveBeenCalled();
        expect(install).not.toHaveBeenCalled();
        expect(launch).not.toHaveBeenCalled();
    });
    it('keeps the exact manually verified component visible when Files advances to Review', async () => {
        const api = new MockApi(0);
        const pkg = await api.getPackage('skycraft');
        const target = pkg.components.at(-1)!;
        const components = pkg.components.map(component => ({ ...component, verified: component.id !== target.id, cached: component.id !== target.id }));
        vi.spyOn(api, 'scanComponents').mockResolvedValue({ components: [], diagnoses: [], searched: [] });
        vi.spyOn(api, 'planInstall').mockResolvedValue(realPlan());
        const imported = vi.spyOn(api, 'importComponentFile').mockResolvedValue({ ...target, verified: true, cached: true });
        const { install } = await screen({ state: 'fresh', gamePresent: true, components }, { api });
        mounted!.click(itemTexts.primary.resumeSetup); mounted!.render();
        const files = () => mounted!.find<Parameters<typeof ComponentSetupExtras>[0]>(ComponentSetupExtras)!.setup;
        const localPath = 'C:\\Fixture\\selected-archive.7z';
        files().setManualPath(localPath); mounted!.render();
        await files().checkManual(); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(mounted!.find<{ current: string }>(SetupStepper)?.current).toBe('review');
        expect(text(mounted!.tree())).toContain(`Archive verified for ${target.name ?? target.title}.`);
        expect(text(mounted!.tree())).not.toContain(localPath);
        expect(imported).toHaveBeenCalledExactlyOnceWith(localPath);
        expect(install).not.toHaveBeenCalled();
    });
    it('resumes with a new plan and ignores the older request from a closed review', async () => {
        const api = new MockApi(0);
        const pkg = await api.getPackage('skycraft');
        const components = pkg.components.map(component => ({ ...component, verified: true, cached: true }));
        let finishOld!: (plan: InstallPlan) => void;
        const fresh = realPlan({ digest: '2'.repeat(64) });
        const read = vi.spyOn(api, 'planInstall').mockReturnValueOnce(new Promise(resolve => { finishOld = resolve; })).mockResolvedValueOnce(fresh);
        const { install } = await screen({ state: 'fresh', gamePresent: true, components }, { api });
        mounted!.click(itemTexts.primary.resumeSetup); mounted!.render();
        expect(read).toHaveBeenCalledTimes(1);
        mounted!.click(stepTexts.back(pkg.title)); mounted!.render();
        mounted!.click(itemTexts.primary.resumeSetup); mounted!.render(); await settle(); mounted!.render();
        expect(read).toHaveBeenCalledTimes(2);
        expect(mounted!.find<{ plan: InstallPlan }>(ConsentScreen)?.plan.digest).toBe(fresh.digest);
        finishOld(realPlan()); await settle(); mounted!.render();
        expect(mounted!.find<{ plan: InstallPlan }>(ConsentScreen)?.plan.digest).toBe(fresh.digest);
        expect(install).not.toHaveBeenCalled();
    });
    it.each(['failed', 'finished', 'failed in current review'])('keeps download feedback tied to its reviewed plan (%s)', async outcome => {
        let finish!: (result: DownloadResult) => void;
        let fail!: (error: Error) => void;
        const downloadFirst = vi.fn(() => new Promise<DownloadResult>((resolve, reject) => { finish = resolve; fail = reject; }));
        const api = Object.assign(new MockApi(0), { downloadFirst });
        const pkg = await api.getPackage('skycraft');
        const components = pkg.components.map(component => ({ ...component, verified: true, cached: true }));
        const old = realPlan({ capabilityReports: {} });
        const fresh = realPlan({ digest: '2'.repeat(64), downloadApprovalRequired: false });
        const read = vi.spyOn(api, 'planInstall').mockResolvedValueOnce(old).mockResolvedValueOnce(fresh).mockResolvedValue(old);
        const { install } = await screen({ state: 'fresh', gamePresent: true, components }, { api });
        const consent = () => mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        mounted!.click(itemTexts.primary.resumeSetup); await settle(); mounted!.render(); await settle(); mounted!.render();
        consent().download!.start();
        expect(downloadFirst).toHaveBeenCalledExactlyOnceWith('skycraft', { confirmed: true, expectPlan: old.digest, approveDownload: true });

        if (outcome === 'failed in current review') {
            fail(new Error('PLAN_CHANGED: refresh the downloads'));
            await settle(); mounted!.render();
            expect(consent().plan.digest).toBe(old.digest);
            expect(consent().download).toMatchObject({ busy: false, error: 'PLAN_CHANGED: refresh the downloads' });
            expect(read).toHaveBeenCalledOnce();
            expect(install).not.toHaveBeenCalled();
            return;
        }

        mounted!.render(); mounted!.click(stepTexts.back(pkg.title)); mounted!.render();
        mounted!.click(itemTexts.primary.resumeSetup); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(consent().plan.digest).toBe(fresh.digest);
        if (outcome === 'finished') finish({ package: 'skycraft', state: 'cached', cached: [] });
        else fail(new Error('PLAN_CHANGED: an earlier download was refused'));
        await settle(); mounted!.render();
        expect(consent().plan.digest).toBe(fresh.digest);
        expect(consent().download).toMatchObject({ busy: false, error: '' });
        expect(read).toHaveBeenCalledTimes(2);
        expect(install).not.toHaveBeenCalled();
    });
});

describe('Play (D10): an unchanged approved hash launches with one click, through the launch call', () => {
    it.each(['before', 'after'])('ignores a delayed Home Play check that resolves %s a newer explicit launch failure', async order => {
        const api = new MockApi(0);
        api.setScenario('installed', 'normal');
        const ready = { ...await api.getPackage('skycraft'), ...installedApproved };
        let fresh!: (value: LauncherPackage) => void;
        const heldFresh = new Promise<LauncherPackage>(resolve => { fresh = resolve; });
        const read = vi.spyOn(api, 'getPackage').mockResolvedValue(ready)
            .mockResolvedValueOnce(ready).mockReturnValueOnce(heldFresh);
        let fail!: () => void;
        const heldRun = new Promise<void>(resolve => { fail = resolve; });
        const launch = vi.spyOn(api, 'launch').mockImplementationOnce(async function* () {
            yield { state: 'starting', message: 'Command started', percent: 0, launchCommandStarted: true };
            await heldRun;
            throw new Error('LAUNCH_FAILED: fixture failure');
        }).mockImplementation(async function* () {
            yield { state: 'installed', message: 'Session ended', percent: 100 };
        });
        mounted = mount(() => React.createElement(PackageScreen, {
            api, id: 'skycraft', revision: 0, autoPlay: true, back: vi.fn(), invite: vi.fn(), tip: vi.fn(), refresh: vi.fn(), notify: vi.fn(),
        }));
        await settle(); mounted.render(); await settle(); mounted.render();
        expect(read).toHaveBeenCalledTimes(2);
        const obsoleteClick = mounted.button('Play')!.props.onClick as () => void;
        mounted.click('Play');
        if (order === 'before') { fresh(ready); await settle(); mounted.render(); }
        expect(launch).toHaveBeenCalledTimes(1);
        if (order === 'before') { obsoleteClick(); expect(launch).toHaveBeenCalledTimes(1); }
        fail(); await settle(); mounted.render();
        if (order === 'after') { fresh(ready); await settle(); mounted.render(); }
        expect(launch).toHaveBeenCalledExactlyOnceWith('skycraft', { confirmed: true });
        expect(renderToStaticMarkup(mounted.tree())).toContain('Launch did not complete');
        mounted.click('Play'); await settle(); mounted.render();
        expect(launch).toHaveBeenCalledTimes(2);
        const html = renderToStaticMarkup(mounted.tree());
        expect(html).toContain('Launch command finished');
        expect(html).not.toContain('Launch did not complete');
    });
    it('calls launch with the confirmation and opens no dialog', async () => {
        const { launch } = await screen(installedApproved);
        expect(mounted!.button('Set up')).toBeUndefined();
        mounted!.click('Play'); mounted!.render();
        expect(launch).toHaveBeenCalledExactlyOnceWith('skycraft', { confirmed: true });
        expect(dialogs()).toHaveLength(0);
    });
    it('tracks only confirmed native milestones in the launch UI and clears the result on retry', async () => {
        const api = new MockApi(0);
        api.setScenario('installed', 'normal');
        let confirmBridge: () => void = () => {};
        let confirmResult: () => void = () => {};
        const bridge = new Promise<void>(resolve => { confirmBridge = resolve; });
        const result = new Promise<void>(resolve => { confirmResult = resolve; });
        vi.spyOn(api, 'launch').mockImplementationOnce(async function* () {
            await bridge;
            yield { state: 'starting', message: 'Command started', percent: 0, launchCommandStarted: true };
            await result;
            throw new Error('LAUNCH_FAILED: fixture failure');
        }).mockImplementationOnce(async function* () {
            yield { state: 'installed', message: 'Session ended', percent: 100 };
        });
        await screen(installedApproved, { api });
        const html = () => renderToStaticMarkup(mounted!.tree());
        mounted!.click('Play'); mounted!.render();
        expect(html()).toContain('Waiting for the launcher: in progress');
        expect(html()).not.toContain('<progress');
        confirmBridge(); await settle(); mounted!.render();
        expect(html()).toContain('Running the launch and session command: in progress');
        confirmResult(); await settle(); mounted!.render();
        expect(html()).toContain('Launch did not complete');
        expect(html()).toContain('LAUNCH_FAILED: fixture failure');
        mounted!.click('Play'); await settle(); mounted!.render();
        expect(html()).toContain('Launch command finished');
        expect(html()).not.toContain('Running the launch and session command');
        expect(html()).not.toContain('Launch did not complete');
    });
    it('a new or changed hash goes to the consent screen, never to launch', async () => {
        const { launch, plan } = await screen({ ...installedApproved, trustApprovalPending: true });
        expect(mounted!.button('Play')).toBeUndefined();
        mounted!.click('Set up'); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(plan).toHaveBeenCalledOnce();
        expect(mounted!.find(ConsentScreen)).toBeDefined();
        expect(mounted!.find<{ current: string }>(SetupStepper)!.current).toBe('review');
        expect(launch).not.toHaveBeenCalled();
    });
    it('the real window does not offer Play without the launch command it shows under Details', async () => {
        const { launch } = await screen({ ...installedApproved, launchCommand: undefined });
        expect(mounted!.button('Play')).toBeUndefined();
        expect(mounted!.button('Blocked')!.props.disabled).toBe(true);
        expect(launch).not.toHaveBeenCalled();
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain(itemTexts.notices.noCommand);
    });
    it('kept files that changed after install keep Play off with the reason', async () => {
        await screen({ ...installedApproved, keptChanged: ['skse64_loader.exe'] });
        expect(mounted!.button('Play')).toBeUndefined();
        expect(renderToStaticMarkup(mounted!.tree())).toContain('<code>skse64_loader.exe</code>');
    });
    it('Play from the Home hero launches at once from a fresh read; Set up opens the stepper', async () => {
        const approved = await screen(installedApproved, { autoPlay: true });
        expect(approved.launch).toHaveBeenCalledExactlyOnceWith('skycraft', { confirmed: true });
        reset();
        const pending = await screen({ ...installedApproved, trustApprovalPending: true }, { autoPlay: true });
        expect(pending.launch).not.toHaveBeenCalled();
        expect(mounted!.find(SetupStepper)).toBeDefined();
    });
    it('a refused launch shows the message as sent', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'launch').mockImplementation(() => { throw new Error('DRIFT: the game changed (CLI exit 1)'); });
        api.setScenario('installed', 'normal');
        await screen(installedApproved, { api });
        mounted!.click('Play'); await settle(); mounted!.render();
        expect(renderToStaticMarkup(mounted!.tree())).toContain('DRIFT: the game changed (CLI exit 1)');
    });
});

describe('a blocked package reaches neither Install nor Play, and can always be removed', () => {
    const listed = { level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] };
    it.each([['trust', { trust: 'Blocked' as const }], ['evidence', { evidence: listed }]])('blocked by %s', async (_name, block) => {
        const { launch, install, plan, uninstall } = await screen({ ...installedApproved, ...block });
        for (const label of ['Play', 'Set up', 'Agree and set up']) expect(mounted!.button(label), label).toBeUndefined();
        expect(mounted!.button('Blocked')!.props.disabled).toBe(true);
        // The disabled button names its reason for screen readers.
        const reason = elements(mounted!.tree()).find(el => el.props.className === 'package-blocked-reason')!;
        expect(mounted!.button('Blocked')!.props['aria-describedby']).toBe(reason.props.id);
        mounted!.click('Remove'); mounted!.render();
        mounted!.click('Yes, remove'); await settle(); mounted!.render();
        expect(uninstall).toHaveBeenCalledExactlyOnceWith('skycraft', { removeExternalState: false, confirmed: true });
        for (const spy of [launch, install, plan]) expect(spy).not.toHaveBeenCalled();
    });
    it('the consent gate refuses a plan whose evidence says blocked, even with every report shown', () => {
        const view = consentView(realPlan({ evidence: { level: 'blocked', checks: [] } }), { mock: false });
        expect(view.gate.kind).toBe('blocked');
        expect(consentView(realPlan({ evidence: { level: 'blocked', checks: [] } }), { mock: true }).gate.kind).toBe('blocked');
    });
    it('itemPrimary blocks on a check and never offers install while blocked', () => {
        const pkg = catalogFixtures[0]!;
        expect(itemPrimary(pkg, { blocked: true, canRepair: true, mock: false })).toEqual({ kind: 'blocked', reason: itemTexts.notices.listed });
        expect(itemPrimary({ ...pkg, state: 'drift-blocked' }, { blocked: false, canRepair: true, mock: false }).kind).toBe('fix');
        expect(itemPrimary({ ...pkg, state: 'drift-blocked', trust: 'Blocked' }, { blocked: true, canRepair: true, mock: false }).kind).toBe('blocked');
        expect(itemPrimary({ ...pkg, state: 'drift-blocked', sessionError: 'SESSION_UNVERIFIED' }, { blocked: false, canRepair: true, mock: false }).kind).toBe('blocked');
        expect(itemPrimary({ ...pkg, interrupted: true }, { blocked: false, canRepair: true, mock: false }).kind).toBe('fix');
        expect(itemPrimary({ ...pkg, interrupted: true, sessionError: 'SESSION_UNVERIFIED' }, { blocked: false, canRepair: true, mock: false }).kind).toBe('blocked');
        expect(itemPrimary({ ...pkg, interrupted: true }, { blocked: false, canRepair: false, mock: false }).kind).toBe('blocked');
        expect(itemPrimary({ ...pkg, state: 'playing' }, { blocked: true, canRepair: true, mock: false }).kind).toBe('playing');
    });
});

describe('Remove: exact uninstall, external state off by default', () => {
    it('starts unchecked, resets each time it opens, and sends exactly the choice', async () => {
        const { uninstall } = await screen(installedApproved);
        mounted!.click('Remove'); mounted!.render();
        const box = () => elements(mounted!.tree()).find(el => el.type === 'input' && el.props.type === 'checkbox')!;
        expect(box().props.checked).toBe(false);
        expect(text(mounted!.tree())).toContain('Also remove AppData\\Local\\SkyCraft');
        (box().props.onChange as (event: { target: { checked: boolean } }) => void)({ target: { checked: true } }); mounted!.render();
        expect(box().props.checked).toBe(true);
        mounted!.click('Cancel'); mounted!.render();
        mounted!.click('Remove'); mounted!.render();
        expect(box().props.checked).toBe(false);
        (box().props.onChange as (event: { target: { checked: boolean } }) => void)({ target: { checked: true } }); mounted!.render();
        mounted!.click('Yes, remove'); await settle(); mounted!.render();
        expect(uninstall).toHaveBeenCalledExactlyOnceWith('skycraft', { removeExternalState: true, confirmed: true });
        expect(text(mounted!.tree())).toContain(itemTexts.remove.restored('SkyCraft'));
    });
    it('uses danger styling and says it puts every file back', async () => {
        await screen(installedApproved);
        mounted!.click('Remove'); mounted!.render();
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain('<button class="btn btn-danger">Yes, remove</button>');
        expect(html).toContain('Remove puts every file back exactly as it was');
    });
    it('says "removed" only from the final restored state', async () => {
        const api = new MockApi(0);
        api.setScenario('installed', 'normal');
        vi.spyOn(api, 'uninstall').mockImplementation(async function* () { yield { state: 'restoring' as const, message: 'Restoring', percent: 50 }; });
        await screen(installedApproved, { api });
        mounted!.click('Remove'); mounted!.render(); mounted!.click('Yes, remove'); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain(itemTexts.remove.unconfirmed('SkyCraft'));
        expect(text(mounted!.tree())).not.toContain(itemTexts.remove.restored('SkyCraft'));
    });
});

describe('the consent screen sends the plan digest and the per-hash approval in one install call', () => {
    it('from Set up to Agree: one install call with the digest, the download and the native approval', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'planInstall').mockResolvedValue(realPlan());
        const { install } = await screen({ state: 'fresh', trustApprovalPending: true, components: (await api.getPackage('skycraft')).components.map(c => ({ ...c, verified: true })) }, { api });
        mounted!.click('Set up'); await settle(); mounted!.render(); await settle(); mounted!.render();
        const props = mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        expect(props.plan.digest).toBe(digest);
        // The screen's own button sends the confirmation of the plan it shows.
        const tree = ConsentScreen(props);
        const agree = elements(tree).find(el => el.type === 'button' && text(el) === 'Agree and set up')!;
        expect(agree.props.disabled).toBe(false);
        (agree.props.onClick as () => void)(); await settle(); mounted!.render();
        expect(install).toHaveBeenCalledExactlyOnceWith('skycraft', { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: true, approveNative: true });
    });
    it('after a successful install it goes on to Play without reading the plan again, even before the package reloads', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'planInstall').mockResolvedValue(realPlan());
        const ready = (await api.getPackage('skycraft')).components.map(c => ({ ...c, verified: true }));
        vi.spyOn(api, 'install').mockImplementation(async function* () { yield { state: 'installed' as const, message: 'Installed', percent: 100 }; });
        // The package keeps saying approval is pending, as a real reload may until the status is read again.
        const { install, plan } = await screen({ state: 'fresh', trustApprovalPending: true, components: ready }, { api });
        mounted!.click('Set up'); await settle(); mounted!.render(); await settle(); mounted!.render();
        const props = mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        props.onAgree(installConfirmation(props.plan)); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(install).toHaveBeenCalledOnce();
        expect(plan).toHaveBeenCalledOnce();
        expect(mounted!.find<{ current: string }>(SetupStepper)!.current).toBe('play');
    });
    it.each(['failed', 'finished'])('shows exactly one launch timeline on the visible final step of setup (%s)', async outcome => {
        const api = new MockApi(0);
        const ready = (await api.getPackage('skycraft')).components.map(c => ({ ...c, verified: true }));
        vi.spyOn(api, 'planInstall').mockResolvedValue(realPlan());
        vi.spyOn(api, 'install').mockImplementation(async function* () {
            yield { state: 'installed', message: 'Installed', percent: 100 };
        });
        let start: () => void = () => {};
        let finish: () => void = () => {};
        const bridge = new Promise<void>(resolve => { start = resolve; });
        const end = new Promise<void>(resolve => { finish = resolve; });
        const { launch } = await screen({ ...installedApproved, state: 'fresh', components: ready }, { api });
        launch.mockImplementationOnce(async function* () {
            await bridge;
            yield { state: 'starting', message: 'Command started', percent: 0, launchCommandStarted: true };
            await end;
            if (outcome === 'failed') throw new Error('LAUNCH_FAILED: fixture refused the launch');
            yield { state: 'installed', message: 'Session ended', percent: 100 };
        });
        mounted!.click('Set up'); await settle(); mounted!.render(); await settle(); mounted!.render();
        const consent = mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        consent.onAgree(installConfirmation(consent.plan));
        await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(mounted!.find<{ current: string }>(SetupStepper)?.current).toBe('play');
        const playButton = elements(mounted!.tree()).find(el => el.type === 'button' && text(el) === 'Play');
        expect(playButton?.props).toMatchObject({ 'aria-keyshortcuts': 'Alt+4', 'data-play-shortcut': '', disabled: false });
        const ownerDocument = { activeElement: null as unknown };
        const button = { ownerDocument, matches: () => playButton?.props.disabled, closest: () => null,
            getClientRects: () => [{}], focus: () => { ownerDocument.activeElement = button; }, click: playButton?.props.onClick };
        const stage = { querySelector: (selector: string) => selector === 'button[data-play-shortcut]' && playButton?.props['data-play-shortcut'] === '' ? button : null };
        vi.stubGlobal('getComputedStyle', () => ({ visibility: 'visible' }));
        expect(focusPackagePlay(stage as unknown as HTMLElement)).toBe(true);
        expect(ownerDocument.activeElement).toBe(button);
        expect(launch).not.toHaveBeenCalled();
        const timeline = (message: string) => {
            const html = renderToStaticMarkup(mounted!.tree());
            expect(html.match(/aria-label="Launch timeline"/g)).toHaveLength(1);
            expect(html).toContain(message);
        };
        mounted!.click('Play'); mounted!.render();
        expect(elements(mounted!.tree()).some(el => el.props['data-play-shortcut'] !== undefined)).toBe(false);
        timeline('Waiting for the launcher: in progress');
        start(); await settle(); mounted!.render();
        timeline('Running the launch and session command: in progress');
        finish(); await settle(); mounted!.render();
        timeline(outcome === 'failed' ? 'Launch did not complete' : 'Launch command finished');
        expect(renderToStaticMarkup(mounted!.tree()).includes('LAUNCH_FAILED: fixture refused the launch')).toBe(outcome === 'failed');
        expect(launch).toHaveBeenCalledOnce();
    });
    it('a rolled-back install says so and returns to the consent step', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'planInstall').mockResolvedValue(realPlan());
        vi.spyOn(api, 'install').mockImplementation(async function* () { yield { state: 'rolled-back' as const, message: 'Rolled back', percent: 0 }; });
        const ready = (await api.getPackage('skycraft')).components.map(c => ({ ...c, verified: true }));
        await screen({ state: 'fresh', trustApprovalPending: true, components: ready }, { api });
        mounted!.click('Set up'); await settle(); mounted!.render(); await settle(); mounted!.render();
        const props = mounted!.find<Parameters<typeof ConsentScreen>[0]>(ConsentScreen)!;
        props.onAgree(installConfirmation(props.plan)); await settle(); mounted!.render(); await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain(`${stepTexts.install.failed} ${itemTexts.status.rolledBack}`);
        expect(mounted!.find<{ current: string }>(SetupStepper)!.current).toBe('review');
    });
    it('installConfirmation carries exactly the approvals the plan requires', () => {
        expect(installConfirmation(realPlan())).toEqual({ confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: true, approveNative: true });
        expect(installConfirmation(realPlan({ downloadApprovalRequired: false, trustApprovalRequired: false }))).toEqual({ confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false });
    });
    const render = (plan: InstallPlan, extra: Partial<Parameters<typeof ConsentScreen>[0]> = {}) => renderToStaticMarkup(React.createElement(ConsentScreen, { plan, mock: false, facts: [], onHowChecks: () => {}, onAgree: () => {}, onGoBack: () => {}, onNotNow: () => {}, ...extra }));
    const agreeButton = (html: string) => /<button class="btn btn-play"( disabled="")?>Agree and set up<\/button>/.exec(html);
    it('shows what downloads, what changes, what runs and what each file can do, with the plan digest under Details', () => {
        const html = render(realPlan());
        expect(html).toContain('Here’s exactly what will happen');
        for (const part of ['SkyCraft-0.1.2.zip', '25,111,237 bytes', 'From https://github.com/chasmlol/SkyCraft/releases', '1 new file or folder', '1 file replaced', 'Also uses 1 folder outside the game.',
            '2 program files need your approval', '<b><bdi>use the network</bdi></b> (9)', 'What nosblox checked', '<summary>Details</summary>', `<code>${digest}</code>`, 'Plan digest', 'Data/existing.ini', `<code>${A}</code>`])
            expect(html, part).toContain(part);
        expect(html).toContain('approves running these exact native file hashes on this PC');
        expect(html).toContain('Approval is consent, not a safety verdict.');
        expect(agreeButton(html)![1]).toBeUndefined();
        // No checkbox: the one click is the consent.
        expect(html).not.toContain('type="checkbox"');
    });
    it('keeps Agree off until every file to approve shows a report or a fixed sentence', () => {
        const pending = render(realPlan(), { pending: true });
        expect(agreeButton(pending)![1]).toBe(' disabled=""');
        expect(pending).toContain('Reading the files again…');
        const unbound = render(realPlan({ nativeApprovals: [{ ...native[0]!, sha256: 'not-a-hash' }] }));
        expect(agreeButton(unbound)![1]).toBe(' disabled=""');
        expect(unbound).toContain('Agree turns on when what each file can do is shown above.');
        expect(unbound).not.toContain('approval box');
        // A missing report still shows its fixed sentence, so consent can be given (the download is an offer).
        expect(consentView(realPlan({ capabilityReports: {} }), { mock: false }).gate.kind).toBe('ready');
    });
    it('needs a complete digest in the real window, and keeps the original mock rule', () => {
        expect(consentView(realPlan({ digest: null }), { mock: false }).gate.kind).toBe('digest');
        expect(consentView(realPlan({ approvalsDigest: null }), { mock: false }).gate.kind).toBe('digest');
        expect(agreeButton(render(realPlan({ digest: null })))![1]).toBe(' disabled=""');
        expect(consentView(realPlan({ digest: undefined, nativeApprovals: [] }), { mock: true }).gate.kind).toBe('ready');
        const none = realPlan({ trustApprovalRequired: false, downloadApprovalRequired: false, downloads: [], nativeApprovals: [] });
        expect(consentView(none, { mock: false }).gate).toEqual({ kind: 'ready', confirmation: { confirmed: true, expectPlan: digest, expectApprovals: approvalsDigest, approveDownload: false, approveNative: false } });
    });
    it('missing requirements lead back to Get the files instead of Agree', () => {
        const goBack = vi.fn();
        const plan = realPlan({ digest: null, missing: ['skse64: pin unresolved'] });
        expect(consentView(plan, { mock: false }).gate).toEqual({ kind: 'missing', items: ['skse64: pin unresolved'] });
        const html = render(plan, { onGoBack: goBack });
        expect(html).toContain('skse64: pin unresolved');
        expect(html).toContain('>Go back to Get the files</button>');
        expect(html).not.toContain('Agree and set up</button>');
    });
    it('offers the download step separately, never chained into the install', () => {
        const plan = realPlan({ capabilityReports: {}, capabilityUnavailable: native.map(f => ({ name: f.name, sha256: f.sha256, reason: 'archive-not-cached' })) });
        const view = consentView(plan, { mock: false });
        expect(view.needsDownload).toBe(true);
        expect(canDownloadFirst(plan, view)).toBe(true);
        expect(canDownloadFirst({ ...plan, digest: null }, view)).toBe(false);
        expect(canDownloadFirst({ ...plan, missing: ['x'] }, view)).toBe(false);
        const start = vi.fn();
        const html = render(plan, { download: { start, busy: false, error: '' } });
        expect(html).toContain('No capability report: the archive is not downloaded yet.');
        expect(html).toContain('<button class="btn">Download first</button>');
        expect(render(plan, { download: { start, busy: true, error: '' } })).toContain('<button class="btn" disabled="">Downloading…</button>');
        expect(render(plan, { download: { start, busy: false, error: 'PLAN_CHANGED: x' } })).toContain('<p class="error-text" role="alert">PLAN_CHANGED: x</p>');
        expect(render(realPlan(), { download: { start, busy: false, error: '' } })).not.toContain('Download first');
        // The page's download handler runs `fetch` alone and reads the plan again; install stays a separate click.
        expect(packageScreenSource).toContain("await api.downloadFirst(id, { confirmed: true, expectPlan: reviewed.digest, approveDownload: true });");
        expect(packageScreenSource.match(/api\.install\(/g)).toHaveLength(1);
    });
    it('lists kept files and plain component notes in Details', () => {
        const html = render(realPlan({ keptInPlace: ['skse64_loader.exe'], componentNotes: [{ id: 'skse64', title: 'SKSE', satisfiedInPlace: true, note: 'SKSE is already installed in this Skyrim folder.' }] }));
        for (const part of ['Already installed, kept as they are', 'never removes them', '<code>skse64_loader.exe</code>', 'SKSE is already installed in this Skyrim folder.']) expect(html, part).toContain(part);
    });
});

describe('the stepper', () => {
    it('follows the package data: game, files, review, install, play', () => {
        const pkg = catalogFixtures[0]!;
        const steps = installSteps({ ...pkg, components: pkg.components.map(c => ({ ...c, verified: false })) });
        expect(steps.map(s => s.id)).toEqual(['game', 'files', 'review', 'install', 'play']);
        expect(currentStep(steps)!.id).toBe('files');
        expect(currentStep(installSteps({ ...pkg, gamePresent: false }))!.id).toBe('game');
        const ready = pkg.components.map(c => ({ ...c, verified: true }));
        expect(currentStep(installSteps({ ...pkg, components: ready, state: 'installed', trustApprovalPending: false }))!.id).toBe('play');
        expect(currentStep(installSteps({ ...pkg, components: ready, state: 'installed', trustApprovalPending: true }))!.id).toBe('review');
        expect(installSteps({ ...pkg, components: [] }).map(s => s.id)).not.toContain('files');
    });
    it('draws numbered steps with the current one marked', () => {
        const html = renderToStaticMarkup(React.createElement(SetupStepper, { title: 'SkyCraft', steps: installSteps(catalogFixtures[0]!), current: 'review', children: 'body' }));
        expect(html).toContain('aria-label="Setup steps"');
        expect(html).toContain('aria-current="step"');
        expect(html).toMatch(/Your game.*Get the files.*Review and agree.*Install.*Play/);
    });
});

describe('BO2Rust on the item page', () => {
    it('keeps explicit relink on the currently entered folder when an older picker or submit arrives', async () => {
        let pickResult!: (value: string | null) => void;
        const pick = vi.fn(() => new Promise<string | null>(resolve => { pickResult = resolve; }));
        const save = vi.fn(async () => {});
        mounted = mount(() => React.createElement(FolderField, {
            label: 'New game folder', kind: 'gameDir', initial: '', save, pick, relink: true,
        }));
        const type = (value: string) => (mounted!.find<{ onChange: (event: unknown) => void }>('input')!.onChange)({ target: { value } });
        const submit = () => mounted!.find<{ onSubmit: (event: unknown) => void }>('form')!.onSubmit;
        type('C:/old candidate'); mounted.render();
        const obsolete = submit();
        mounted.click('Choose folder…');
        type('C:/new candidate'); mounted.render();
        pickResult('C:/late picker value');
        await settle(); mounted.render();
        expect(mounted.find<{ value: string }>('input')?.value).toBe('C:/new candidate');
        expect(save).not.toHaveBeenCalled();
        obsolete({ preventDefault() {} });
        expect(save).not.toHaveBeenCalled();
        submit()({ preventDefault() {} });
        await settle(); mounted.render();
        expect(save).toHaveBeenCalledExactlyOnceWith('gameDir', 'C:/new candidate');
        const detached = submit();
        mounted.unmount();
        detached({ preventDefault() {} });
        expect(save).toHaveBeenCalledTimes(1);
    });
    async function port(scenario: Parameters<MockApi['setPortScenario']>[0]) {
        const api = new MockApi(0);
        api.setPortScenario(scenario);
        return screen({}, { id: PORT_ID, api });
    }
    it('keeps setup and play disabled until the first check succeeds, and offers retry on failure', async () => {
        const api = new MockApi(0);
        api.setPortScenario('ready');
        const ready = await api.getPortStatus(PORT_ID);
        let fail!: (error: Error) => void;
        const check = vi.spyOn(api, 'getPortStatus').mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }));
        const { host } = await screen({}, { id: PORT_ID, api });
        expect(mounted!.button('Checking…')!.props.disabled).toBe(true);
        expect(mounted!.button('Set up')).toBeUndefined();
        expect(mounted!.button('Play')).toBeUndefined();

        fail(new Error('Could not check the port.'));
        await settle(); mounted!.render();
        expect(text(mounted!.tree())).toContain('Could not check the port.');
        expect(mounted!.button('Set up')).toBeUndefined();
        expect(host).not.toHaveBeenCalled();

        let complete!: (status: typeof ready) => void;
        check.mockReturnValueOnce(new Promise(resolve => { complete = resolve; }));
        mounted!.click('Retry'); mounted!.render();
        expect(mounted!.button('Checking…')!.props.disabled).toBe(true);
        complete(ready);
        await settle(); mounted!.render();
        expect(mounted!.button('Play')!.props.disabled).toBe(false);
    });
    it('ready: Play hosts the lobby with one click and no dialog', async () => {
        resetDiag();
        const { host } = await port('ready');
        mounted!.click('Play'); await settle(); mounted!.render();
        expect(host).toHaveBeenCalledExactlyOnceWith(PORT_ID, { confirmed: true, diagOp: expect.stringMatching(/^ui-/) });
        expect(dialogs()).toHaveLength(0);
        // docs/design/diagnostics.md 3: the backend logs Play with the op of its ui.action record.
        const play = pendingDiag().find(record => record.ev === 'ui.action' && record.name === 'play');
        expect(play).toMatchObject({ page: PORT_ID });
        expect(host.mock.calls[0]![1].diagOp).toBe(play!.op);
        // The page's phase and status line are ui.state records (debug); port fields only once port-status answered.
        expect(pendingDiag().filter(record => record.ev === 'ui.state').map(record => [record.phase, record.port_running])).toContainEqual(['idle', 'false']);
        resetDiag();
    });
    it('a built but unapproved port offers Resume setup without launching', async () => {
        const { host } = await port('approval');
        expect(mounted!.button('Play')).toBeUndefined();
        mounted!.click(itemTexts.primary.resumeSetup); mounted!.render();
        expect(mounted!.find(PortSection)).toBeDefined();
        expect(host).not.toHaveBeenCalled();
    });
    it('a port with no built runtime or imported content still says Set up', async () => {
        await port('not-built');
        expect(mounted!.button('Set up')).toBeDefined();
        expect(mounted!.button(itemTexts.primary.resumeSetup)).toBeUndefined();
    });
    it('ready: the page keeps the Play lines, the dev test and a failed join outside the stepper', async () => {
        const store = new Map<string, string>([[DEV_MODE_KEY, '1']]);
        vi.stubGlobal('localStorage', { getItem: (k: string) => store.get(k) ?? null, setItem: () => {}, removeItem: () => {} });
        const { api } = await port('join-failed');
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain('Windows may ask to allow t6-session through the firewall.');
        expect(html).toContain('Windows asks once: nosblox runs its BO2Rust server from one fixed path, so updates do not ask again.');
        expect(html).toContain('role="alert"');
        // The failure notice is its own component now: read its rendered markup (React escapes ').
        expect(html).toContain('Can&#x27;t reach your friend&#x27;s lobby.');
        expect(html).toContain('Failed check: Network');
        const launchPort = vi.spyOn(api, 'launchPort');
        mounted!.click('Test on this PC (2 windows)'); await settle();
        expect(launchPort).toHaveBeenCalledExactlyOnceWith(PORT_ID, { confirmed: true, diagOp: expect.stringMatching(/^ui-/) });
    });
    it('the game line names the folder in use, and Change folder opens the game files step', async () => {
        await port('ready');
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain('Found in <code>C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops II</code>');
        expect(html).not.toContain('The BO2Rust source folder');
        expect(html).not.toContain('2 game windows');
        mounted!.click('Change folder'); mounted!.render();
        expect(mounted!.find<{ selected: unknown }>(PortSection)?.selected).toBe('files');
    });
    it('no game files found: the game line offers Locate game files', async () => {
        await port('missing-files');
        mounted!.click('Locate game files'); mounted!.render();
        expect(mounted!.find<{ selected: unknown }>(PortSection)?.selected).toBe('files');
    });
    it('while port-status loads, the primary button reads Checking… and is off; it never reads Set up', async () => {
        const api = new MockApi(0);
        api.setPortScenario('ready');
        vi.spyOn(api, 'getPortStatus').mockReturnValue(new Promise(() => {}));
        await screen({}, { id: PORT_ID, api });
        expect(mounted!.button('Set up')).toBeUndefined();
        expect(mounted!.button('Play')).toBeUndefined();
        expect(mounted!.button('Checking…')!.props.disabled).toBe(true);
    });
    it('a failed status read offers Retry beside its error (f7d394a)', async () => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getPortStatus').mockRejectedValue(new Error('CLI_FAILED: port-status did not answer (CLI exit 1)'));
        await screen({}, { id: PORT_ID, api });
        expect(mounted!.button('Checking…')).toBeUndefined();
        expect(mounted!.button('Retry')!.props.disabled).toBe(false);
        expect(renderToStaticMarkup(mounted!.tree())).toContain('Port-status did not answer');
    });
    it('ready: Play shows no failure and Checking… is gone once status arrives', async () => {
        await port('ready');
        expect(mounted!.button('Checking…')).toBeUndefined();
        expect(mounted!.button('Play')!.props.disabled).toBe(false);
        expect(renderToStaticMarkup(mounted!.tree())).not.toContain('Failed check');
    });
    it.each([
        ['NATIVE_APPROVAL_REQUIRED: Not approved: release/t6-client.exe (CLI exit 1)', 'Runtime approved', 'Review approval', 'approved'],
        ['PREPARED_VERIFY_FAILED: mp_raid/scene.json differs from the receipt (CLI exit 1)', 'Game data imported and checked', 'Re-import game data', 'prepared'],
        ['CONTENT_MISSING: D:\\BO2 is missing zone/all/mp_raid.ff (CLI exit 1)', 'Game files', 'Locate game files', 'files'],
        ['RUNTIME_CHANGED: release/t6-client.exe changed since it was built (CLI exit 1)', 'Runtime built', 'Build again', 'built'],
    ])('a failed Play (%s) names %s, and %s opens that step on the page', async (failure, check, action, step) => {
        const { host } = await port('ready');
        host.mockRejectedValue(new Error(failure));
        mounted!.click('Play'); await settle(); mounted!.render();
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain(`Failed check: ${check}`);
        expect(html).toContain('<summary>Details</summary>');
        // The action is inside the notice component: render it and click its own button.
        const notice = mounted!.find<Parameters<typeof PortFailureNotice>[0]>(PortFailureNotice);
        expect(notice?.onFix).toBeDefined();
        const actionButton = elements(PortFailureNotice(notice!)).find(el => el.type === 'button' && text(el) === action);
        expect(actionButton, action).toBeDefined();
        (actionButton!.props.onClick as () => void)(); mounted!.render();
        expect(mounted!.find<{ selected: unknown }>(PortSection)?.selected).toBe(step);
        expect(host).toHaveBeenCalledOnce();
    });
    it('a failed Play with an unknown code keeps today’s plain notice', async () => {
        const { host } = await port('ready');
        host.mockRejectedValue(new Error('SERVER_NOT_READY: the server did not say it was ready (CLI exit 1)'));
        mounted!.click('Play'); await settle(); mounted!.render();
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toContain('<div class="notice error" role="alert"><p>The server did not say it was ready</p></div>');
        expect(html).not.toContain('Failed check');
    });
    it('a blocklisted build keeps Play off', async () => {
        const api = new MockApi(0);
        api.setPortScenario('ready');
        const status = await api.getPortStatus(PORT_ID);
        vi.spyOn(api, 'getPortStatus').mockResolvedValue({ ...status, evidence: { level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] } });
        const { host } = await screen({}, { id: PORT_ID, api });
        expect(mounted!.button('Play')).toBeUndefined();
        expect(mounted!.button('Blocked')!.props.disabled).toBe(true);
        expect(host).not.toHaveBeenCalled();
    });
});

describe('HX7: a game update shows a guided fix, never a launch', () => {
    const drifted: Partial<LauncherPackage> = { ...installedApproved, state: 'drift-blocked', gameVersion: '1.7.105.0' };
    it('says what happened and what is needed, with Check again, Remove and Set up again as steps', async () => {
        const api = new MockApi(0);
        api.setScenario('drift', 'normal');
        const { launch, install, plan, uninstall } = await screen(drifted, { api });
        const html = renderToStaticMarkup(mounted!.tree());
        expect(html).toMatch(/Skyrim Special Edition was updated\. SkyCraft needs a matching SKSE[^<]*\./);
        expect(html).toContain('The game on this PC is now version 1.7.105.0.');
        expect(html).toContain('It never guesses a version.');
        expect(mounted!.button('Play')).toBeUndefined();
        expect(mounted!.button('Set up')).toBeUndefined();
        expect(mounted!.button('Fix')!.props.disabled).toBe(false);
        mounted!.click('Fix');
        // Check again reads the package again; nothing is installed or launched.
        const reads = (api.getPackage as unknown as { mock: { calls: unknown[] } }).mock.calls.length;
        mounted!.click('Check again'); await settle(); mounted!.render();
        expect((api.getPackage as unknown as { mock: { calls: unknown[] } }).mock.calls.length).toBeGreaterThan(reads);
        mounted!.click('Remove and restore files'); mounted!.render();
        expect(dialogs()).toHaveLength(1);
        mounted!.click('Yes, remove'); await settle(); mounted!.render();
        expect(uninstall).toHaveBeenCalledExactlyOnceWith('skycraft', { removeExternalState: false, confirmed: true });
        for (const spy of [launch, install, plan]) expect(spy).not.toHaveBeenCalled();
    });
    it('without a measured version it still says Play is off and why', async () => {
        await screen({ ...drifted, gameVersion: 'Unknown' });
        expect(renderToStaticMarkup(mounted!.tree())).toContain(itemTexts.update.versionUnknown);
    });
});

describe('tips stay reachable from the item page', () => {
    it('has one package Tip button, gated by zapTips and the recipient count', () => {
        expect(packageScreenSource.match(/Tip creators/g)).toHaveLength(1);
        expect(packageScreenSource).toContain('features.zapTips && pkg.tipRecipientCount >= 1 && pkg.tipRecipientCount <= MAX_RECIPIENTS');
        expect(packageScreenSource).toContain('<PackageCapabilities api={api} pkg={pkg}/>');
    });
});

describe('VA17: the new fixed strings carry no verdict word', () => {
    const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless'];
    const verdict = (value: string): string | null => banned.find(word => new RegExp(`\\b${word}\\b`, 'i').test(value)) ?? (/no capabilities/i.test(value) ? 'no capabilities' : null);
    it('checks every string of the item, step, consent and package tables', () => {
        const all = [...checkStrings(itemTexts), ...checkStrings(stepTexts), ...checkStrings(consentTexts), ...checkStrings(packageExtraTexts)];
        expect(all.length).toBeGreaterThan(120);
        for (const value of all) expect(verdict(value), value).toBeNull();
        expect(all).toContain('Approval is consent, not a safety verdict.');
    });
    it('the check fails on a verdict word', () => {
        expect(checkStrings({ a: ['Looks OK'], b: (x: string) => `Verified ${x}` }).map(verdict)).toEqual(['ok', 'verified']);
    });
    it('the consent screen draws its strings from the table', () => {
        expect(consentSource).not.toMatch(/>[A-Z][a-z]+ [a-z]+[^<{]*</);
    });
    it('every package of the catalog gets its facts from the data only', () => {
        for (const pkg of catalogFixtures) expect(deriveCheckFacts({ pkg }).length).toBeGreaterThan(0);
    });
});
