import type { PaymentMethod, Settings, TipPart, TipRecipient, Visibility } from './types';

export const methodNames: Record<PaymentMethod, string> = { qr: 'Phone QR', phone: 'Send to my phone', nwc: 'Tip sub-wallet (NWC)', handoff: 'lightning: / copy' };
export function validateAmount(value: number): void {
  if (!Number.isSafeInteger(value) || value < 1 || value > 1_000_000) throw new Error('Enter a whole amount from 1 to 1,000,000 sats.');
}
export function splitTip(total: number, recipients: TipRecipient[]): TipPart[] {
  validateAmount(total);
  if (!recipients.length || recipients.some(r => !Number.isSafeInteger(r.weight) || r.weight <= 0)) throw new Error('The package has no valid tip split. Choose another package.');
  const weights = recipients.reduce((sum, r) => sum + r.weight, 0);
  if (!Number.isSafeInteger(weights)) throw new Error('The tip split is too large. Choose another package.');
  // Largest remainder: deterministic ties use the package recipient order.
  const denominator = BigInt(weights);
  const parts = recipients.map((r, index) => {
    const numerator = BigInt(total) * BigInt(r.weight);
    return { index, amount: Number(numerator / denominator), remainder: numerator % denominator };
  });
  let remaining = total - parts.reduce((sum, r) => sum + r.amount, 0);
  for (const part of [...parts].sort((a, b) => a.remainder === b.remainder ? a.index - b.index : a.remainder > b.remainder ? -1 : 1)) {
    if (remaining-- > 0) part.amount++;
  }
  return recipients.map((recipient, i) => ({ ...recipient, amount: parts[i]!.amount }));
}
export function visibilityText(visibility: Visibility): string {
  switch (visibility) {
    case 'public': return 'This zap is public: anyone can see that npub1example… tipped these recipients for this package, with the amount and your comment. A zap says who publicly tipped whom.';
    case 'anonymous': return 'Signed with a throwaway key. The provider and relays still see the amount and target. Your comment may identify you.';
    case 'private': return 'No zap request or public receipt. The provider sees the payment request and your IP address. Check your own wallet for payment status.';
  }
}
export function routePayment(method: PaymentMethod, amount: number, settings: Settings): { method: PaymentMethod; requiresHello: boolean } {
  validateAmount(amount);
  if (!settings.enabled[method]) throw new Error('That payment method is off. Enable it in Settings or choose another.');
  let result = method;
  for (const rule of settings.rules) {
    if (amount > rule.over && rule.action === 'device' && (result === 'nwc' || result === 'handoff')) {
      if (settings.enabled.phone) result = 'phone';
      else if (settings.enabled.qr) result = 'qr';
      else throw new Error('This rule requires a phone method. Enable Phone QR or Send to my phone.');
    }
  }
  // No rule can remove a gesture or route an external method back to the PC.
  return { method: result, requiresHello: result === 'nwc' };
}
export function validateSettings(settings: Settings): void {
  if (!settings.enabled[settings.defaultMethod]) throw new Error('The default method is off. Choose an enabled default.');
  validateAmount(settings.perZapCap); validateAmount(settings.perDayCap);
  if (settings.perZapCap > settings.perDayCap) throw new Error('The per-zap cap exceeds the daily cap. Lower it or raise the daily cap.');
  if (settings.rules.some(r => !Number.isSafeInteger(r.over) || r.over < 0 || r.over > 1_000_000 || !['device', 'hello'].includes(r.action))) throw new Error('Use a whole routing threshold and a phone or Hello rule.');
  if (settings.relays.some(r => !/^[a-z0-9.-]+\.example\.invalid$/.test(r))) throw new Error('Mock relays must end in .example.invalid. No network is connected.');
}
