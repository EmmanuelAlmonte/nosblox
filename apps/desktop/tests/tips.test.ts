import { describe, expect, it } from 'vitest';
import { MockApi } from '../src/api/mock';
import { defaultSettings } from '../src/api/fixtures';
import { routePayment, splitTip, validateAmount, validateSettings, visibilityText } from '../src/api/policy';
import type { PaymentMethod, TipRecipient } from '../src/api/types';
const visibilityContext = { recipients: 'chasmlol and SKSE team', amount: 501, package: 'SkyCraft' };
const recipients: TipRecipient[] = [
    { name: 'A', npub: 'npub1examplea', providerDomain: 'a.example.invalid', weight: 80, role: 'example' },
    { name: 'B', npub: 'npub1exampleb', providerDomain: 'b.example.invalid', weight: 20, role: 'example' },
];
describe('amount and split math', () => {
    it.each([0, -1, 1.5, NaN, Infinity, 1000001, Number.MAX_SAFE_INTEGER])('rejects invalid amount %s', amount => { expect(() => validateAmount(amount)).toThrow('whole amount'); });
    it('allocates 500 as 400 + 100', () => { expect(splitTip(500, recipients).map(r => r.amount)).toEqual([400, 100]); });
    it('preserves the total with rounding for every small total', () => { for (let total = 1; total <= 1000; total++) {
        const parts = splitTip(total, recipients);
        expect(parts.reduce((s, p) => s + p.amount, 0)).toBe(total);
        expect(parts.every(p => Number.isInteger(p.amount) && p.amount >= 0)).toBe(true);
    } });
    it('breaks equal remainders in the signed recipient order', () => { const thirds = [...recipients, { ...recipients[0]!, npub: 'npub1examplec' }].map(r => ({ ...r, weight: 1 })); expect(splitTip(5, thirds).map(r => r.amount)).toEqual([2, 2, 1]); });
    it('rejects empty, negative and fractional splits', () => { expect(() => splitTip(10, [])).toThrow('valid tip split'); for (const weight of [-1, 0, 1.2])
        expect(() => splitTip(10, [{ ...recipients[0]!, weight }])).toThrow('valid tip split'); });
});
describe('payment routing gets stricter', () => {
    it('routes amounts over 5000 from NWC or handoff to a device', () => { const settings = structuredClone(defaultSettings); settings.rules = [{ id: 'example', over: 5000, action: 'device' }]; expect(routePayment('nwc', 5000, settings).method).toBe('nwc'); expect(routePayment('nwc', 5001, settings).method).toBe('phone'); expect(routePayment('handoff', 5001, settings).method).toBe('phone'); });
    it('never reroutes an external device back to a PC wallet', () => { const settings = structuredClone(defaultSettings); settings.rules = [{ id: 'hello', over: 1, action: 'hello' }, { id: 'phone', over: 1, action: 'device' }]; for (const method of ['qr', 'phone'] as const)
        expect(routePayment(method, 500, settings).method).toBe(method); });
    it('always requires Hello for NWC, even with the example allowance', () => { const settings = structuredClone(defaultSettings); settings.allowance = true; settings.rules = [{ id: 'hello', over: 1, action: 'hello' }]; expect(routePayment('nwc', 100, settings).requiresHello).toBe(true); });
    it('uses QR when sending to phone is disabled, or blocks when no device is enabled', () => { const settings = structuredClone(defaultSettings); settings.rules = [{ id: 'phone', over: 1, action: 'device' }]; settings.enabled.phone = false; expect(routePayment('nwc', 100, settings).method).toBe('qr'); settings.enabled.qr = false; expect(() => routePayment('nwc', 100, settings)).toThrow('requires a phone'); });
    it('rejects disabled methods and invalid settings', () => { const settings = structuredClone(defaultSettings); settings.enabled.qr = false; expect(() => routePayment('qr', 100, settings)).toThrow('off'); expect(() => validateSettings(settings)).toThrow('default'); settings.enabled.qr = true; settings.perZapCap = 20000; expect(() => validateSettings(settings)).toThrow('daily cap'); });
    it('rejects weakening rule actions and real relay domains', () => { const settings = structuredClone(defaultSettings); settings.rules = [{ id: 'bad', over: 1, action: 'skip' as never }]; expect(() => validateSettings(settings)).toThrow('routing'); settings.rules = []; settings.relays = ['relay.example.org']; expect(() => validateSettings(settings)).toThrow('.example.invalid'); });
});
describe('factual visibility copy', () => {
    it('public states who tipped whom and includes comment disclosure', () => { const text = visibilityText('public', visibilityContext); expect(text).toContain('anyone can see'); expect(text).toContain('comment'); expect(text).toBe('Public: anyone can see that you tipped chasmlol and SKSE team 501 sats for SkyCraft, along with your comment.'); expect(text).not.toMatch(/friends|friendship/i); });
    it('anonymous acknowledges provider and relay visibility', () => { const text = visibilityText('anonymous', visibilityContext); expect(text).toContain('throwaway key'); expect(text).toContain('amount and target'); expect(text.length).toBeLessThan(110); });
    it('private states the receipt choice and where to check payment', () => { const text = visibilityText('private', visibilityContext); expect(text).toContain('no zap request or public receipt'); expect(text.length).toBeLessThan(100); expect(text).toContain('your wallet'); });
});
describe('confirmation and mock payment results', () => {
    async function prepared(amount = 500) { const api = new MockApi(0); await api.resolveTipRecipients('skycraft'); await api.prepareTip({ amount, comment: 'Example thanks', visibility: 'public' }); return api; }
    it('requires preparation and a package target', async () => { const api = new MockApi(0); await expect(api.payTip('qr')).rejects.toThrow('confirm'); await expect(api.prepareTip({ amount: 500, comment: '', visibility: 'public' })).rejects.toThrow('Choose a package'); });
    it('lists exact recipients, domains, split total and visibility before paying', async () => { const api = new MockApi(0); await api.resolveTipRecipients('skycraft'); const tip = await api.prepareTip({ amount: 501, comment: '', visibility: 'public' }); expect(tip.recipients.map(r => r.amount)).toEqual([401, 100]); expect(tip.recipients.every(r => r.providerDomain.endsWith('.example.invalid') && r.npub.startsWith('npub1example'))).toBe(true); expect(tip.visibilityText).toContain('Public:'); });
    it('rejects zero-recipient shares and oversized comments', async () => { const api = new MockApi(0); await api.resolveTipRecipients('skycraft'); await expect(api.prepareTip({ amount: 1, comment: '', visibility: 'private' })).rejects.toThrow('too small'); await expect(api.prepareTip({ amount: 500, comment: 'x'.repeat(281), visibility: 'public' })).rejects.toThrow('280'); });
    it.each(['qr', 'phone', 'nwc', 'handoff'] as PaymentMethod[])('returns the expected payment result for %s', async (method) => { const api = await prepared(); const result = await api.payTip(method); expect(result.kind).toBe(method); if (result.kind === 'qr') {
        expect(result.invoices).toHaveLength(2);
        expect(result.invoices.every(i => i.exampleCode.startsWith('EXAMPLE-NOT-AN-INVOICE'))).toBe(true);
    }
    else
        expect(result.message.length).toBeGreaterThan(0); });
    it('consumes each preparation once, including concurrent calls', async () => { const api = await prepared(); const first = api.payTip('nwc'); await expect(api.payTip('nwc')).rejects.toThrow('confirm'); await first; });
    it('requires a new review when routing changes the selected method', async () => { const api = await prepared(5001); const settings = await api.getSettings(); settings.rules = [{ id: 'phone', over: 5000, action: 'device' }]; await api.saveSettings(settings); await expect(api.payTip('nwc')).rejects.toThrow('confirm again'); await expect(api.payTip('phone')).rejects.toThrow('confirm'); });
    it('blocks disconnected wallets and per-zap caps', async () => { const api = await prepared(6000); await expect(api.payTip('nwc')).rejects.toThrow('cap'); const settings = await api.getSettings(); settings.nwcConnected = false; await api.saveSettings(settings); await api.prepareTip({ amount: 100, comment: '', visibility: 'private' }); await expect(api.payTip('nwc')).rejects.toThrow('disconnected'); });
    it('enforces the simulated daily cap across payments', async () => { const api = await prepared(5000); await api.payTip('nwc'); await api.prepareTip({ amount: 5000, comment: '', visibility: 'public' }); await api.payTip('nwc'); await api.prepareTip({ amount: 100, comment: '', visibility: 'public' }); await expect(api.payTip('nwc')).rejects.toThrow('cap'); });
    it('clears a prepared tip when the package or scenario changes', async () => { const api = await prepared(); await api.resolveTipRecipients('bo2rust'); await expect(api.payTip('qr')).rejects.toThrow('confirm'); await api.prepareTip({ amount: 100, comment: '', visibility: 'public' }); api.setScenario('installed', 'normal'); await expect(api.payTip('qr')).rejects.toThrow('confirm'); });
});
