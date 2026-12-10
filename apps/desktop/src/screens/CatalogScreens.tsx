import { features } from '../features';
import { useEffect, useState } from 'react';
import type { DeploymentState, LauncherApi, LauncherPackage, PortStatus, PrimaryAction } from '../api/types';
import { primaryAction } from '../api/policy';
import { updateTexts } from '../api/updates';
import { gameLookup } from '../api/fixtures';
import './discover.css';
import { Cover } from '../components/Cover';
import { EntryTile, GameTile, type PortTileStatus, type TileTone } from '../components/EntryTile';
import { Badge, Status, useLoad } from '../components/shared';
import { hasPortPage, PORT_ID } from '../api/ports';
import { portReady } from '../components/PortSetup';
type ScreenProps = {
    api: LauncherApi;
    revision: number;
    open: (id: string, play?: boolean) => void;
};
/**
 * BO2Rust's tile state for a screen showing `catalog`: the same shared, cached `port-status` read as
 * its page (no new command, no timer), read again when the API's data changes, on `revision`, or on
 * the backend's session-changed event (SL4).
 * Undefined when the catalog has no BO2Rust, or is not loaded yet.
 */
export function usePortTile(api: LauncherApi, revision: number, catalog: LauncherPackage[] | null): PortTileStatus | undefined {
    const shown = !!catalog?.some(pkg => hasPortPage(pkg.id));
    // SL4 rule 2: the backend's session-changed event re-reads the tile (running reads Playing).
    const [changes, setChanges] = useState(0);
    useEffect(() => shown ? api.onSessionChanged?.(() => setChanges(n => n + 1)) : undefined, [api, shown]);
    const [load] = useLoad(() => shown ? api.getPortStatus(PORT_ID) : Promise.resolve(null), `${revision}|${shown}|${changes}`, { api, memo: 'port-tile' });
    if (!shown) return undefined;
    if (load.status === 'error') return 'unknown';
    // Null is the answer from before the catalog listed BO2Rust: its read is still to come.
    return load.status === 'ready' && load.data ? load.data : 'loading';
}
export const discoverFilters = ['All', 'Mashups', 'Native ports', 'Ready to play'] as const;
export type DiscoverFilter = typeof discoverFilters[number];
export type DiscoverSort = 'added' | 'name' | 'played';
export function discoverMatches(pkg: LauncherPackage, search: string): boolean {
    const query = search.trim().toLocaleLowerCase('en-US');
    return [pkg.displayTitle, pkg.title, pkg.author, pkg.repo ?? '', ...pkg.games.map(id => gameLookup[id].name)]
        .some(value => value.toLocaleLowerCase('en-US').includes(query));
}
export function sortPackages(packages: LauncherPackage[], sort: DiscoverSort): LauncherPackage[] {
    return [...packages].sort((a, b) => sort === 'name' ? a.displayTitle.localeCompare(b.displayTitle, 'en-US')
        : sort === 'played' ? (b.lastPlayedAt ? Date.parse(b.lastPlayedAt) : -Infinity) - (a.lastPlayedAt ? Date.parse(a.lastPlayedAt) : -Infinity) || 0
        : Date.parse(b.addedAt) - Date.parse(a.addedAt));
}
export function discoverCards(catalog: LauncherPackage[], featuredId: string | undefined, search: string, filter: DiscoverFilter, sort: DiscoverSort): LauncherPackage[] {
    return sortPackages(catalog.filter(pkg => pkg.id !== featuredId && discoverMatches(pkg, search)
        && (filter === 'All' || (filter === 'Mashups' && pkg.kind === 'passthrough')
            || (filter === 'Native ports' && pkg.kind === 'port') || (filter === 'Ready to play' && primaryAction(pkg).kind === 'play'))), sort);
}
export function discoverCounts(catalog: LauncherPackage[], featuredId: string | undefined, search: string): Record<DiscoverFilter, number> {
    return Object.fromEntries(discoverFilters.map(filter => [filter, discoverCards(catalog, featuredId, search, filter, 'added').length])) as Record<DiscoverFilter, number>;
}
export function heroLabel(action: PrimaryAction): string {
    switch (action.kind) {
        case 'play': return 'Play';
        case 'setup': return 'Set up';
        case 'get-game': return `Get ${action.gameName}`;
        case 'blocked': return 'Launch blocked';
        case 'playing': return 'Playing';
    }
}
/** BO2Rust's port-status when the screen has it (not still loading, not failed); else null. */
const portKnown = (pkg: LauncherPackage, port?: PortTileStatus): PortStatus | null => hasPortPage(pkg.id) && typeof port === 'object' ? port : null;
/**
 * The primary action as the screen knows it. BO2Rust's catalog card is always `fresh` (its setup lives
 * in port-status), so with its port status: running reads Playing, every step done reads Play, as
 * its tile does (tileState). A policy block or a missing game still comes first.
 */
export function shownAction(pkg: LauncherPackage, port?: PortTileStatus): PrimaryAction {
    const action = primaryAction(pkg);
    const status = portKnown(pkg, port);
    if (!status || (action.kind !== 'setup' && action.kind !== 'play')) return action;
    if (status.session.running) return { kind: 'playing' };
    return portReady({ status }) ? { kind: 'play' } : action;
}
/** The "Jump back in" card: one primary button (Play or Set up) and Details. Play opens the item page, which launches at once (D10; BO2Rust's page never does). */
export function DiscoverHero({ pkg, open, eyebrow, port }: { pkg: LauncherPackage; open: ScreenProps['open']; eyebrow?: string; port?: PortTileStatus }) {
    const action = shownAction(pkg, port);
    return <article className="feature hero-card"><Cover games={pkg.games} port={pkg.kind === 'port'} lazy={false}/><div className="feature-body hero-body">
        {eyebrow && <span className="eyebrow eyebrow-accent">{eyebrow}</span>}
        <div className="row"><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge>{pkg.multiplayer && <Badge>Multiplayer</Badge>}<Badge>Free</Badge>{pkg.maturity && <Badge>{pkg.maturity}</Badge>}</div>
        <h1 className="display">{pkg.displayTitle}</h1><p>{pkg.description}</p>
        <div className={`ready ${pkg.gamePresent ? 'ok-text' : 'warn-text'}`}><span aria-hidden="true">{pkg.gamePresent ? '✓' : '!'}</span> {pkg.readiness}</div>
        {action.kind === 'setup' && <ol className="hero-steps" aria-label="Setup steps">{action.steps.map((step, index) => <li key={index}>{step}</li>)}</ol>}
        {action.kind === 'blocked' && <p id="hero-blocked-reason" className="hero-reason">{action.reason}</p>}
        <div className="actions hero-actions"><button className={`btn ${action.kind === 'play' || action.kind === 'setup' ? 'btn-play' : ''}`} disabled={action.kind === 'blocked' || action.kind === 'playing'} aria-describedby={action.kind === 'blocked' ? 'hero-blocked-reason' : undefined} onClick={() => open(pkg.id, action.kind === 'play' || action.kind === 'setup')}>{heroLabel(action)}</button><button className="btn" onClick={() => open(pkg.id)}>Details</button></div>
    </div></article>;
}
/** Discover shelves by entry kind (hub-redesign.md 6.1). Only kinds that exist today. */
export const discoverShelves = [
    { kind: 'passthrough', title: 'Mods', hint: 'Changes to games you own' },
    { kind: 'port', title: 'Rebuilt classics', hint: 'Old games rebuilt to run natively' },
] as const;
export function Discover({ api, revision, open, howChecks }: ScreenProps & { howChecks?: () => void }) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision, { api, memo: 'catalog' });
    const port = usePortTile(api, revision, load.status === 'ready' ? load.data : null);
    return <DiscoverContent open={open} load={load} retry={retry} howChecks={howChecks} port={port}/>;
}
/** Search, filter and sort appear once the list is long enough to need them. */
export const DISCOVER_CONTROLS_AT = 4;
export function DiscoverContent({ open, load, retry, howChecks, port }: Pick<ScreenProps, 'open'> & {
    load: import('../components/shared').LoadState<LauncherPackage[]>; retry: () => void; howChecks?: () => void;
    /** BO2Rust's state for its tile (usePortTile). */
    port?: PortTileStatus;
}) {
    const [filter, setFilter] = useState<DiscoverFilter>('All');
    const [search, setSearch] = useState('');
    const [sort, setSort] = useState<DiscoverSort>('added');
    const catalog = load.status === 'ready' ? load.data : [];
    const controls = catalog.length >= DISCOVER_CONTROLS_AT;
    const filtered = controls ? discoverCards(catalog, undefined, search, filter, sort) : sortPackages(catalog, 'added');
    const counts = discoverCounts(catalog, undefined, search);
    return <section className="discover"><div className="page-head"><h1 className="display">Discover</h1>{howChecks && <button className="btn" onClick={howChecks}>How checks work</button>}</div>
    <Status state={load} retry={retry} empty={load.status === 'ready' && catalog.length === 0}/>
    {controls && <div className="discover-controls">
        <div className="filters" role="group" aria-label="Filter">{discoverFilters.map(name => <button key={name} aria-pressed={filter === name} onClick={() => setFilter(name)}>{name} ({counts[name]})</button>)}</div>
        <label className="discover-search">Search<input type="search" value={search} onChange={event => setSearch(event.target.value)} placeholder="Games, authors, repos"/></label>
        <label className="discover-sort">Sort<select value={sort} onChange={event => setSort(event.target.value as DiscoverSort)}><option value="added">Recently added</option><option value="name">Name</option><option value="played">Recently played</option></select></label>
    </div>}
    {discoverShelves.map(shelf => {
        const items = filtered.filter(pkg => pkg.kind === shelf.kind);
        return items.length > 0 && <section className="shelf" key={shelf.kind} aria-label={shelf.title}><div className="shelf-head"><h2>{shelf.title}</h2><span className="hint">{shelf.hint}</span></div>
            <ul className="shelf-row">{items.map(pkg => <li key={pkg.id}><EntryTile pkg={pkg} open={open} port={port}/></li>)}</ul></section>;
    })}
    {controls && filtered.length === 0 && <div className="state-box"><p>No packages match this filter.</p><button className="btn" onClick={() => { setFilter('All'); setSearch(''); }}>Show everything</button></div>}
  </section>;
}
const installedStates: DeploymentState[] = ['installed', 'playing', 'drift-blocked', 'recovered', 'starting'];
/**
 * Installed, from the ledger; BO2Rust (no ledger: always `fresh` in the catalog) once its port-status
 * says it runs or every setup step is done (My games, 2026-11-30). `port` omitted: the catalog alone.
 */
export const isInstalled = (pkg: LauncherPackage, port?: PortTileStatus): boolean => {
    const status = portKnown(pkg, port);
    return installedStates.includes(pkg.state) || (status !== null && (status.session.running || portReady({ status })));
};
/** The most recent entry to come back to: a running BO2Rust, then last played and installed, then installed, then featured. */
export function jumpBackIn(catalog: LauncherPackage[], port?: PortTileStatus): LauncherPackage | undefined {
    const installed = catalog.filter(pkg => isInstalled(pkg, port));
    return installed.find(pkg => portKnown(pkg, port)?.session.running) ?? sortPackages(installed.filter(pkg => pkg.lastPlayedAt), 'played')[0] ?? installed[0] ?? catalog.find(pkg => pkg.featured) ?? catalog[0];
}
type GamesData = { catalog: LauncherPackage[]; games: Awaited<ReturnType<LauncherApi['detectGames']>> };
export function MyGames({ api, revision, open, updates }: ScreenProps & { updates?: () => void }) {
    const [load, retry] = useLoad(async () => { const [catalog, games] = await Promise.all([api.listCatalog(), api.detectGames()]); return { catalog, games }; }, revision, { api, memo: 'library' });
    // Read on its own, so a slow or failed port-status never holds up or fails the screen.
    const port = usePortTile(api, revision, load.status === 'ready' ? load.data.catalog : null);
    const [setupFilter, setSetupFilter] = useState<LibrarySetupFilter>('all');
    const [platformFilter, setPlatformFilter] = useState<LibraryPlatformFilter>('all');
    return <MyGamesContent load={load} retry={retry} open={open} updates={updates} port={port}
        setupFilter={setupFilter} setSetupFilter={setSetupFilter} platformFilter={platformFilter} setPlatformFilter={setPlatformFilter}/>;
}
export function gameState(game: GamesData['games'][number]): { label: string; tone: TileTone } {
    return game.policy === 'mods-off' ? { label: 'Mods off', tone: 'warn' } : game.version === 'account' ? { label: 'Account', tone: 'plain' } : { label: 'Found', tone: 'plain' };
}
const librarySetupFilters = { all: 'All setup statuses', installed: 'Installed', setup: 'Ready to set up' } as const;
type LibrarySetupFilter = keyof typeof librarySetupFilters;
const libraryPlatformFilters = { all: 'All platforms', windows: 'Windows', macos: 'macOS', unknown: 'Platform not listed' } as const;
type LibraryPlatformFilter = keyof typeof libraryPlatformFilters;

export function MyGamesContent({ load, retry, open, updates, port, setupFilter = 'all', setSetupFilter, platformFilter = 'all', setPlatformFilter }: Pick<ScreenProps, 'open'> & {
    load: import('../components/shared').LoadState<GamesData>;
    retry: () => void;
    /** Opens the Updates view (HX14). */
    updates?: () => void;
    /** BO2Rust's state for its tile (usePortTile). */
    port?: PortTileStatus;
    setupFilter?: LibrarySetupFilter;
    setSetupFilter?: (value: LibrarySetupFilter) => void;
    platformFilter?: LibraryPlatformFilter;
    setPlatformFilter?: (value: LibraryPlatformFilter) => void;
}) {
    const data = load.status === 'ready' ? load.data : null;
    const packages = data?.catalog ?? [];
    const hasPlatforms = packages.some(pkg => pkg.listedPlatforms?.length);
    const platform = hasPlatforms ? platformFilter : 'all';
    const matching = packages.filter(pkg => platform === 'all' || (platform === 'unknown'
        ? !pkg.listedPlatforms?.length : pkg.listedPlatforms?.includes(platform)));
    // BO2Rust's heading follows its port-status, like its tile (isInstalled with `port`).
    const installed = matching.filter(pkg => isInstalled(pkg, port));
    const toSetUp = matching.filter(pkg => !isInstalled(pkg, port) && primaryAction(pkg).kind !== 'get-game');
    const installedForLocations = setupFilter === 'setup' ? [] : installed;
    const noMatches = setupFilter === 'installed' ? !installed.length : setupFilter === 'setup' ? !toSetUp.length
        : platform !== 'all' && !installed.length && !toSetUp.length;
    return <section className="my-games"><div className="page-head"><h1 className="display">My games</h1><span className="hint">Every install is recorded, so Remove can put the original files back.</span>{updates && <button className="btn" onClick={updates}>{updateTexts.open}</button>}</div><Status state={load} retry={retry}/>{data && <>
    <div className="discover-controls"><label className="discover-sort">Setup status
        <select value={setupFilter} onChange={event => {
            const value = event.currentTarget.value;
            if (Object.hasOwn(librarySetupFilters, value)) setSetupFilter?.(value as LibrarySetupFilter);
        }}>{Object.entries(librarySetupFilters).map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select>
    </label>{hasPlatforms && <label className="discover-sort">Catalog platform
        <select value={platform} onChange={event => {
            const value = event.currentTarget.value;
            if (Object.hasOwn(libraryPlatformFilters, value)) setPlatformFilter?.(value as LibraryPlatformFilter);
        }}>{Object.entries(libraryPlatformFilters).map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select>
    </label>}</div>
    {noMatches && <div className="state-box"><p role="status">{platform === 'all' ? 'No library entries match this setup status.' : 'No package entries match these filters.'}</p>
        {platform === 'all' ? <button className="btn" onClick={() => setSetupFilter?.('all')}>Show all setup statuses</button>
            : <button className="btn" onClick={() => { setSetupFilter?.('all'); setPlatformFilter?.('all'); }}>Clear filters</button>}</div>}
    {!noMatches && setupFilter !== 'setup' && <section className="shelf" aria-label="Installed"><div className="shelf-head"><h2>Installed</h2></div>{installed.length === 0 ? <div className="state-box"><p>Nothing installed yet.</p><span className="hint">Set up a game from Discover to see it here.</span></div> : <ul className="shelf-row">{installed.map(pkg => <li key={pkg.id}><EntryTile pkg={pkg} open={open} port={port}/></li>)}</ul>}</section>}
    {(data.games.length > 0 || installedForLocations.length > 0) && <details className="panel install-locations">
        <summary>Installation locations</summary>
        <p className="hint">Detected game folders and recorded package folders on this device.</p>
        <dl>
            {data.games.map(game => <div key={`game:${game.id}`}><dt>{game.title} <span className="hint">(game)</span></dt>
                <dd>{game.installLocation ? <code>{game.installLocation}</code> : 'Folder not reported'}</dd></div>)}
            {installedForLocations.map(pkg => <div key={`package:${pkg.id}`}><dt>{pkg.displayTitle} <span className="hint">(package)</span></dt>
                <dd>{pkg.installLocation ? <code>{pkg.installLocation}</code> : 'Folder not reported'}</dd></div>)}
        </dl>
    </details>}
    {setupFilter !== 'installed' && toSetUp.length > 0 && <section className="shelf" aria-label="Ready to set up"><div className="shelf-head"><h2>Ready to set up</h2><span className="hint">You have the game these need.</span></div><ul className="shelf-row">{toSetUp.map(pkg => <li key={pkg.id}><EntryTile pkg={pkg} open={open} port={port}/></li>)}</ul></section>}
    <section className="shelf" aria-label="Games on this PC"><div className="shelf-head"><h2>Games on this PC</h2><span className="hint">Found in Steam and the Microsoft Store.</span></div>{data.games.length === 0 ? <div className="state-box">No games found.</div> : <ul className="shelf-row">{data.games.map(game => { const state = gameState(game); return <li key={game.id}><GameTile title={game.title} games={[game.id]} fallback={game.title.slice(0, 2).toUpperCase()} detail={`${game.source} · ${game.version}${game.note ? ` · ${game.note}` : ''}`} state={state.label} tone={state.tone}/></li>; })}</ul>}</section>
  </>}</section>;
}
export function Create({ api, revision }: {
    api: LauncherApi;
    revision: number;
}) {
    return features.create ? <MockCreate api={api} revision={revision}/> : null;
}
function MockCreate({ api, revision }: { api: LauncherApi; revision: number }) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision);
    return <section><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.length === 0}/>{load.status === 'ready' && load.data.length > 0 && <div className="panel create-panel"><span className="eyebrow">Create</span><h1 className="display">Build a mod with your coding agent</h1><p>Copy the nosblox package guide into Claude Code or Codex, say which games you want to combine, and test your build here with live logs. Publishing signs your release with your Nostr key.</p><div className="actions"><button className="btn" disabled>Copy package guide</button><button className="btn" disabled>Open a local project</button></div><p className="hint">Coming later.</p></div>}</section>;
}
