import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DIAG_BATCH, DIAG_FLUSH_MS, DIAG_QUEUE, action, errorCode, flushDiag, inlineError, nav, newOp, pendingDiag, record, redactText, resetDiag, setDiagSink, state, toast, uiError, watchErrors, type DiagRecord } from '../src/diag';
import { TauriApi } from '../src/api/tauri';
import { MockApi } from '../src/api/mock';

// docs/design/diagnostics.md 4.8 and 6: the window's records, batched to `diag_ui`, never with secrets.
const nsec = 'nsec1' + 'q'.repeat(58);
const privateHex = 'ab'.repeat(32);
const joinCode = '7K3M9PQRSTVWXYZ0ABCD';

beforeEach(() => { resetDiag(); });
afterEach(() => { resetDiag(); vi.useRealTimers(); vi.unstubAllGlobals(); });

describe('window diagnostics', () => {
    it('makes one env-safe op per action and records it with the button and invite', () => {
        const first = newOp(); const second = newOp();
        expect(first).toMatch(/^ui-[0-9a-f]+-[0-9a-f]+-\d+$/); expect(first).not.toBe(second);
        expect(first.length).toBeLessThanOrEqual(96);
        const op = action('accept', { page: 'together', corr: '8b'.repeat(16), package: 'bo2rust' });
        expect(pendingDiag().at(-1)).toEqual({ ev: 'ui.action', op, corr: '8b'.repeat(16), name: 'accept', page: 'together', package: 'bo2rust' });
        // A correlation ID that is not one is dropped.
        action('x', { corr: 'not an id!' });
        expect(pendingDiag().at(-1)!.corr).toBeUndefined();
    });
    it('batches records: one send after the flush time, or at once when a batch is full', () => {
        vi.useFakeTimers();
        const sink = vi.fn();
        setDiagSink(sink);
        nav('home', 'together'); toast('Invite sent.', 'success'); state({ page: 'bo2rust', phase: 'hosting' });
        expect(sink).not.toHaveBeenCalled();
        vi.advanceTimersByTime(DIAG_FLUSH_MS);
        expect(sink).toHaveBeenCalledOnce();
        expect((sink.mock.calls[0]![0] as DiagRecord[]).map(r => r.ev)).toEqual(['ui.nav', 'ui.toast', 'ui.state']);
        expect(pendingDiag()).toHaveLength(0);
        for (let n = 0; n < DIAG_BATCH + 3; n++) nav('a', `b${n}`);
        expect(sink).toHaveBeenCalledTimes(2);
        expect((sink.mock.calls[1]![0] as DiagRecord[])).toHaveLength(DIAG_BATCH);
        vi.advanceTimersByTime(DIAG_FLUSH_MS);
        expect((sink.mock.calls[2]![0] as DiagRecord[])).toHaveLength(3);
    });
    it('keeps records until a sink is set, at most the queue size, and never throws from a failing sink', () => {
        for (let n = 0; n < DIAG_QUEUE + 10; n++) nav('a', `b${n}`);
        expect(pendingDiag()).toHaveLength(DIAG_QUEUE);
        expect(pendingDiag()[0]!.to).toBe('b10');
        setDiagSink(() => { throw new Error('IPC gone'); });
        expect(() => flushDiag()).not.toThrow();
        setDiagSink(() => Promise.reject(new Error('IPC gone')));
        nav('x', 'y');
        expect(() => flushDiag()).not.toThrow();
    });
    it('never sends secret fields or secret-looking text', () => {
        record('ui.toast', { text: `pasted ${nsec} and ${privateHex}`, token: 'lobby-token', nsec_value: nsec, password: 'pw', code: joinCode, kind: 'error' });
        record('ui.action', { name: 'Connect', uri: 'bunker://abc?secret=xyz', invoice: 'lnbc1xyz', note: 'nostr+walletconnect://w' });
        const sent = JSON.stringify(pendingDiag());
        for (const secret of [nsec, privateHex, 'lobby-token', 'pw"', joinCode, 'secret=xyz', 'lnbc1xyz', 'walletconnect']) expect(sent).not.toContain(secret);
        expect(pendingDiag()[0]).toEqual({ ev: 'ui.toast', text: 'pasted [redacted] and [hex]', kind: 'error' });
        expect(pendingDiag()[1]!.uri).toBe('[redacted]');
        // Error codes stay; long values are clipped; control characters go.
        toast('SIGNAL_FLOW: This invite does not exist.', 'error');
        expect(pendingDiag().at(-1)).toMatchObject({ ev: 'ui.toast', lvl: 'warn', code: 'SIGNAL_FLOW' });
        expect(redactText('x'.repeat(1000)).length).toBeLessThanOrEqual(401);
        expect(redactText('a\nb')).toBe('a b');
        expect(redactText(`id ${'8b'.repeat(16)}`)).toBe(`id ${'8b'.repeat(16)}`);
        expect(errorCode('PORT_BUSY: wait')).toBe('PORT_BUSY'); expect(errorCode('Invite sent.')).toBeUndefined();
    });
    it('sends an error at once and records inline errors as toasts of their own kind', () => {
        vi.useFakeTimers();
        const sink = vi.fn(); setDiagSink(sink);
        nav('a', 'b'); uiError('crash');
        expect(sink).toHaveBeenCalledOnce();
        expect((sink.mock.calls[0]![0] as DiagRecord[]).map(r => r.ev)).toEqual(['ui.nav', 'ui.error']);
        inlineError('invites', ''); expect(pendingDiag()).toHaveLength(0);
        inlineError('invites', 'RELAY_RATE_LIMITED: try again soon');
        expect(pendingDiag()).toEqual([{ ev: 'ui.toast', lvl: 'warn', text: 'RELAY_RATE_LIMITED: try again soon', kind: 'inline-error', place: 'invites', code: 'RELAY_RATE_LIMITED' }]);
    });
    it('records uncaught errors and unhandled rejections', () => {
        const listeners: Record<string, (event: unknown) => void> = {};
        watchErrors({ addEventListener: ((name: string, listener: (event: unknown) => void) => { listeners[name] = listener; }) as Window['addEventListener'] });
        listeners.error!({ message: 'boom', filename: 'C:/app/assets/index.js', lineno: 3, colno: 9 });
        listeners.unhandledrejection!({ reason: new Error('lost') });
        expect(pendingDiag()).toEqual([
            { ev: 'ui.error', lvl: 'error', message: 'boom', source: 'window.onerror', file: 'index.js', line: '3', column: '9' },
            { ev: 'ui.error', lvl: 'error', message: 'lost', source: 'unhandledrejection' },
        ]);
        expect(() => watchErrors(undefined)).not.toThrow();
        uiError('x'); expect(pendingDiag().at(-1)!.lvl).toBe('error');
    });
});

describe('diagOp reaches the backend commands (additive)', () => {
    function host() {
        const invoke = vi.fn(async (command: string) => {
            if (command === 'port_switch') return { package: 'bo2rust', sessionId: 's', op: 'home', state: 'admitted', server: '192.168.1.20:4567' };
            if (command === 'port_stop') return { package: 'bo2rust', stopped: true, exits: [] };
            if (command === 'diag_ui') return 1;
            return {};
        });
        vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} } } });
        return { api: new TauriApi(), invoke };
    }
    it('adds diagOp only when an action gives one; calls without one keep their exact arguments', async () => {
        const { api, invoke } = host();
        await api.switchPort('bo2rust', 'home');
        await api.switchPort('bo2rust', 'home', 'ui-1-2-3');
        await api.stopPort('bo2rust', 'ui-1-2-4');
        await api.respondInvite('3'.repeat(32), true, 'ui-1-2-5');
        await api.revokeInvite('2'.repeat(32));
        await api.sendInvite('a'.repeat(64), 'bo2rust', undefined, 'ui-1-2-6');
        expect(invoke.mock.calls.map(call => [call[0], (call as unknown[])[1]])).toEqual([
            ['port_switch', { package: 'bo2rust', op: 'home' }],
            ['port_switch', { package: 'bo2rust', op: 'home', diagOp: 'ui-1-2-3' }],
            ['port_stop', { package: 'bo2rust', diagOp: 'ui-1-2-4' }],
            ['invite_respond', { inviteId: '3'.repeat(32), accept: true, diagOp: 'ui-1-2-5' }],
            ['invite_revoke', { inviteId: '2'.repeat(32) }],
            ['invite_send', { friend: 'a'.repeat(64), packageId: 'bo2rust', note: undefined, diagOp: 'ui-1-2-6' }],
        ]);
    });
    it('sends batches to diag_ui and swallows its failure', async () => {
        const { api, invoke } = host();
        await api.sendDiag([{ ev: 'ui.nav', from: 'home', to: 'together' }]);
        expect(invoke).toHaveBeenLastCalledWith('diag_ui', { records: [{ ev: 'ui.nav', from: 'home', to: 'together' }] });
        invoke.mockRejectedValueOnce('IPC gone');
        await expect(api.sendDiag([])).resolves.toBeUndefined();
    });
    it('the mock API accepts the same optional op', async () => {
        const api = new MockApi(0);
        api.setPortScenario('ready');
        await api.hostPort('bo2rust', { confirmed: true, diagOp: 'ui-1-2-7' });
        await expect(api.switchPort('bo2rust', 'home', 'ui-1-2-8')).resolves.toMatchObject({ op: 'home' });
        await expect(api.stopPort('bo2rust', 'ui-1-2-9')).resolves.toMatchObject({ stopped: true });
    });
});
