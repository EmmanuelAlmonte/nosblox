// The start-up repair prompt (hub redesign 5.9, HX6): an unfinished install or remove is shown in
// the shell with one Repair that runs the existing repair call, explicitly confirmed; the result
// is claimed only from the final state. An unconfirmed game session is not repaired here.
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { RepairBannerContent, repairResult, runRepair, unfinishedPackages } from '../src/components/RepairBanner';
import { repairTexts } from '../src/components/setup/setupTexts';
import { checkStrings } from '../src/components/checks/checkFacts';
import { catalogFixtures } from '../src/api/fixtures';
import type { ProgressStep } from '../src/api/types';
import appSource from '../src/App.tsx?raw';

const skycraft = catalogFixtures[0]!;
const steps = (...states: ProgressStep['state'][]) => async function* () { for (const state of states) yield { state, message: state, percent: 50 }; };

describe('start-up repair prompt', () => {
    it('lists only packages with an unfinished transaction or an unconfirmed session', () => {
        const interrupted = { ...skycraft, interrupted: true };
        const session = { ...skycraft, id: 'other', sessionError: 'SESSION_UNVERIFIED' };
        expect(unfinishedPackages([skycraft, interrupted, session]).map(pkg => pkg.id)).toEqual(['skycraft', 'other']);
        expect(unfinishedPackages(catalogFixtures)).toEqual([]);
    });
    it('draws nothing when everything is settled', () => {
        expect(renderToStaticMarkup(React.createElement(RepairBannerContent, { packages: [], canRepair: true, busy: null, result: '', onRepair: () => {} }))).toBe('');
    });
    it('offers one Repair for an interrupted transaction, and no Repair for an unconfirmed session', () => {
        const onRepair = vi.fn();
        const html = renderToStaticMarkup(React.createElement(RepairBannerContent, { packages: [{ ...skycraft, interrupted: true }, { ...skycraft, id: 'other', title: 'Other', sessionError: 'SESSION_UNVERIFIED' }], canRepair: true, busy: null, result: '', onRepair }));
        expect(html).toContain('Setup of SkyCraft did not finish.');
        expect(html.match(/>Repair<\/button>/g)).toHaveLength(1);
        expect(html).toContain('The last game session of Other was not confirmed.');
        expect(html).toContain('<code>nosblox recover-sessions other --confirm-closed</code>');
        // Without the repair command (mock), no Repair button.
        expect(renderToStaticMarkup(React.createElement(RepairBannerContent, { packages: [{ ...skycraft, interrupted: true }], canRepair: false, busy: null, result: '', onRepair }))).not.toContain('>Repair</button>');
        expect(renderToStaticMarkup(React.createElement(RepairBannerContent, { packages: [{ ...skycraft, interrupted: true }], canRepair: true, busy: 'skycraft', result: '', onRepair }))).toContain('<button class="btn" disabled="">Repairing…</button>');
    });
    it('runs the existing repair call with explicit confirmation and reports the final state', async () => {
        const repair = vi.fn(steps('installing', 'installed'));
        expect(await runRepair({ repair }, skycraft, false)).toBe(repairTexts.installed('SkyCraft'));
        expect(repair).toHaveBeenCalledExactlyOnceWith('skycraft', false, true);
        const back = vi.fn(steps('restoring', 'restored'));
        expect(await runRepair({ repair: back }, skycraft, true)).toBe(repairTexts.restored('SkyCraft'));
        expect(back).toHaveBeenCalledExactlyOnceWith('skycraft', true, true);
        expect(await runRepair({ repair: vi.fn(steps('restoring')) }, skycraft, true)).toBe(repairTexts.unconfirmed('SkyCraft'));
        const refused = vi.fn(() => { throw new Error('GAME_RUNNING: close the game (CLI exit 1)'); });
        expect(await runRepair({ repair: refused }, skycraft, false)).toBe('Repair of SkyCraft did not finish. GAME_RUNNING: close the game (CLI exit 1)');
        expect(repairResult('SkyCraft', { last: { state: 'rolled-back', message: '', percent: 0 } })).toBe(repairTexts.unconfirmed('SkyCraft'));
    });
    it('sits in the shell after the lab and signer banners', () => {
        expect(appSource).toContain('\n    <LabBanner api={api}/>\n    <SignerApprovalBanner/>\n    <RepairBanner api={api} revision={revision} changed={refresh} notify={notify}/>\n');
    });
    it('VA17: no verdict word in its fixed strings', () => {
        const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless'];
        for (const value of checkStrings(repairTexts)) expect(banned.find(word => new RegExp(`\b${word}\b`, 'i').test(value)), value).toBeUndefined();
    });
});
