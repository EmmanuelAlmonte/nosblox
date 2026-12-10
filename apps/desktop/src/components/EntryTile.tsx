import type { LauncherPackage, PortStatus, PrimaryAction } from '../api/types';
import { primaryAction } from '../api/policy';
import { hasPortPage } from '../api/ports';
import { portReady } from './PortSetup';
import { Cover, Thumbnail } from './Cover';
import { Badge } from './shared';
import { gameLookup } from '../api/fixtures';
import { CheckChips } from './checks/CheckBadges';
import { TileText } from './TileText';
import { deriveCheckFacts } from './checks/checkFacts';
// One shelf tile (hub redesign HX4): cover, name, state in plain words. The whole tile opens the
// game page; the one primary button of a screen stays on its hero or item page.

export type TileTone = 'ok' | 'warn' | 'bad' | 'plain';
/** The state line of a tile: ready, needs setup, blocked or playing, from the same policy as Play. */
export function entryState(pkg: LauncherPackage, action: PrimaryAction = primaryAction(pkg)): { label: string; tone: TileTone } {
    switch (action.kind) {
        case 'play': return { label: 'Ready to play', tone: 'ok' };
        case 'setup': return { label: ['installed', 'recovered'].includes(pkg.state) ? 'Needs a step' : 'Needs setup', tone: 'plain' };
        case 'get-game': return { label: `Needs ${action.gameName}`, tone: 'warn' };
        case 'playing': return { label: 'Playing', tone: 'ok' };
        case 'blocked': return { label: pkg.gameMissing ? 'Game missing · reinstall it' : pkg.state === 'drift-blocked' ? 'Game updated · review needed' : 'Blocked', tone: 'bad' };
    }
}
/**
 * BO2Rust's tile as its screen knows it: `port-status` (the shared, cached read of its page), still
 * `loading`, or `unknown` when that read failed. Its catalog card is always `fresh`, so without this the
 * tile would say "Needs setup" even while the game runs.
 */
export type PortTileStatus = PortStatus | 'loading' | 'unknown';
/**
 * The state line of a tile. For BO2Rust with `port` given, a policy block or a missing game still
 * comes first; otherwise its real state from `port-status`. `port` omitted: the catalog policy alone.
 */
export function tileState(pkg: LauncherPackage, port?: PortTileStatus): { label: string; tone: TileTone } {
    const action = primaryAction(pkg);
    if (port === undefined || !hasPortPage(pkg.id) || (action.kind !== 'setup' && action.kind !== 'play')) return entryState(pkg, action);
    if (port === 'loading') return { label: 'Checking…', tone: 'plain' };
    if (port === 'unknown') return { label: 'Open to check', tone: 'plain' };
    if (port.session.running) return { label: 'Playing', tone: 'ok' };
    return portReady({ status: port }) ? { label: 'Ready to play', tone: 'ok' } : { label: 'Needs setup', tone: 'plain' };
}
export function EntryTile({ pkg, open, port }: { pkg: LauncherPackage; open: (id: string) => void; port?: PortTileStatus }) {
    const state = tileState(pkg, port);
    return <article className="tile">
        {pkg.games.length > 0 && pkg.games.every(game => Object.hasOwn(gameLookup, game)) ? <Cover games={pkg.games} port={pkg.kind === 'port'}/>
            : <div className="tile-art-fallback"><Thumbnail games={pkg.games} fallback={pkg.kind === 'port' ? 'RS' : 'SK'}/></div>}
        <button type="button" className="tile-open" data-controller-details={pkg.id} aria-label={`Open ${pkg.displayTitle}, ${state.label}`} onClick={() => open(pkg.id)}/>
        <div className="tile-body">
            <TileText title={pkg.displayTitle} detail={`${pkg.kind === 'port' ? 'Rebuilt classic' : 'Mod'} · ${pkg.author}`}/>
            <span className="tile-state"><Badge kind={state.tone}>{state.label}</Badge></span>
            <CheckChips facts={deriveCheckFacts({ pkg })} limit={3}/>
        </div>
    </article>;
}
/** A game found on this PC: no page of its own, so a plain tile with its source and state. */
export function GameTile({ title, games, fallback, detail, state, tone }: {
    title: string; games: string[]; fallback: string; detail: string; state: string; tone: TileTone;
}) {
    return <article className="tile thumb-tile">
        <Thumbnail games={games} fallback={fallback}/>
        <div className="tile-body">
            <h3 className="tile-title">{title}</h3>
            <p className="tile-sub">{detail}</p>
            <span className="tile-state"><Badge kind={tone}>{state}</Badge></span>
        </div>
    </article>;
}
