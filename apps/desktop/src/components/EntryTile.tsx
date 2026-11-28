import type { LauncherPackage, PrimaryAction } from '../api/types';
import { primaryAction } from '../api/policy';
import { Cover, Thumbnail } from './Cover';
import { Badge } from './shared';
import { gameLookup } from '../api/fixtures';
import { CheckChips } from './checks/CheckBadges';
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
export function EntryTile({ pkg, open }: { pkg: LauncherPackage; open: (id: string) => void }) {
    const state = entryState(pkg);
    return <article className="tile">
        {pkg.games.length > 0 && pkg.games.every(game => Object.hasOwn(gameLookup, game)) ? <Cover games={pkg.games} port={pkg.kind === 'port'}/>
            : <div className="tile-art-fallback"><Thumbnail games={pkg.games} fallback={pkg.kind === 'port' ? 'RS' : 'SK'}/></div>}
        <button type="button" className="tile-open" aria-label={`Open ${pkg.displayTitle}, ${state.label}`} onClick={() => open(pkg.id)}/>
        <div className="tile-body">
            <h3 className="tile-title">{pkg.displayTitle}</h3>
            <p className="tile-sub">{pkg.kind === 'port' ? 'Rebuilt classic' : 'Mod'} · {pkg.author}</p>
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
