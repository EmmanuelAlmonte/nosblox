import { gameLookup } from './fixtures';
import type { GameId, Joinability, LauncherPackage, PrimaryAction, PaymentMethod, Settings, TipPart, TipRecipient, Visibility } from './types';
export const methodNames: Record<PaymentMethod, string> = { qr: 'Phone QR', phone: 'Send to my phone', nwc: 'Tip sub-wallet (NWC)', handoff: 'lightning: / copy' };
export function validateAmount(value: number): void {
    if (!Number.isSafeInteger(value) || value < 1 || value > 1000000)
        throw new Error('Enter a whole amount from 1 to 1,000,000 sats.');
}
export function splitTip(total: number, recipients: TipRecipient[]): TipPart[] {
    validateAmount(total);
    if (!recipients.length || recipients.some(r => !Number.isSafeInteger(r.weight) || r.weight <= 0))
        throw new Error('The package has no valid tip split. Choose another package.');
    const weights = recipients.reduce((sum, r) => sum + r.weight, 0);
    if (!Number.isSafeInteger(weights))
        throw new Error('The tip split is too large. Choose another package.');
    // Largest remainder: deterministic ties use the package recipient order.
    const denominator = BigInt(weights);
    const parts = recipients.map((r, index) => {
        const numerator = BigInt(total) * BigInt(r.weight);
        return { index, amount: Number(numerator / denominator), remainder: numerator % denominator };
    });
    let remaining = total - parts.reduce((sum, r) => sum + r.amount, 0);
    for (const part of [...parts].sort((a, b) => a.remainder === b.remainder ? a.index - b.index : a.remainder > b.remainder ? -1 : 1)) {
        if (remaining-- > 0)
            part.amount++;
    }
    return recipients.map((recipient, i) => ({ ...recipient, amount: parts[i]!.amount }));
}
export function visibilityText(visibility: Visibility, context: { recipients: string; amount: number; package: string }): string {
    switch (visibility) {
        case 'public': return `Public: anyone can see that you tipped ${context.recipients} ${context.amount.toLocaleString('en-US')} sats for ${context.package}, along with your comment.`;
        case 'anonymous': return 'Anonymous: signed with a throwaway key. Providers and relays see the amount and target.';
        case 'private': return 'Private: no zap request or public receipt. Check your wallet for payment status.';
    }
}
/** Availability labels are example ownership data, never real ownership grants. */
export function joinability(games: GameId[], detectedIds: string[]): Joinability {
    const missing = games.filter(id => !detectedIds.includes(id));
    return { canJoin: missing.length === 0, label: missing.length ? `Needs ${missing.map(id => gameLookup[id].name).join(' and ')}` : games.length === 2 ? 'You own both' : `You own ${games.map(id => gameLookup[id].name).join(' and ')}` };
}
/** Shared grid/hero policy; active and blocked states must never offer another launch. */
export function primaryAction(pkg: LauncherPackage): PrimaryAction {
    if (pkg.trust === 'Blocked')
        return { kind: 'blocked', reason: 'This release is blocked. Choose another release.' };
    // Real ledger only; mock fixtures never set these. The CLI refuses every mutation
    // until the session is recovered, so offer nothing that would only fail.
    if (pkg.sessionError)
        return { kind: 'blocked', reason: `The last game session could not be verified. Close the game, then run "nosblox recover-sessions ${pkg.id} --confirm-closed" in a terminal.` };
    // RV3: repair needs the game folder, so do not offer it while the game is gone.
    if (pkg.interrupted && pkg.gameMissing)
        return { kind: 'blocked', reason: 'An interrupted install or uninstall needs repair, but the game is missing from its folder. Reconnect its drive or reinstall it in the same folder through its store, then use Repair.' };
    if (pkg.interrupted)
        return { kind: 'blocked', reason: 'An interrupted install or uninstall needs repair. Use Repair before anything else.' };
    // RV2: the game itself is gone from its folder; "Uninstall" would be refused.
    if (pkg.state === 'drift-blocked' && pkg.gameMissing)
        return { kind: 'blocked', reason: 'The game is missing from its folder. Reinstall it in the same folder through its store, then remove the package here.' };
    if (pkg.state === 'drift-blocked')
        return { kind: 'blocked', reason: 'Version mismatch. Uninstall, then resolve components for the new game version before reinstalling.' };
    if (pkg.state === 'playing' || pkg.state === 'starting')
        return { kind: 'playing' };
    const missing = pkg.missingGameIds[0];
    if (missing || !pkg.gamePresent) {
        const gameId = missing ?? pkg.games[0]!;
        return { kind: 'get-game', gameId, gameName: gameLookup[gameId].name };
    }
    if (!['fresh', 'restored', 'rolled-back', 'installed', 'recovered'].includes(pkg.state))
        return { kind: 'blocked', reason: 'An action is in progress. Wait for it to finish.' };
    const steps = pkg.components.filter(c => !c.verified).map(c => c.id === 'skse' ? 'Add SKSE 2.3.1 from Nexus Mods' : `Add ${c.title}`);
    if (pkg.trustApprovalPending)
        steps.push('Approve this release for this version');
    if (!['installed', 'recovered'].includes(pkg.state))
        steps.push('Review and confirm the install');
    return steps.length ? { kind: 'setup', steps } : { kind: 'play' };
}
export function missingGameMessage(pkg: Pick<LauncherPackage, 'games' | 'missingGameIds'>): string {
    const gameId = pkg.missingGameIds[0] ?? pkg.games[0]!;
    return `Install ${gameLookup[gameId].name}, then check again.`;
}
export function routePayment(method: PaymentMethod, amount: number, settings: Settings): {
    method: PaymentMethod;
    requiresHello: boolean;
} {
    validateAmount(amount);
    if (!settings.enabled[method])
        throw new Error('That payment method is off. Enable it in Settings or choose another.');
    let result = method;
    for (const rule of settings.rules) {
        if (amount > rule.over && rule.action === 'device' && (result === 'nwc' || result === 'handoff')) {
            if (settings.enabled.phone)
                result = 'phone';
            else if (settings.enabled.qr)
                result = 'qr';
            else
                throw new Error('This rule requires a phone method. Enable Phone QR or Send to my phone.');
        }
    }
    // No rule can remove a gesture or route an external method back to the PC.
    return { method: result, requiresHello: result === 'nwc' };
}
export function validateSettings(settings: Settings): void {
    if (!settings.enabled[settings.defaultMethod])
        throw new Error('The default method is off. Choose an enabled default.');
    validateAmount(settings.perZapCap);
    validateAmount(settings.perDayCap);
    if (settings.perZapCap > settings.perDayCap)
        throw new Error('The per-zap cap exceeds the daily cap. Lower it or raise the daily cap.');
    if (settings.rules.some(r => !Number.isSafeInteger(r.over) || r.over < 0 || r.over > 1000000 || !['device', 'hello'].includes(r.action)))
        throw new Error('Use a whole routing threshold and a phone or Hello rule.');
    if (settings.relays.some(r => !/^[a-z0-9.-]+\.example\.invalid$/.test(r)))
        throw new Error('Use a relay ending in .example.invalid for this preview.');
}
