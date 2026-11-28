import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { RepairBannerContent, unfinishedPackages } from '../src/components/RepairBanner';
import { TauriApi } from '../src/api/tauri';
import { entryState } from '../src/components/EntryTile';
import { itemPrimary } from '../src/screens/PackageScreen';
import { itemTexts } from '../src/components/setup/setupTexts';
import type { LauncherPackage } from '../src/api/types';

// RV2 (docs/backlog.md): nosblox records SkyCraft as installed, but the store removed the
// game. The window must not call that a game update, and must not offer Remove, which the
// CLI refuses until the game is back in the same folder.
class Channel { onmessage: () => void = () => {}; }
const digest = 'a'.repeat(64);
const manifest = { id: 'skycraft', version: '0.1.2', creator: 'fixture', repo: 'repository/chasmlol/SkyCraft', license: 'MIT', runtimeDownloads: true, artifacts: [{ id: 'skycraft', sha256: digest, checked_on: '2026-10-05' }], passthrough: { launch: { exe: 'skse64_loader.exe' } } };
const deployed = { package: 'skycraft', state: 'deployed', game_root: 'C:\\Fixture', native_approved: true, game_drift: true, session_active: false, session_error: null, approval_error: null };
function api(status: unknown[], games: unknown[] = []) {
    const replies: Record<string, unknown> = {
        package_get: manifest, catalog_list: [manifest],
        games_detect: { games, minecraft_java: { registered: true, note: 'informational placeholder only' } },
        components_list: { components: [] }, status,
    };
    vi.stubGlobal('window', { __TAURI__: { core: { invoke: vi.fn(async (command: string) => replies[command]), Channel } } });
    return new TauriApi();
}
afterEach(() => vi.unstubAllGlobals());

describe('a deployment whose game vanished', () => {
    it('maps game_missing to a flagged drift state, and only for a deployed ledger', async () => {
        const gone = await api([{ ...deployed, game_missing: true }]).getPackage('skycraft');
        expect(gone).toMatchObject({ state: 'drift-blocked', gameMissing: true, gamePresent: false });
        const updated = await api([{ ...deployed, game_missing: false }]).getPackage('skycraft');
        expect(updated.state).toBe('drift-blocked');
        expect(updated.gameMissing).toBeUndefined();
        const restored = await api([{ ...deployed, state: 'restored', game_missing: true }]).getPackage('skycraft');
        expect(restored.gameMissing).toBeUndefined();
    });
    it('labels the tile "Game missing", not "Game updated", and offers no update fix', async () => {
        const gone = await api([{ ...deployed, game_missing: true }]).getPackage('skycraft');
        expect(entryState(gone).label).toBe('Game missing · reinstall it');
        const primary = itemPrimary(gone, { blocked: false, canRepair: true, mock: false });
        expect(primary.kind).toBe('blocked');
        expect(primary.kind === 'blocked' && primary.reason).toBe('The game is missing from its folder. Reinstall it in the same folder through its store, then remove the package here.');
        expect(JSON.stringify(primary)).not.toMatch(/Uninstall|Version mismatch/);
        const updated: LauncherPackage = { ...gone, gameMissing: undefined, gamePresent: true, missingGameIds: [], ownedGameIds: ['skyrim'] };
        expect(entryState(updated).label).toBe('Game updated · review needed');
        expect(itemPrimary(updated, { blocked: false, canRepair: true, mock: false }).kind).toBe('fix');
    });
    it('RV3: an interrupted install whose game is gone offers no Repair that would be refused', async () => {
        const gone = await api([{ ...deployed, state: 'deploying', game_missing: true }]).getPackage('skycraft');
        expect(gone).toMatchObject({ interrupted: true, gameMissing: true });
        const primary = itemPrimary(gone, { blocked: false, canRepair: true, mock: false });
        expect(primary.kind).toBe('blocked');
        expect(primary.kind === 'blocked' && primary.reason).toContain('Reconnect its drive or reinstall it in the same folder');
        expect(entryState(gone).label).toBe('Game missing · reinstall it');
        // The start-up banner explains it and offers no Repair button either.
        const banner = renderToStaticMarkup(React.createElement(RepairBannerContent, { packages: unfinishedPackages([gone]), canRepair: true, busy: null, result: '', onRepair: () => {} }));
        expect(banner).toContain('Repair needs the game, which is missing from its folder.');
        expect(banner).not.toContain('<button');
        // With the game there, Repair is offered as before.
        const present = await api([{ ...deployed, state: 'deploying', game_missing: false }]).getPackage('skycraft');
        expect(present.gameMissing).toBeUndefined();
        expect(itemPrimary(present, { blocked: false, canRepair: true, mock: false }).kind).toBe('fix');
    });
    it('says what happened and the one remedy in plain words', () => {
        expect(itemTexts.notices.vanishedTitle('Skyrim Special Edition')).toBe('Skyrim Special Edition is missing from its folder');
        const body = itemTexts.notices.vanished('Skyrim Special Edition', 'SkyCraft');
        expect(body).toContain('nosblox changed nothing');
        expect(body).toContain('into the same folder');
        expect(body).toContain('Remove puts the folder back exactly');
    });
});
