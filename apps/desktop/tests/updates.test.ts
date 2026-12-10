import React, { isValidElement, type ReactElement } from 'react';
import updatesSource from '../src/screens/UpdatesScreen.tsx?raw';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { readUpdates, stepLabel, updateTexts } from '../src/api/updates';
import { updatesFixture } from '../src/api/fixtures';
import { updateStatuses, type UpdateItem, type UpdatesReport } from '../src/api/types';
import { UpdateRow, UpdatesContent } from '../src/screens/UpdatesScreen';
import { MyGamesContent } from '../src/screens/CatalogScreens';
/** RIGHT-TO-LEFT OVERRIDE, built at run time so the source stays plain. */
const RLO = String.fromCodePoint(0x202e);
import { backTarget, goBack, goTo, openPage, startRoute } from '../src/router';
// HX14: the Updates view reads `nosblox updates --json` and links into the item page's flows.

afterEach(() => { vi.unstubAllGlobals(); vi.restoreAllMocks(); });
type Element = ReactElement<Record<string, unknown>>;
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    const own = typeof node.type === 'function' ? elements((node.type as (props: unknown) => unknown)(node.props)) : [];
    return [node, ...own, ...elements(node.props.children)];
}
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return typeof node.type === 'function' ? text((node.type as (props: unknown) => unknown)(node.props)) : text(node.props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const buttons = (node: unknown) => elements(node).filter(el => el.type === 'button');
const decode = (html: string) => html.replaceAll('&#x27;', "'").replaceAll('&quot;', '"').replaceAll('&amp;', '&');
const report = (): UpdatesReport => readUpdates(updatesFixture());
const item = (status: UpdateItem['status']) => report().items.find(row => row.status === status)!;

describe('readUpdates', () => {
    it('reads every status of the CLI JSON with versions, steps, pending releases and the revocation', () => {
        const rows = report().items;
        expect([...new Set(rows.map(row => row.status))].sort()).toEqual([...updateStatuses].sort());
        // A pinned release set-up is named as one, so its row opens the release steps.
        expect(rows.filter(row => row.release).map(row => row.entry)).toEqual(['openttd', 'openrct2', 'openmw']);
        const update = item('update-available');
        expect(update).toMatchObject({ entry: 'skycraft', title: 'SkyCraft', installedVersion: '0.1.1', listedVersion: '0.1.2', interrupted: false, revocationReason: null });
        expect(update.changedArtifacts).toEqual([{ id: 'skycraft', filename: null, previousSha256: '1a'.repeat(32), sha256: '2b'.repeat(32) }]);
        expect(update.steps.map(step => step.command)).toEqual(['uninstall', 'plan', 'install']);
        expect(item('update-pending-review').pendingVersions).toEqual(['15.1']);
        expect(item('installed-pin-revoked').revocationReason).toBe('Example reason: the archive was replaced upstream.');
        expect(item('installed-pin-revoked').revocationScope).toEqual({ kind: 'release' });
        // A port's rev stands in for a missing version.
        expect(item('up-to-date')).toMatchObject({ installedVersion: 'd60deaa7', listedVersion: '0.4.0' });
        expect(item('installed-pin-unknown')).toMatchObject({ title: null, listedVersion: null, steps: [] });
    });
    it('never shows a status it does not know as up to date', () => {
        const value = updatesFixture() as { items: Record<string, unknown>[] };
        value.items[1]!.status = 'up-to-date-and-more';
        expect(readUpdates(value).items[1]!.status).toBe('installed-pin-unknown');
    });
    it('previews recorded candidate pins without exposing paths or inferring file and settings changes', () => {
        const value = updatesFixture() as { items: Record<string, unknown>[] };
        value.items[0]!.changed_artifacts = [
            { id: 'listed', filename: 'fixture.zip', previous_sha256: '1a'.repeat(32), sha256: '2b'.repeat(32) },
            { id: 'not-named', filename: 'C:\\private\\fixture.zip', sha256: '3c'.repeat(32) },
            { id: 'invalid', filename: 'invalid-fixture.zip', previous_sha256: null, sha256: 'bad' },
            { id: 'unchanged', previous_sha256: '4d'.repeat(32), sha256: '4d'.repeat(32) },
        ];
        const [update] = readUpdates(value).items;
        const html = renderToStaticMarkup(React.createElement(UpdateRow, { item: update!, openable: true, open: () => {} }));
        expect(html).toContain(updateTexts.artifactScope);
        expect(html).toContain('fixture.zip');
        expect(html).toContain('1a'.repeat(32));
        expect(html).toContain('2b'.repeat(32));
        expect(html).toContain('not-named');
        expect(html).not.toMatch(/invalid-fixture|unchanged|C:\\private/);
        value.items[0]!.status = 'update-pending-review';
        expect(readUpdates(value).items[0]!.changedArtifacts).toEqual([]);
    });
    it('attributes a revoked file only to a canonical hash recorded for the same installed row', () => {
        const value = updatesFixture() as { items: Record<string, unknown>[] };
        const revoked = value.items.find(row => row.status === 'installed-pin-revoked')!;
        const hash = '5e'.repeat(32);
        const read = () => readUpdates(value).items.find(row => row.entry === revoked.entry)!;
        const html = () => renderToStaticMarkup(React.createElement(UpdateRow, { item: read(), openable: true, open: () => {} }));
        revoked.revocation = { sha256: hash, reason: 'A recorded archive was withdrawn.' };
        expect(read().revocationScope).toEqual({ kind: 'hash', sha256: hash });
        expect(html()).toContain(`<code>${hash}</code>`);
        expect(html()).toContain('A recorded archive was withdrawn.');
        for (const wrong of ['6a'.repeat(32), hash.toUpperCase(), 'bogus']) {
            revoked.revocation = { sha256: wrong, reason: 'An unbound reason.' };
            expect(read().revocationScope).toBeUndefined();
            expect(html()).not.toContain(updateTexts.revokedHash);
            expect(html()).not.toContain(updateTexts.revokedRelease);
        }
        revoked.revocation = { sha256: hash, reason: 'Stale revocation metadata.' };
        revoked.status = 'up-to-date';
        expect(html()).not.toContain('Stale revocation metadata.');
        expect(html()).not.toContain(updateTexts.revokedHash);
    });
    it('keeps steps in their order and escapes control and direction characters from the JSON', () => {
        const value = updatesFixture() as { items: Record<string, unknown>[] };
        const steps = value.items[0]!.steps as { order: number }[];
        value.items[0]!.steps = [steps[2], steps[0], steps[1]];
        value.items[0]!.title = `Sky${RLO}craft\n`;
        const row = readUpdates(value).items[0]!;
        expect(row.steps.map(step => step.order)).toEqual([1, 2, 3]);
        expect(row.title).toBe('Sky\\u{202E}craft\\u{A}');
    });
    it('refuses JSON that is not nosblox-updates/v1, rather than showing an empty list', () => {
        for (const value of [null, {}, { schema: 'nosblox-updates/v2', items: [] }, { schema: 'nosblox-updates/v1', items: 'none' }])
            expect(() => readUpdates(value)).toThrow(/^UPDATES_JSON:/);
        expect(readUpdates({ schema: 'nosblox-updates/v1', catalog: false, items: [{ status: 'up-to-date' }] })).toEqual({ catalog: false, items: [] });
    });
    it('names each known step plainly and falls back to the CLI sentence for an unknown one', () => {
        expect(stepLabel({ order: 1, command: 'release', args: ['approve', 'x'], what: 'raw' })).toBe(updateTexts.steps['release approve']);
        expect(stepLabel({ order: 1, command: 'repair', args: [], what: 'raw' })).toBe(updateTexts.steps.repair);
        expect(stepLabel({ order: 1, command: 'future', args: [], what: 'Do the future step.' })).toBe('Do the future step.');
        expect(stepLabel({ order: 1, command: 'constructor', args: [], what: '' })).toBe('constructor');
    });
});

describe('Updates wording (hub-redesign.md 4.3)', () => {
    const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless', 'certified', 'guaranteed', 'sandboxed', 'virus-free', 'malware-free'];
    const strings = (value: unknown): string[] => typeof value === 'string' ? [value] : typeof value === 'function' ? [String((value as (...args: unknown[]) => unknown)(1, 'x'))]
        : value && typeof value === 'object' ? Object.values(value).flatMap(strings) : [];
    const verdicts = (all: string[]) => all.filter(entry => banned.some(word => new RegExp(`\\b${word}\\b`, 'i').test(entry)));
    it('carries no verdict word in any fixed string', () => {
        const all = strings(updateTexts);
        expect(all.length).toBeGreaterThan(30);
        expect(verdicts(all)).toEqual([]);
    });
    it('control: a verdict word added to the table, or to a status, is caught by the same check', () => {
        expect(verdicts(strings({ ...updateTexts, extra: 'Matches and is safe' }))).toEqual(['Matches and is safe']);
        expect(verdicts(strings({ status: { x: { label: 'Verified', description: 'Looks OK' } } }))).toEqual(['Verified', 'Looks OK']);
    });
});

describe('the API', () => {
    it('the mock returns all five statuses, an empty list and an error through the same reader', async () => {
        const api = new MockApi(0);
        expect((await api.getUpdates()).items).toHaveLength(6);
        api.setScenario('fresh', 'empty');
        expect(await api.getUpdates()).toEqual({ catalog: true, items: [] });
        api.setScenario('fresh', 'error');
        await expect(api.getUpdates()).rejects.toThrow('Could not load');
    });
    it('the desktop app calls only the read-only updates_list command, with no arguments', async () => {
        const invoke = vi.fn(async () => updatesFixture());
        vi.stubGlobal('window', { __TAURI__: { core: { invoke } } });
        expect((await new TauriApi().getUpdates()).items).toHaveLength(6);
        expect(invoke).toHaveBeenCalledTimes(1);
        expect(invoke).toHaveBeenCalledWith('updates_list', undefined);
    });
    it('keeps a host error verbatim', async () => {
        vi.stubGlobal('window', { __TAURI__: { core: { invoke: vi.fn(async () => { throw 'NOT_LISTED: registry/catalog must be a folder (CLI exit 1)'; }) } } });
        await expect(new TauriApi().getUpdates()).rejects.toThrow('NOT_LISTED: registry/catalog must be a folder (CLI exit 1)');
    });
});

describe('UpdatesContent', () => {
    const ready = (data: UpdatesReport, openable: string[] = ['skycraft', 'bo2rust']) => ({ status: 'ready' as const, data: { report: data, openable } });
    const view = (data: UpdatesReport, open = vi.fn(), openable?: string[]) => React.createElement(UpdatesContent, { load: ready(data, openable), retry: () => {}, open, back: () => {}, backLabel: 'My games' });
    it('shows one row per item with its status wording, versions and plain steps', () => {
        const html = decode(renderToStaticMarkup(view(report())));
        for (const status of updateStatuses) expect(html).toContain(updateTexts.status[status].label);
        expect(html).toContain(updateTexts.status['update-available'].description);
        expect(html).toContain('0.1.1'); expect(html).toContain('0.1.2');
        for (const step of ['uninstall', 'plan', 'install', 'release remove'] as const) expect(html).toContain(updateTexts.steps[step]);
        expect(html).toContain(updateTexts.revokedReason('Example reason: the archive was replaced upstream.'));
        expect(html).toContain('example-old-mod is not in the nosblox catalog.');
        expect(html).toContain(updateTexts.route);
        expect(html).not.toMatch(/--json|--expect-plan|--approve/);
    });
    it('links only into the item page, at the right step, only for entries this app can open, and never acts itself', () => {
        const open = vi.fn();
        const tree = view(report(), open);
        const labels = buttons(tree).map(text);
        // One button per row it can open: the update's first step, a removal, or the page itself.
        // Pinned releases open through their plan even though the catalog listing has no card for them.
        expect(labels).toEqual(['← My games', updateTexts.flows.update, updateTexts.openEntry('BO2Rust'), updateTexts.openEntry('OpenTTD'), updateTexts.flows.remove, updateTexts.flows.update]);
        const click = (label: string, at = 0) => (buttons(tree).filter(el => text(el) === label)[at]!.props.onClick as () => void)();
        click(updateTexts.flows.update);
        expect(open).toHaveBeenLastCalledWith('skycraft', 'update');
        click(updateTexts.flows.remove);
        expect(open).toHaveBeenLastCalledWith('openrct2', 'remove');
        click(updateTexts.flows.update, 1);
        expect(open).toHaveBeenLastCalledWith('openmw', 'update');
        click(updateTexts.openEntry('BO2Rust'));
        expect(open).toHaveBeenLastCalledWith('bo2rust', null);
        expect(open).toHaveBeenCalledTimes(4);
        const html = decode(renderToStaticMarkup(tree));
        // Every step listed now has a flow on its page: neither gap note appears.
        expect(html).not.toContain(updateTexts.someNoFlow);
        expect(html).not.toContain(updateTexts.noFlow);
        expect(html).toContain(updateTexts.flowNote);
    });
    it('a port update opens its first step (remove) on the item page; an unknown step still says so', () => {
        const port = { ...item('update-available'), entry: 'bo2rust', title: 'BO2Rust', steps: [
            { order: 1, command: 'remove', args: ['bo2rust', '--json'], what: '' },
            { order: 2, command: 'prepare', args: ['bo2rust', '--json'], what: '' },
        ] };
        const open = vi.fn();
        const row = React.createElement(UpdateRow, { item: port, openable: true, open });
        const html = decode(renderToStaticMarkup(row));
        expect(html).not.toContain(updateTexts.someNoFlow); expect(html).toContain(updateTexts.flows.update);
        (buttons(row).find(el => text(el) === updateTexts.flows.update)!.props.onClick as () => void)();
        expect(open).toHaveBeenCalledExactlyOnceWith('bo2rust', 'update');
        const future = { ...port, steps: [...port.steps, { order: 3, command: 'future', args: [], what: 'A later step.' }] };
        expect(decode(renderToStaticMarkup(React.createElement(UpdateRow, { item: future, openable: true, open })))).toContain(updateTexts.someNoFlow);
        // A first step this build does not know opens no flow: the plain page link instead.
        const unknown = { ...port, steps: [{ order: 1, command: 'future', args: [], what: 'A later step.' }] };
        expect(buttons(React.createElement(UpdateRow, { item: unknown, openable: true, open })).map(text)).toEqual([updateTexts.openEntry('BO2Rust')]);
    });
    it('the screen reads only: its API calls are getUpdates and listCatalog', () => {
        expect([...new Set([...updatesSource.matchAll(/\bapi\.(\w+)/g)].map(match => match[1]))].sort()).toEqual(['getUpdates', 'listCatalog']);
    });
    it('says when nothing is installed, when there is no catalog, and when a change was interrupted', () => {
        expect(decode(renderToStaticMarkup(view({ catalog: true, items: [] })))).toContain(updateTexts.empty);
        expect(decode(renderToStaticMarkup(view({ catalog: false, items: [] })))).toContain(updateTexts.noCatalog);
        const interrupted = { ...item('update-available'), interrupted: true, steps: [{ order: 1, command: 'repair', args: ['skycraft', '--json'], what: '' }] };
        const html = decode(renderToStaticMarkup(React.createElement(UpdateRow, { item: interrupted, openable: true, open: () => {} })));
        expect(html).toContain(updateTexts.interrupted); expect(html).toContain(updateTexts.steps.repair);
    });
    it('shows the load error with Retry', () => {
        const html = renderToStaticMarkup(React.createElement(UpdatesContent, { load: { status: 'error', message: 'UPDATES_JSON: nosblox could not read the list of updates.' }, retry: () => {}, open: () => {}, back: () => {}, backLabel: 'My games' }));
        expect(html).toContain('role="alert"'); expect(html).toContain('UPDATES_JSON'); expect(html).toContain('Retry');
    });
});

describe('route', () => {
    it('opens from My games, goes back there, and a review URL starts with My games behind it', () => {
        const games = goTo(startRoute(), 'games');
        const updates = openPage(games, 'updates');
        expect(updates.page).toBe('updates'); expect(backTarget(updates)).toBe('games');
        expect(goBack(updates).page).toBe('games');
        expect(backTarget(startRoute('updates'))).toBe('games');
    });
    it('My games offers the Updates button when given one', () => {
        const updates = vi.fn();
        const tree = React.createElement(MyGamesContent, { load: { status: 'ready', data: { catalog: [], games: [] } }, retry: () => {}, open: () => {}, updates });
        const button = buttons(tree).find(el => text(el) === updateTexts.open)!;
        (button.props.onClick as () => void)();
        expect(updates).toHaveBeenCalledOnce();
    });
});
