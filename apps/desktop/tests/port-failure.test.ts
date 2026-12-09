// A failed BO2Rust Play, Join or Test names the prerequisite that failed and offers the one step
// that fixes it (Prism's ordered launch steps, as an idea only). Unknown codes and failed builds,
// approvals or imports keep today's plain message. No CLI runs: fixtures and static markup only.
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { idleSession } from '../src/api/ports';
import { portDiagnosis, portChecks, type PortCheckId, type PortFixStep } from '../src/components/portFailure';
import { PortChecklist, PortFailureNotice, joinFailure, portFailure, portOutcome, type PortActions, type PortStepKey, type PortView } from '../src/components/PortSetup';
import { failureTexts } from '../src/components/setup/setupTexts';
import { checkStrings } from '../src/components/checks/checkFacts';
import type { PortStatus } from '../src/api/types';

const rev = '5211c776e89616b8694ce2e3301f390d29bb899d';
const outputs = [{ path: 'release/t6-session.exe', size: 1234567, sha256: 'a'.repeat(64) }, { path: 'release/t6-client.exe', size: 7654321, sha256: 'b'.repeat(64) }];
const status = (over: Partial<{ built: boolean; approved: boolean; complete: boolean }> = {}): PortStatus => ({
    package: 'bo2rust',
    content: { gameDir: 'D:\\Games\\Black Ops II', missing: [] },
    runtime: { rev, built: over.built ?? true, approved: over.approved ?? true, outputs, reports: {}, diffs: {} },
    prepared: { imported: true, complete: over.complete ?? true, seeded: true, digest: 'd'.repeat(64), dropped: [] },
    session: idleSession(),
    evidence: null,
});
const folders = { source: 'C:\\Users\\you\\Documents\\BO2Rust', gameDir: 'D:\\Games\\Black Ops II', assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };
const view = (over: Parameters<typeof status>[0] = {}): PortView => ({ status: status(over), folders });
const noop = () => {};
const actions: PortActions = { saveFolder: async () => {}, build: noop, approve: noop, importFolder: noop, play: noop, test: noop, stop: noop, home: noop, remove: noop };
/** The page after `kind` ended with `failure`, as usePortSetup holds it. */
function page(kind: 'hosting' | 'joining' | 'starting' | 'building', failure: string, options: { selected?: PortStepKey; open?: boolean; v?: PortView } = {}): string {
    const outcome = portOutcome(kind, failure);
    return renderToStaticMarkup(React.createElement(PortChecklist, {
        view: options.v ?? view(), phase: null, problem: outcome.problem, failure: outcome.problem ? portFailure(kind, failure) : null, notice: outcome.notice,
        selected: options.selected ?? 'play', onOpenStep: options.open === false ? undefined : noop, actions,
    }));
}
const button = (html: string, label: string) => {
    const match = new RegExp(`<button([^>]*)>${label}</button>`).exec(html);
    return match ? { disabled: /\bdisabled=""/.test(match[1]!) } : null;
};

describe('code → check → action', () => {
    const table: [string, PortCheckId, PortFixStep | null][] = [
        ['GAME_MISSING', 'files', 'files'], ['CONTENT_MISSING', 'files', 'files'], ['FOLDER_MISSING', 'files', 'files'],
        ['RUNTIME_MISSING', 'built', 'built'], ['RUNTIME_INVALID', 'built', 'built'], ['RUNTIME_CHANGED', 'built', 'built'],
        ['REV_MISMATCH', 'built', null], ['PROTOCOL_PROBE_FAILED', 'built', null], ['DIFFERENT_BUILD:protocol host=3 local=4', 'built', null],
        ['NATIVE_APPROVAL_REQUIRED', 'approved', 'approved'], ['APPROVAL_MISMATCH', 'approved', null], ['REVOKED_HASH', 'approved', null],
        ['PREPARED_MISSING', 'prepared', 'prepared'], ['PREPARED_INCOMPLETE', 'prepared', 'prepared'], ['PREPARED_INVALID', 'prepared', 'prepared'],
        ['PREPARED_CHANGED', 'prepared', 'prepared'], ['PREPARED_VERIFY_FAILED', 'prepared', 'prepared'], ['PREPARED_MISMATCH', 'prepared', 'prepared'],
        ['PORT_CONTRACT_DRIFT', 'prepared', 'prepared'], ['DIFFERENT_BUILD:mp_raid.ff', 'prepared', null],
        ['NO_LAN_ADDRESS', 'network', null], ['INVITE_INVALID', 'network', null], ['HOST_NOT_RUNNING', 'network', null], ['HOST_UNREACHABLE', 'network', null], ['LOCAL_NETWORK_BLOCKED', 'network', null],
        ['BAD_CODE', 'network', null], ['LOCKED_OUT', 'network', null], ['FULL', 'network', null], ['HOST_LEFT', 'network', null],
        ['ELEVATED_LAUNCH', 'start', null], ['SESSION_RUNNING', 'start', null], ['SERVER_EXITED', 'start', null], ['PROCESS_START', 'start', null],
        ['SESSION_FAILED', 'start', null], ['READINESS_TIMEOUT', 'start', null], ['READINESS_WORLD', 'start', null], ['IDENTITY_TIMEOUT', 'start', null], ['CANCELLED', 'start', null],
    ];
    it.each(table)('%s → %s, fix %s', (code, check, fix) => {
        const diagnosis = portDiagnosis(code);
        expect(diagnosis).toMatchObject({ check, fix });
        expect(diagnosis!.why.length).toBeGreaterThan(10);
        // The main line never shows a commit id or a hash.
        expect(diagnosis!.why).not.toMatch(/[0-9a-f]{8,}/);
    });
    it('reads the CLI form `CODE: message` the same way, protocol included', () => {
        expect(portDiagnosis('DIFFERENT_BUILD: protocol host=3 local=4')).toMatchObject({ check: 'built', fix: null });
        expect(portDiagnosis('NATIVE_APPROVAL_REQUIRED: Not approved: release/t6-client.exe (1 bytes, sha256 ' + 'b'.repeat(64) + ')')).toMatchObject({ check: 'approved', fix: 'approved' });
    });
    it('does not name an unknown code, OTHER or an Object.prototype member', () => {
        for (const code of ['SERVER_NOT_READY', 'OTHER', 'CLI_FAILED', '__proto__', 'constructor', 'toString', '']) expect(portDiagnosis(code), code).toBeNull();
        expect(portDiagnosis(null)).toBeNull();
    });
    it('diagnoses only Play, Join and Test; a failed build, approval or import keeps its own text', () => {
        expect(portFailure('hosting', 'GAME_MISSING: no folder (CLI exit 1)')).toEqual({ diagnosis: expect.objectContaining({ check: 'files' }), detail: 'GAME_MISSING: no folder' });
        for (const kind of ['building', 'approving', 'importing', 'stopping', 'removing'] as const) expect(portFailure(kind, 'GAME_MISSING: no folder'), kind).toBeNull();
        expect(portFailure('starting', null)).toBeNull();
    });
    it('reads a join failure ID that port-status recorded', () => {
        const session = { ...idleSession(), id: 's-1', kind: 'join' as const, join: { state: 'failed' as const, failure: 'HOST_UNREACHABLE' } };
        expect(joinFailure(session)).toEqual({ diagnosis: expect.objectContaining({ check: 'network', fix: null }), detail: 'HOST_UNREACHABLE' });
        expect(joinFailure({ ...session, running: true })).toBeNull();
        expect(joinFailure({ ...session, join: { state: 'failed', failure: 'NOT_A_REAL_ID' } })).toBeNull();
        // The argument is the other PC's text: Details shows the ID alone.
        const remote = joinFailure({ ...session, join: { state: 'failed', failure: 'DIFFERENT_BUILD:' + 'x'.repeat(120) + '<b>' } });
        expect(remote?.detail).toBe('DIFFERENT_BUILD');
        expect(remote?.diagnosis.why).not.toContain('<b>');
    });
    it('lists the checks in launch order, each with a plain name, and no verdict word', () => {
        expect(portChecks.map(check => failureTexts.checks[check])).toEqual(['Game files', 'Runtime built', 'Runtime approved', 'Game data imported and checked', 'Network', 'Game start']);
        const banned = /\b(safe|clean|clear|verified|trusted|malware|virus|ok|pass|passed|secure|harmless)\b/i;
        for (const value of checkStrings(failureTexts)) expect(value, value).not.toMatch(banned);
    });
});

describe('the failure notice on the page', () => {
    it('names the check, says why, offers one action and keeps the CLI text under Details', () => {
        const html = page('hosting', 'NATIVE_APPROVAL_REQUIRED: Not approved: release/t6-client.exe (7654321 bytes, sha256 ' + 'b'.repeat(64) + ') (CLI exit 1)');
        expect(html).toContain('Failed check: Runtime approved');
        expect(html).toContain(failureTexts.why.approvalRequired);
        expect(button(html, 'Review approval')).toEqual({ disabled: false });
        expect(html).toMatch(/<details class="disclosure"><summary>Details<\/summary><p><code>NATIVE_APPROVAL_REQUIRED: Not approved: [^<]*b{64}\)<\/code><\/p><\/details>/);
        // The main lines carry no hash: it is only inside Details.
        expect(html.split('<details')[0]).not.toContain('b'.repeat(64));
    });
    it.each([
        ['GAME_MISSING: no folder', 'Locate game files'],
        ['RUNTIME_CHANGED: release/t6-client.exe changed', 'Build again'],
        ['PREPARED_VERIFY_FAILED: mp_raid/scene.json differs', 'Re-import game data'],
    ])('%s offers %s', (failure, label) => {
        expect(button(page('joining', failure), label)).toEqual({ disabled: false });
    });
    it.each([
        ['SERVER_EXITED', 'The game server closed before the launcher could finish starting the game.'],
        ['PROCESS_START', 'The launcher could not start a game process.'],
    ])('summarizes local %s without the raw CLI message', (code, reason) => {
        const raw = `${code}: /private/session/stderr.log --token hidden-session-key (CLI exit 137)`;
        const html = page('starting', raw);
        expect(html).toContain('Last launch failed');
        expect(html).toContain(reason);
        expect(html).toContain(`<code>${code}</code>`);
        expect(html).not.toMatch(/stderr|--token|hidden-session-key|137/);
        expect(portOutcome('starting', raw)).toMatchObject({ problem: { code, text: reason } });
    });
    it('does not classify an explicit stop or an idle view as a crash', () => {
        expect(portOutcome('starting', 'STOPPED: Requested by the user')).toEqual({
            notice: 'Launch stopped before the game was ready.', problem: null,
        });
        expect(portOutcome('stopping', null)).toEqual({ notice: 'Stopped.', problem: null });
        expect(portFailure('starting', null)).toBeNull();
        expect(page('starting', 'STOPPED: Requested by the user')).not.toContain('Last launch failed');
    });
    it('a failure with no fix shows its line and no action', () => {
        const html = page('hosting', 'ELEVATED_LAUNCH: Port launch refused: nosblox is elevated. (CLI exit 1)');
        expect(html).toContain('Failed check: Game start');
        expect(html).toContain(failureTexts.why.elevated);
        for (const label of Object.values(failureTexts.actions)) expect(button(html, label), label).toBeNull();
    });
    it('an unknown code keeps exactly today’s plain notice', () => {
        const html = page('starting', 'SERVER_NOT_READY: the server did not say it was ready within 60 seconds (CLI exit 1)');
        expect(html).toContain('<div class="notice error" role="alert"><p>The server did not say it was ready within 60 seconds</p></div>');
        expect(html).not.toContain('Failed check');
    });
    it('a failed build is not diagnosed as a launch', () => {
        const html = page('building', 'BUILD_FAILED: cargo exited 101');
        expect(html).toContain('<div class="notice error" role="alert"><p>Cargo exited 101</p></div>');
        expect(html).not.toContain('Failed check');
    });
    it('without onOpenStep the notice shows no action', () => {
        const html = renderToStaticMarkup(React.createElement(PortFailureNotice, { text: 'x', failure: portFailure('hosting', 'GAME_MISSING: no folder') }));
        expect(html).toContain('Failed check: Game files');
        expect(button(html, 'Locate game files')).toBeNull();
    });
});

describe('the action opens a step that can fix it', () => {
    it('Re-import game data: the prepared step offers Import although the receipt reads complete', () => {
        const html = page('hosting', 'PREPARED_VERIFY_FAILED: mp_raid/scene.json differs (CLI exit 1)', { selected: 'prepared' });
        expect(html).toContain(failureTexts.importAgain);
        expect(html).toContain('>Import</button>');
        expect(html).not.toContain('It matches your Black Ops 2 files.');
        // Already on the step: no button to open it again.
        expect(button(html, 'Re-import game data')).toBeNull();
    });
    it('Build again: the build step offers Build again although it reads built', () => {
        const html = page('starting', 'RUNTIME_CHANGED: release/t6-client.exe changed since it was built', { selected: 'built' });
        expect(button(html, 'Build again')).toEqual({ disabled: false });
        expect(html).not.toContain('is built.');
    });
    it('Review approval: the approval step shows the files and Agree once status says not approved', () => {
        const html = page('hosting', 'NATIVE_APPROVAL_REQUIRED: Not approved (CLI exit 1)', { selected: 'approved', v: view({ approved: false }) });
        expect(html).toContain('release/t6-client.exe');
        expect(button(html, 'Review approval')).toBeNull();
    });
    it('Locate game files: the files step keeps its folder field', () => {
        const html = page('hosting', 'GAME_MISSING: no folder (CLI exit 1)', { selected: 'files' });
        expect(html).toContain('Change folder');
    });
    it('without a failure, a done step reads as before', () => {
        const html = renderToStaticMarkup(React.createElement(PortChecklist, { view: view(), phase: null, problem: null, notice: '', selected: 'prepared', actions }));
        expect(html).toContain('It matches your Black Ops 2 files.');
        expect(html).not.toContain('>Import</button>');
    });
});
