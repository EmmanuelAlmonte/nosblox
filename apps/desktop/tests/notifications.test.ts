import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { MAX_TOASTS, Toast, pushToast, type ToastItem } from '../src/App';
import { backgroundResult } from '../src/screens/PackageScreen';

const toast = (tone: 'success' | 'info' | 'error') => renderToStaticMarkup(React.createElement(Toast, { message: 'Example', tone, dismiss: () => {} }));
describe('window notifications', () => {
    it.each([['success', 'status', '✓'], ['info', 'status', 'i'], ['error', 'alert', '!']] as const)('%s toasts have their own look and announcement', (tone, role, icon) => {
        const html = toast(tone);
        expect(html).toContain(`class="global-toast toast-${tone}"`);
        expect(html).toContain(`role="${role}"`);
        expect(html).toContain(`<span class="toast-icon" aria-hidden="true">${icon}</span>`);
        expect(html).toContain('aria-label="Dismiss notification"');
    });
    it('shows a repeat count only for a repeated message', () => {
        const counted = renderToStaticMarkup(React.createElement(Toast, { message: 'Example', tone: 'error', dismiss: () => {}, count: 4 }));
        expect(counted).toContain('<span class="toast-count" aria-label="4 times">×4</span>');
        expect(toast('error')).not.toContain('toast-count');
    });
});
describe('operations that finish after their package screen closed', () => {
    it.each(['install', 'launch', 'uninstall', 'repair'] as const)('reports a failed %s as an error', operation => {
        expect(backgroundResult('SkyCraft', operation, { error: 'The game is running.' }))
            .toEqual({ message: `Couldn’t ${operation} SkyCraft. The game is running.`, tone: 'error' });
    });
    it('reports a rolled-back install as an error, not a success', () => {
        expect(backgroundResult('SkyCraft', 'install', { last: { state: 'rolled-back', message: 'Rolled back', percent: 100 } }))
            .toEqual({ message: 'Couldn’t install SkyCraft. Every change was rolled back.', tone: 'error' });
    });
    // The real API ends install with 'installed', uninstall with 'restored', repair with either (src/api/tauri.ts).
    it.each([['install', 'installed', 'SkyCraft is installed.'], ['uninstall', 'restored', 'SkyCraft is uninstalled.'],
        ['repair', 'installed', 'Repair of SkyCraft finished.'], ['repair', 'restored', 'Repair of SkyCraft finished.']] as const)('confirms a %s that ended %s', (operation, state, message) => {
        expect(backgroundResult('SkyCraft', operation, { last: { state, message: '', percent: 100 } })).toEqual({ message, tone: 'success' });
    });
    it.each([['install', 'verifying'], ['uninstall', 'installed'], ['uninstall', 'restoring'], ['repair', 'checking']] as const)('never claims a %s succeeded from a %s final state', (operation, state) => {
        expect(backgroundResult('SkyCraft', operation, { last: { state, message: '', percent: 50 } }))
            .toEqual({ message: `The ${operation} of SkyCraft ended without confirming success. Open SkyCraft to check its state.`, tone: 'info' });
    });
    it('never claims success from an empty progress stream', () => {
        expect(backgroundResult('SkyCraft', 'install', { last: null })?.tone).toBe('info');
    });
    it('stays quiet when a launch session ends normally', () => {
        expect(backgroundResult('SkyCraft', 'launch', { last: { state: 'installed', message: 'Session ended', percent: 100 } })).toBeNull();
    });
});

describe('toast queue', () => {
    const item = (id: number, tone: ToastItem['tone'], message = `m${id}`): ToastItem => ({ id, message, tone });
    it('keeps a shown error when a later success arrives', () => {
        expect(pushToast([item(1, 'error')], item(2, 'success')).map(t => t.id)).toEqual([1, 2]);
    });
    it('replaces the previous info or success toast', () => {
        expect(pushToast([item(1, 'success')], item(2, 'info')).map(t => t.id)).toEqual([2]);
    });
    // Emma's Mac, 2026-11-30: "Couldn't reach any relay." stacked five times and never went away.
    it('does not stack an identical message: it counts it and restarts its timer', () => {
        let list: ToastItem[] = [];
        for (let id = 1; id <= 6; id++) list = pushToast(list, item(id, 'error', "Couldn't reach any relay."));
        expect(list).toHaveLength(1);
        expect(list[0]).toMatchObject({ id: 1, count: 6, stamp: 6 });
    });
    it('moves a repeated message to the newest place', () => {
        let list = [item(1, 'error', 'a'), item(2, 'error', 'b')].reduce<ToastItem[]>(pushToast, []);
        list = pushToast(list, item(3, 'error', 'a'));
        expect(list.map(t => [t.message, t.count])).toEqual([['b', 1], ['a', 2]]);
    });
    it('tells the same text apart by tone', () => {
        const list = [item(1, 'error', 'x'), item(2, 'info', 'x')].reduce<ToastItem[]>(pushToast, []);
        expect(list.map(t => t.tone)).toEqual(['error', 'info']);
    });
    it(`shows at most ${MAX_TOASTS}; the oldest drop`, () => {
        let list: ToastItem[] = [];
        for (let id = 1; id <= 12; id++) list = pushToast(list, item(id, 'error'));
        expect(list.map(t => t.id)).toEqual([10, 11, 12]);
        expect(MAX_TOASTS).toBe(3);
    });
});
