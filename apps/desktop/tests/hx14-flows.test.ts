import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { PORT_ID } from '../src/api/ports';
import { readReleasePlan, releasePackage } from '../src/api/release';
import { readUpdates, rowFlow } from '../src/api/updates';
import { updatesFixture } from '../src/api/fixtures';
import type { ReleasePlan, UpdateItem } from '../src/api/types';
import { ReleaseApprovalHistory, ReleaseConsent, ReleaseFilesStep, ReleaseRemoveBody, ReleaseRemoveFixedBody, ReleaseStepper, reasonText, releaseProblem, releaseSteps, type ReleaseActions } from '../src/components/ReleaseSetup';
import { PortRemoveBody } from '../src/components/PortSetup';
import { CheckPanel } from '../src/components/checks/CheckBadges';
import { Cover } from '../src/components/Cover';
import { itemTexts, releaseTexts } from '../src/components/setup/setupTexts';
import { checkStrings, type CheckFact } from '../src/components/checks/checkFacts';
import { goBack, openPackage, openPage, startRoute } from '../src/router';
import packageScreenSource from '../src/screens/PackageScreen.tsx?raw';
// HX14 window flows: port remove (ports-m4.md P4.4), the pinned-release steps (set-up, the one
// consent screen, removal) and the one "Review update" link from the Updates page. Every write
// needs its explicit confirmation; the approval carries the digest of the plan on screen.

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });
type Element = ReactElement<Record<string, unknown>>;
/** Components that use hooks (the checks panel) are not expanded; they hold no button of these flows. */
const withHooks = new Set<unknown>([CheckPanel]);
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    if (withHooks.has(node.type)) return [node];
    const own = typeof node.type === 'function' ? elements((node.type as (props: unknown) => unknown)(node.props)) : [];
    return [node, ...own, ...elements(node.props.children)];
}
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return typeof node.type === 'function' ? text((node.type as (props: unknown) => unknown)(node.props)) : text(node.props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const buttons = (node: unknown) => elements(node).filter(el => el.type === 'button');
const button = (node: unknown, label: string) => buttons(node).find(el => text(el) === label)!;
const click = (el: Element) => (el.props.onClick as () => void)();
const html = (node: React.ReactElement) => renderToStaticMarkup(node).replaceAll('&#x27;', "'").replaceAll('&quot;', '"').replaceAll('&amp;', '&');
const DIGEST = 'e1'.repeat(32);
const noFacts: CheckFact[] = [];
const blockingFacts: CheckFact[] = [{ kind: 'revoked', tone: 'bad', label: 'Revoked', description: 'Blocks install and launch.', details: [], blocks: true } as unknown as CheckFact];

function host(answers: Record<string, unknown>) {
    const invoke = vi.fn(async (command: string) => {
        const answer = answers[command];
        if (answer instanceof Error) throw answer.message;
        return answer;
    });
    vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} } } });
    return { api: new TauriApi(), invoke };
}
/** A plan as the host projects it (`release plan --json`), synthetic values only. */
function cliPlan(over: Record<string, unknown> = {}): Record<string, unknown> {
    return {
        package: 'fixture-release', version: '1.0.0', title: 'Fixture Release', entryKind: 'source-port', licenceSpdx: 'MIT', repo: 'https://example.test/fixture/project.git',
        stage: 'approve',
        obtain: [{ id: 'win', filename: 'fixture-win.zip', size: 3, sha256: 'd'.repeat(64), sourceUrl: 'https://example.test/fixture-win.zip', checkedOn: '2026-11-19', acquiredBy: 'Fixture reviewer', acquisition: 'direct', format: 'zip', cached: true, steps: null }],
        unpack: [{ artifact: 'win', sha256: 'd'.repeat(64), into: 'C:\\data\\ports\\fixture-release\\release\\ddd', unpacked: true, files: 4, bytes: 40 }],
        run: { exe: 'bin/game.exe', args: ['--level', 'one'], userFiles: [{ id: 'game-data', label: 'Your game file', argument: '{user-file:game-data}', verified: false, problem: null }] },
        approvalsKnown: true,
        approvals: [{ name: 'win/bin/game.exe', size: 3, sha256: 'e'.repeat(64), source: 'https://example.test/fixture-win.zip', format: 'pe', reasons: ['run-target', 'native-code'], approved: false, capabilities: ['network'] }],
        writes: ['C:\\data\\ports\\fixture-release\\release'], keeps: ['The cache'],
        runtimeDownloads: { declared: true, description: 'Fetches example news at start.', sources: ['https://example.test/news'] },
        setupReplaces: [], digest: DIGEST,
        remove: { package: 'fixture-release', remove: { path: 'C:\\data\\ports\\fixture-release\\release', files: 4, bytes: 40, unrecorded: ['win/fixture-run.txt'] }, keep: ['Session logs'] },
        ...over,
    };
}
const plan = (over: Record<string, unknown> = {}): ReleasePlan => readReleasePlan(cliPlan(over));
const actions = (over: Partial<ReleaseActions> = {}): ReleaseActions => ({ setup: vi.fn(), approve: vi.fn(), remove: vi.fn(), ...over });

it('shows only a validated exact release approval date, and never an inferred date', () => {
    const row = (cliPlan().approvals as Record<string, unknown>[])[0]!;
    const approved = { ...row, approved: true, approvedAt: 1_790_000_000, privatePath: '/private/approval.json' };
    const markup = (value: ReleasePlan | null) => renderToStaticMarkup(React.createElement(ReleaseApprovalHistory, { plan: value }));
    const html = markup(plan({ approvals: [approved] }));
    expect(html).toContain('Local approval history');
    expect(html).toContain('e'.repeat(64));
    expect(html).toContain('Approved on this device: <time dateTime="' + new Date(1_790_000_000_000).toISOString());
    expect(html).not.toContain('/private/approval.json');
    for (const entry of [{ ...approved, approvedAt: undefined }, { ...approved, approvedAt: 'unix:1790000000' }, { ...approved, size: -1 }]) {
        expect(markup(plan({ approvals: [entry] }))).toContain('Original approval time unavailable.');
        expect(markup(plan({ approvals: [entry] }))).not.toContain('<time');
    }
    expect(markup(plan({ approvals: [{ ...approved, approved: false }] }))).toContain('No matching local approval recorded.');
    expect(markup(plan({ approvalsKnown: false, digest: null, approvals: [approved] }))).not.toContain('<time');
    expect(markup(null)).toContain('Original approval information is unavailable');
});

describe('the desktop host commands (TauriApi)', () => {
    it('port remove sends exactly the confirmed command with the saves choice, and refuses without confirmation', async () => {
        const result = { package: 'bo2rust', removed: [{ name: 'runtime', path: 'C:\\d\\runtime', files: 3, bytes: 30 }], kept: ['C:\\d\\saves'], leftovers: [] };
        const { api, invoke } = host({ port_remove: result });
        await expect(api.removePort(PORT_ID, { confirmed: false, removeSaves: true })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        expect(invoke).not.toHaveBeenCalled();
        expect(await api.removePort(PORT_ID, { confirmed: true, removeSaves: false })).toEqual(result);
        await api.removePort(PORT_ID, { confirmed: true, removeSaves: true });
        expect(invoke.mock.calls).toEqual([
            ['port_remove', { package: 'bo2rust', confirmed: true, removeSaves: false }],
            ['port_remove', { package: 'bo2rust', confirmed: true, removeSaves: true }],
        ]);
    });
    it('port remove keeps the host error verbatim', async () => {
        const { api } = host({ port_remove: new Error('SESSION_RUNNING: Session s-1 is running; stop it first. Nothing was removed (CLI exit 1)') });
        await expect(api.removePort(PORT_ID, { confirmed: true, removeSaves: false })).rejects.toThrow('SESSION_RUNNING: Session s-1 is running');
    });
    it('release plan is read fresh each time; set-up sends the deletions shown and the download consent', async () => {
        const { api, invoke } = host({ release_plan: cliPlan(), release_setup: { package: 'fixture-release', setup: { unpacked: [{ artifact: 'win', files: 4, bytes: 40, reused: false }], replaced: ['win/settings.cfg'], leftovers: [] }, plan: cliPlan() } });
        expect((await api.getReleasePlan('fixture-release')).digest).toBe(DIGEST);
        await api.getReleasePlan('fixture-release');
        await expect(api.setupRelease('fixture-release', { confirmed: false, approveDownload: true, replaces: [] })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        const done = await api.setupRelease('fixture-release', { confirmed: true, approveDownload: true, replaces: ['win/settings.cfg'] });
        expect(done.replaced).toEqual(['win/settings.cfg']);
        expect(done.plan.stage).toBe('approve');
        await api.setupRelease('fixture-release', { confirmed: true, approveDownload: false, replaces: [] });
        expect(invoke.mock.calls).toEqual([
            ['release_plan', { package: 'fixture-release' }],
            ['release_plan', { package: 'fixture-release' }],
            ['release_setup', { package: 'fixture-release', confirmed: true, approveDownload: true, replaces: ['win/settings.cfg'] }],
            ['release_setup', { package: 'fixture-release', confirmed: true, approveDownload: false, replaces: [] }],
        ]);
    });
    it('release approve needs confirmation and a complete digest; release remove needs confirmation', async () => {
        const { api, invoke } = host({ release_approve: { package: 'fixture-release', digest: DIGEST, approved: [{ name: 'x' }, { name: 'y' }] }, release_remove: { package: 'fixture-release', removed: null, keep: ['Session logs'], leftovers: [] } });
        await expect(api.approveRelease('fixture-release', { confirmed: false, expectPlan: DIGEST })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        for (const expectPlan of ['', 'e1', DIGEST.toUpperCase(), `${DIGEST}0`])
            await expect(api.approveRelease('fixture-release', { confirmed: true, expectPlan })).rejects.toThrow(/^PLAN_CHANGED/);
        await expect(api.removeRelease('fixture-release', { confirmed: false })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        expect(invoke).not.toHaveBeenCalled();
        expect((await api.approveRelease('fixture-release', { confirmed: true, expectPlan: DIGEST })).approved).toBe(2);
        expect(await api.removeRelease('fixture-release', { confirmed: true })).toEqual({ package: 'fixture-release', removed: null, keep: ['Session logs'], leftovers: 0 });
        expect(invoke.mock.calls).toEqual([
            ['release_approve', { package: 'fixture-release', expectPlan: DIGEST, confirmed: true }],
            ['release_remove', { package: 'fixture-release', confirmed: true }],
        ]);
    });
    it('the CLI refusal reaches the page verbatim (PLAN_CHANGED, NOT_LISTED)', async () => {
        const { api } = host({ release_approve: new Error('PLAN_CHANGED: the plan changed (CLI exit 1)'), release_setup: new Error('NOT_LISTED: fixture-release is revoked in the catalog (CLI exit 1)') });
        await expect(api.approveRelease('fixture-release', { confirmed: true, expectPlan: DIGEST })).rejects.toThrow('PLAN_CHANGED: the plan changed (CLI exit 1)');
        await expect(api.setupRelease('fixture-release', { confirmed: true, approveDownload: false, replaces: [] })).rejects.toThrow('NOT_LISTED: fixture-release is revoked');
    });
    it('a pinned release gets its item page from its read-only plan; SkyCraft keeps its own command', async () => {
        const { api, invoke } = host({ release_plan: cliPlan({ stage: 'ready', approvals: [] }) });
        const pkg = await api.getPackage('fixture-release');
        expect(pkg).toMatchObject({ id: 'fixture-release', title: 'Fixture Release', release: true, version: '1.0.0', licence: 'MIT', repo: 'project', state: 'installed', runtimeDownloads: true });
        expect(invoke).toHaveBeenCalledExactlyOnceWith('release_plan', { package: 'fixture-release' });
    });
});

describe('the release plan reader', () => {
    it('reads the consent members and escapes manifest text', () => {
        const read = plan({ title: 'Fix\u202eture\n' });
        expect(read.title).toBe('Fix\\u{202E}ture\\u{A}');
        expect(read.approvals[0]).toMatchObject({ name: 'win/bin/game.exe', reasons: ['run-target', 'native-code'], capabilities: ['network'], approved: false });
        expect(read.runtimeDownloads).toEqual({ declared: true, description: 'Fetches example news at start.', sources: ['https://example.test/news'] });
        expect(read.remove.remove?.unrecorded).toEqual(['win/fixture-run.txt']);
    });
    it('refuses a plan it cannot read rather than showing fewer files to approve', () => {
        for (const bad of [cliPlan({ stage: 'done' }), cliPlan({ package: '' }), cliPlan({ digest: 'E1'.repeat(32) }), cliPlan({ digest: 5 }),
            cliPlan({ approvals: [{ name: 'x', sha256: 'not-a-hash' }] }), null, []])
            expect(() => readReleasePlan(bad)).toThrow(/^RELEASE_JSON/);
        expect(readReleasePlan(cliPlan({ digest: null, approvalsKnown: false, stage: 'obtain' })).digest).toBeNull();
    });
});

describe('the mock (example data)', () => {
    it('carries a release update through set-up, consent and approval, refusing each step without its consent', async () => {
        const api = new MockApi(0);
        const first = await api.getReleasePlan('openmw');
        expect(first.stage).toBe('obtain');
        expect(first.digest).toBeNull();
        await expect(api.setupRelease('openmw', { confirmed: false, approveDownload: true, replaces: [] })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        // The listed file must be downloaded: without that consent set-up is refused.
        await expect(api.setupRelease('openmw', { confirmed: true, approveDownload: false, replaces: [] })).rejects.toThrow(/^DOWNLOAD_APPROVAL_REQUIRED/);
        await expect(api.setupRelease('openmw', { confirmed: true, approveDownload: true, replaces: ['win/other.cfg'] })).rejects.toThrow(/^PLAN_CHANGED/);
        const setup = await api.setupRelease('openmw', { confirmed: true, approveDownload: true, replaces: [] });
        expect(setup.plan.stage).toBe('approve');
        expect(setup.plan.approvals.length).toBeGreaterThan(0);
        await expect(api.approveRelease('openmw', { confirmed: true, expectPlan: '0'.repeat(64) })).rejects.toThrow(/^PLAN_CHANGED/);
        await expect(api.approveRelease('openmw', { confirmed: false, expectPlan: setup.plan.digest! })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        await api.approveRelease('openmw', { confirmed: true, expectPlan: setup.plan.digest! });
        expect((await api.getReleasePlan('openmw')).stage).toBe('ready');
        expect((await api.getPackage('openmw')).release).toBe(true);
    });
    it('a revoked release refuses its plan, set-up and approval but still removes, naming what the program wrote there', async () => {
        const api = new MockApi(0);
        // As the CLI: the plan checks the pinned hash, so the page has no plan and no card.
        await expect(api.getReleasePlan('openrct2')).rejects.toThrow(/^REVOKED_HASH/);
        await expect(api.getPackage('openrct2')).rejects.toThrow(/^REVOKED_HASH/);
        await expect(api.setupRelease('openrct2', { confirmed: true, approveDownload: true, replaces: [] })).rejects.toThrow(/^NOT_LISTED/);
        await expect(api.removeRelease('openrct2', { confirmed: false })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        const removed = await api.removeRelease('openrct2', { confirmed: true });
        expect(removed.removed?.unrecorded).toEqual(['windows-x64/settings.cfg']);
    });
    it('without a readable plan, removal is still offered with fixed wording and needs its own click', () => {
        const confirm = vi.fn();
        const body = React.createElement(ReleaseRemoveFixedBody, { phase: null, confirm, cancel: () => {} });
        const page = html(body);
        expect(page).toContain(releaseTexts.remove.fallbackDeletes);
        for (const line of releaseTexts.remove.fallbackKeeps) expect(page).toContain(line);
        expect(confirm).not.toHaveBeenCalled();
        click(button(body, releaseTexts.remove.confirm));
        expect(confirm).toHaveBeenCalledOnce();
        expect(button(React.createElement(ReleaseRemoveFixedBody, { phase: 'remove', confirm, cancel: () => {} }), releaseTexts.remove.removing).props.disabled).toBe(true);
        // The page offers it for every entry read through `release plan` when that read fails.
        expect(packageScreenSource).toContain("const releaseFallback = load.status === 'error' && !portPage && id !== 'skycraft';");
    });
    it('port remove keeps saves unless chosen, refuses while running and without confirmation', async () => {
        const api = new MockApi(0);
        api.setPortScenario('ready');
        await expect(api.removePort(PORT_ID, { confirmed: false, removeSaves: false })).rejects.toThrow(/^CONFIRMATION_REQUIRED/);
        const kept = await api.removePort(PORT_ID, { confirmed: true, removeSaves: false });
        expect(kept.removed.map(folder => folder.name)).toEqual(['runtime', 'assets']);
        expect(kept.kept.some(path => path.endsWith('saves'))).toBe(true);
        const status = await api.getPortStatus(PORT_ID);
        expect(status.runtime.built).toBe(false);
        expect(status.prepared.imported).toBe(false);
        api.setPortScenario('ready');
        expect((await api.removePort(PORT_ID, { confirmed: true, removeSaves: true })).removed.map(folder => folder.name)).toEqual(['runtime', 'assets', 'saves']);
        api.setPortScenario('running');
        await expect(api.removePort(PORT_ID, { confirmed: true, removeSaves: false })).rejects.toThrow(/^SESSION_RUNNING/);
    });
});

describe('the release steps on the item page', () => {
    it('steps follow the plan stage', () => {
        expect(releaseSteps(plan({ stage: 'obtain' })).map(step => step.done)).toEqual([false, false, false]);
        expect(releaseSteps(plan({ stage: 'approve' })).map(step => step.done)).toEqual([true, false, false]);
        expect(releaseSteps(plan({ stage: 'ready' })).map(step => step.done)).toEqual([true, true, false]);
    });
    it('set-up lists what is obtained and deleted, and its one click sends exactly that plan', () => {
        const shown = plan({ stage: 'obtain', digest: null, approvalsKnown: false, approvals: [], setupReplaces: ['win/settings.cfg'], obtain: [{ ...(cliPlan().obtain as Record<string, unknown>[])[0], cached: false }] });
        const setup = vi.fn();
        const step = React.createElement(ReleaseFilesStep, { plan: shown, phase: null, blocked: false, setup });
        const page = html(step);
        expect(page).toContain('fixture-win.zip'); expect(page).toContain(releaseTexts.files.direct);
        expect(page).toContain(releaseTexts.files.replacesTitle); expect(page).toContain('win/settings.cfg');
        expect(page).toContain(releaseTexts.files.downloadNote);
        click(button(step, releaseTexts.files.agreeDownload));
        expect(setup).toHaveBeenCalledExactlyOnceWith(shown);
        // Blocked by a check, or busy: the click is off.
        expect(button(React.createElement(ReleaseFilesStep, { plan: shown, phase: null, blocked: true, setup }), releaseTexts.files.agreeDownload).props.disabled).toBe(true);
        expect(button(React.createElement(ReleaseFilesStep, { plan: shown, phase: 'setup', blocked: false, setup }), releaseTexts.files.working).props.disabled).toBe(true);
        // A manual file says where to put it; no download consent is asked.
        const manual = plan({ stage: 'obtain', digest: null, approvalsKnown: false, approvals: [], obtain: [{ ...(cliPlan().obtain as Record<string, unknown>[])[0], cached: false, acquisition: 'manual', steps: 'Get it from the example page.' }] });
        const manualPage = html(React.createElement(ReleaseFilesStep, { plan: manual, phase: null, blocked: false, setup }));
        expect(manualPage).toContain(releaseTexts.files.manual); expect(manualPage).toContain('Get it from the example page.');
        expect(manualPage).toContain(releaseTexts.files.agree); expect(manualPage).not.toContain(releaseTexts.files.agreeDownload);
    });
    it('the consent screen shows the files to approve, the disclosure and the run target, and approves that plan', () => {
        const approve = vi.fn();
        const shown = plan();
        const consent = React.createElement(ReleaseConsent, { plan: shown, phase: null, facts: noFacts, onHowChecks: () => {}, approve });
        const page = html(consent);
        for (const part of ['win/bin/game.exe', 'e'.repeat(64), reasonText('run-target'), 'use the network', releaseTexts.review.runtimeDeclared, 'Fetches example news at start.', 'https://example.test/news',
            'bin/game.exe --level one', 'Your game file', releaseTexts.review.userFileMissing, DIGEST, releaseTexts.review.note])
            expect(page, part).toContain(part);
        click(button(consent, releaseTexts.review.agree));
        expect(approve).toHaveBeenCalledExactlyOnceWith(shown);
        // No digest, a blocking check or a running step: Agree is off.
        for (const props of [{ plan: plan({ digest: null }), facts: noFacts, phase: null }, { plan: shown, facts: blockingFacts, phase: null }, { plan: shown, facts: noFacts, phase: 'approve' as const }]) {
            const off = React.createElement(ReleaseConsent, { ...props, onHowChecks: () => {}, approve });
            expect(buttons(off).find(el => el.props.className === 'btn btn-play consent-actions' || /btn-play/.test(String(el.props.className)))!.props.disabled, JSON.stringify(props.facts)).toBe(true);
        }
        expect(html(React.createElement(ReleaseConsent, { plan: plan({ runtimeDownloads: { declared: false, description: '', sources: [] } }), phase: null, facts: noFacts, onHowChecks: () => {}, approve }))).toContain(releaseTexts.review.runtimeNone);
        // Before set-up the files to approve are not known; after approval it says so.
        expect(html(React.createElement(ReleaseConsent, { plan: plan({ stage: 'obtain' }), phase: null, facts: noFacts, onHowChecks: () => {}, approve }))).toContain(releaseTexts.review.notKnown);
        expect(html(React.createElement(ReleaseConsent, { plan: plan({ stage: 'ready' }), phase: null, facts: noFacts, onHowChecks: () => {}, approve }))).toContain(releaseTexts.review.approved);
        expect(approve).toHaveBeenCalledTimes(1);
    });
    it('the stepper opens the step asked for, shows a refusal, and never offers Play', () => {
        const page = html(React.createElement(ReleaseStepper, { plan: plan({ stage: 'ready' }), phase: null, problem: releaseProblem(new Error('PLAN_CHANGED: the plan changed (CLI exit 1)')), notice: '', selected: null, title: 'Fixture Release', facts: noFacts, onHowChecks: () => {}, actions: actions() }));
        expect(page).toContain(releaseTexts.review.changed); expect(page).toContain('role="alert"');
        expect(page).toContain(releaseTexts.ready.noPlay); expect(page).not.toMatch(/>Play</);
        const review = html(React.createElement(ReleaseStepper, { plan: plan(), phase: null, problem: '', notice: '', selected: 'review', title: 'Fixture Release', facts: noFacts, onHowChecks: () => {}, actions: actions() }));
        expect(review).toContain(releaseTexts.review.agree);
    });
    it('release removal names the folder, what the program wrote there and what stays; it needs its own click', () => {
        const confirm = vi.fn();
        const body = React.createElement(ReleaseRemoveBody, { plan: plan(), phase: null, confirm, cancel: () => {} });
        const page = html(body);
        expect(page).toContain('C:\\data\\ports\\fixture-release\\release'); expect(page).toContain(releaseTexts.remove.unrecordedTitle); expect(page).toContain('win/fixture-run.txt'); expect(page).toContain('Session logs');
        expect(confirm).not.toHaveBeenCalled();
        click(button(body, releaseTexts.remove.confirm));
        expect(confirm).toHaveBeenCalledOnce();
        const nothing = React.createElement(ReleaseRemoveBody, { plan: plan({ remove: { remove: null, keep: [] } }), phase: null, confirm, cancel: () => {} });
        expect(html(nothing)).toContain(releaseTexts.remove.nothing);
        expect(button(nothing, releaseTexts.remove.confirm).props.disabled).toBe(true);
    });
});

describe('port remove confirmation (P4.4)', () => {
    const body = (over: Partial<React.ComponentProps<typeof PortRemoveBody>> = {}) => React.createElement(PortRemoveBody, { running: false, phase: null, removeSaves: false, setRemoveSaves: vi.fn(), confirm: vi.fn(), cancel: vi.fn(), ...over });
    it('says what is deleted and what is kept, saves kept unless chosen', () => {
        const page = html(body());
        for (const line of [...itemTexts.portRemove.deletes, ...itemTexts.portRemove.keeps, itemTexts.portRemove.saves]) expect(page).toContain(line);
        expect(page).not.toContain('checked=""');
        const confirm = vi.fn();
        click(button(body({ confirm }), itemTexts.portRemove.confirm));
        expect(confirm).toHaveBeenCalledExactlyOnceWith(false);
        const withSaves = vi.fn();
        click(button(body({ confirm: withSaves, removeSaves: true }), itemTexts.portRemove.confirmSaves));
        expect(withSaves).toHaveBeenCalledExactlyOnceWith(true);
    });
    it('is off while a session runs', () => {
        const page = body({ running: true });
        expect(html(page)).toContain(itemTexts.portRemove.running);
        expect(button(page, itemTexts.portRemove.confirm).props.disabled).toBe(true);
    });
});

describe('one Review update per row, and routes that only open a step', () => {
    const rows = () => readUpdates(updatesFixture()).items;
    const row = (entry: string) => rows().find(item => item.entry === entry)!;
    it('maps each row to the first step of its flow', () => {
        expect(rowFlow(row('skycraft'))).toBe('update');
        expect(rowFlow(row('openmw'))).toBe('update');
        expect(rowFlow(row('openrct2'))).toBe('remove');
        expect(rowFlow(row('bo2rust'))).toBeNull();
        expect(rowFlow(row('openttd'))).toBeNull();
        const approve: UpdateItem = { ...row('openttd'), status: 'up-to-date', steps: [{ order: 1, command: 'release', args: ['approve', 'openttd', '--expect-plan', DIGEST, '--json'], what: '' }] };
        expect(rowFlow(approve)).toBe('approve');
        const interrupted: UpdateItem = { ...row('skycraft'), interrupted: true, steps: [{ order: 1, command: 'repair', args: ['skycraft', '--json'], what: '' }] };
        expect(rowFlow(interrupted)).toBe('repair');
    });
    it('a flow never comes with autoPlay, and leaving the page forgets it', () => {
        const opened = openPackage(startRoute('updates'), 'skycraft', true, 'update');
        expect(opened).toMatchObject({ page: 'package', autoPlay: false, flow: 'update' });
        expect(goBack(opened).flow).toBeNull();
        expect(openPage(opened, 'how-checks').flow).toBeNull();
        expect(openPackage(startRoute(), 'skycraft', true).autoPlay).toBe(true);
    });
    it('the flow effect only opens dialogs and steps: it calls no API itself', () => {
        const start = packageScreenSource.indexOf("// HX14: a link's flow opens its first step");
        const effect = packageScreenSource.slice(start, packageScreenSource.indexOf('});', start));
        expect(start).toBeGreaterThan(0);
        expect(effect).not.toMatch(/api\.(?!repair\b)|launch\(|\.actions\.|run\(/);
        expect(effect).toMatch(/setRemoveOpen\(true\)/);
    });
    it('the release card from a plan is a page, never a passthrough install', () => {
        const pkg = releasePackage(plan({ stage: 'approve' }));
        expect(pkg).toMatchObject({ release: true, kind: 'port', state: 'fresh', components: [], sha256: null });
        // Its hero has no game art: a port cover with no game renders the neutral placeholder.
        expect(() => renderToStaticMarkup(React.createElement(Cover, { games: pkg.games, port: true }))).not.toThrow();
        expect(packageScreenSource).toContain("port={pkg.kind === 'port' && !pkg.release}");
    });
});

describe('VA17: the new fixed strings carry no verdict word', () => {
    const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless'];
    const verdict = (value: string): string | null => banned.find(word => new RegExp(`\\b${word}\\b`, 'i').test(value)) ?? (/no capabilities/i.test(value) ? 'no capabilities' : null);
    it('checks every string of the release, port remove and update flow tables', () => {
        const all = [...checkStrings(releaseTexts), ...checkStrings(itemTexts.portRemove), ...checkStrings(itemTexts.updateFlow)];
        expect(all.length).toBeGreaterThan(80);
        for (const value of all) expect(verdict(value), value).toBeNull();
        expect(all).toContain('Approval is consent, not a safety verdict.');
    });
    it('control: the same check catches a verdict word', () => {
        expect(checkStrings({ ...releaseTexts, extra: 'Clean and safe' }).map(verdict).filter(Boolean)).toEqual(['safe']);
    });
});
