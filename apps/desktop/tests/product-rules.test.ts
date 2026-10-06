import { describe, expect, it } from 'vitest';
import { MockApi } from '../src/api/mock';
import type { ProgressStep } from '../src/api/types';

async function finish(stream: AsyncIterable<ProgressStep>) { let last: ProgressStep | undefined; for await (const step of stream) last = step; return last; }
describe('product rules stay independent of UI disclosure copy', () => {
  it('a public tip does not add friends, publish the list or create invites', async () => {
    const api = new MockApi(0);
    const friends = await api.listFriends(); const invites = await api.listInvites();
    await api.resolveTipRecipients('skycraft');
    await api.prepareTip({ amount: 500, comment: '', visibility: 'public' });
    await api.payTip('nwc');
    expect(await api.listFriends()).toEqual(friends);
    expect(await api.listInvites()).toEqual(invites);
    expect((await api.getSettings()).friendsVisibility).toBe('private');
  });
  it('payments never affect catalog order or trust', async () => {
    const api = new MockApi(0);
    const catalog = await api.listCatalog();
    await api.resolveTipRecipients('bo2rust');
    await api.prepareTip({ amount: 1000, comment: '', visibility: 'public' });
    await api.payTip('nwc');
    expect((await api.listCatalog()).map(p => [p.id, p.trust])).toEqual(catalog.map(p => [p.id, p.trust]));
  });
  it('install and launch do not require tipping or a connected wallet', async () => {
    const api = new MockApi(0); const settings = await api.getSettings();
    settings.nwcConnected = false; settings.enabled.nwc = false;
    await api.saveSettings(settings);
    await api.importManualFile('skse', 'C:\\Downloads\\fixture.7z'); await api.importManualFile('address-library', 'C:\\Downloads\\fixture.7z');
    expect((await finish(api.install('skycraft')))?.state).toBe('installed');
    expect((await finish(api.launch('skycraft')))?.state).toBe('playing');
  });
  it('detection records never grant ownership or change catalog attestations', async () => {
    const api = new MockApi(0); const before = await api.listCatalog();
    const games = await api.detectGames();
    for (const game of games) { expect(game).not.toHaveProperty('owned'); expect(game).not.toHaveProperty('ownershipVerified'); }
    expect(await api.listCatalog()).toEqual(before);
  });
});
