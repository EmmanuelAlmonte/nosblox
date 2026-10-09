import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { Toast } from '../src/App';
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
    it.each([['install', 'SkyCraft is installed.'], ['uninstall', 'SkyCraft is uninstalled.'], ['repair', 'Repair of SkyCraft finished.']] as const)('confirms a finished %s', (operation, message) => {
        expect(backgroundResult('SkyCraft', operation, { last: { state: 'installed', message: '', percent: 100 } })).toEqual({ message, tone: 'success' });
    });
    it('stays quiet when a launch session ends normally', () => {
        expect(backgroundResult('SkyCraft', 'launch', { last: { state: 'installed', message: 'Session ended', percent: 100 } })).toBeNull();
    });
});
