import { features } from '../features';
import { useState } from 'react';
import type { LauncherApi, LauncherPackage, PrimaryAction } from '../api/types';
import { primaryAction } from '../api/policy';
import { gameLookup } from '../api/fixtures';
import './discover.css';
import { PackageCard } from '../components/PackageCard';
import { Cover, Thumbnail } from '../components/Cover';
import { Badge, Status, useLoad } from '../components/shared';
type ScreenProps = {
    api: LauncherApi;
    revision: number;
    open: (id: string, play?: boolean) => void;
};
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
        case 'setup': return 'Set up & play';
        case 'get-game': return `Get ${action.gameName}`;
        case 'blocked': return 'Launch blocked';
        case 'playing': return 'Playing';
    }
}
export function DiscoverHero({ pkg, open }: { pkg: LauncherPackage; open: ScreenProps['open'] }) {
    const action = primaryAction(pkg);
    return <article className="feature"><Cover games={pkg.games} port={pkg.kind === 'port'} lazy={false}/><div className="feature-body">
        <div className="row"><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge>{pkg.multiplayer && <Badge>Multiplayer</Badge>}<Badge>Free</Badge>{pkg.maturity && <Badge>{pkg.maturity}</Badge>}</div>
        <h1 className="display">{pkg.displayTitle}</h1><p>{pkg.description}</p>
        <div className={`ready ${pkg.gamePresent ? 'ok-text' : 'warn-text'}`}><span aria-hidden="true">{pkg.gamePresent ? '✓' : '!'}</span> {pkg.readiness}</div>
        {action.kind === 'setup' && <ol className="hero-steps" aria-label="Setup steps">{action.steps.map((step, index) => <li key={index}>{step}</li>)}</ol>}
        {action.kind === 'blocked' && <p id="hero-blocked-reason" className="hero-reason">{action.reason}</p>}
        <div className="actions"><button className={`btn ${action.kind === 'play' || action.kind === 'setup' ? 'btn-play' : ''}`} disabled={action.kind === 'blocked' || action.kind === 'playing'} aria-describedby={action.kind === 'blocked' ? 'hero-blocked-reason' : undefined} onClick={() => open(pkg.id, action.kind === 'play' || action.kind === 'setup')}>{heroLabel(action)}</button><button className="btn" onClick={() => open(pkg.id)}>Details</button></div>
    </div></article>;
}
export function Discover({ api, revision, open }: ScreenProps) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision, { api, memo: 'catalog' });
    return <DiscoverContent api={api} open={open} load={load} retry={retry}/>;
}
export function DiscoverContent({ api, open, load, retry }: Pick<ScreenProps, 'api' | 'open'> & {
    load: import('../components/shared').LoadState<LauncherPackage[]>; retry: () => void;
}) {
    const [filter, setFilter] = useState<DiscoverFilter>('All');
    const [search, setSearch] = useState('');
    const [sort, setSort] = useState<DiscoverSort>('added');
    const catalog = load.status === 'ready' ? load.data : [];
    const featured = catalog.find(pkg => pkg.featured);
    const filtered = discoverCards(catalog, featured?.id, search, filter, sort);
    const counts = discoverCounts(catalog, featured?.id, search);
    return <section className="discover"><Status state={load} retry={retry} empty={load.status === 'ready' && catalog.length === 0}/>
    {featured && <DiscoverHero pkg={featured} open={open}/>}
    {catalog.length > 0 && (features.exampleCatalog || catalog.some(pkg => pkg.id !== featured?.id)) && <><div className="section-head"><h2>All games</h2></div><div className="discover-controls">
        <div className="filters" role="group" aria-label="Filter">{discoverFilters.map(name => <button key={name} aria-pressed={filter === name} onClick={() => setFilter(name)}>{name} ({counts[name]})</button>)}</div>
        <label className="discover-search">Search<input type="search" value={search} onChange={event => setSearch(event.target.value)} placeholder="Games, authors, repos"/></label>
        <label className="discover-sort">Sort<select value={sort} onChange={event => setSort(event.target.value as DiscoverSort)}><option value="added">Recently added</option><option value="name">Name</option><option value="played">Recently played</option></select></label>
    </div><div className="grid">{filtered.map(pkg => <PackageCard key={pkg.id} pkg={pkg} api={api} open={open}/>)}</div>{filtered.length === 0 && <div className="state-box"><p>No packages match this filter.</p><button className="btn" onClick={() => { setFilter('All'); setSearch(''); }}>Clear search and filter</button></div>}</>}
  </section>;
}
export function Library({ api, revision, open }: ScreenProps) {
    const [load, retry] = useLoad(async () => { const [catalog, games] = await Promise.all([api.listCatalog(), api.detectGames()]); return { catalog, games }; }, revision, { api, memo: 'library' });
    return <LibraryContent load={load} retry={retry} open={open}/>;
}
export function LibraryContent({ load, retry, open }: Pick<ScreenProps, 'open'> & {
    load: import('../components/shared').LoadState<{ catalog: LauncherPackage[]; games: Awaited<ReturnType<LauncherApi['detectGames']>> }>;
    retry: () => void;
}) {
    const data = load.status === 'ready' ? load.data : null;
    const installed = data?.catalog.filter(p => ['installed', 'playing', 'drift-blocked', 'recovered', 'starting'].includes(p.state)) ?? [];
    return <section><div className="section-head first"><h1 className="display">Library</h1><span className="hint">Every install is recorded.</span></div><Status state={load} retry={retry}/>{data && <>
    <div className="section-head"><h2>Installed</h2><span className="hint">Uninstall can restore the original files.</span></div>{installed.length === 0 ? <div className="state-box"><p>No packages installed yet.</p><span className="hint">Play a package from Discover to add it to your library.</span></div> : <div className="lib-table">{installed.map(pkg => <div className="lib-row" key={pkg.id}><Thumbnail games={pkg.games} fallback={pkg.kind === 'port' ? 'RS' : gameLookup[pkg.games[0]!]?.badge ?? 'SK'}/><div><div className="lib-name">{pkg.title}</div><div className="lib-sub">{pkg.version} · {pkg.state === 'drift-blocked' ? 'Version mismatch · launch blocked' : pkg.state === 'recovered' ? 'Recovered after reboot · no session running' : pkg.state}</div></div><button className="btn" onClick={() => open(pkg.id)}>Open</button></div>)}</div>}
    <div className="section-head"><h2>Games on this PC</h2></div><p className="hint">Your games from Steam and the Microsoft Store.</p>{data.games.length === 0 ? <div className="state-box">No games found.</div> : <div className="lib-table">{data.games.map(game => <div className="lib-row" key={game.id}><Thumbnail games={[game.id]} fallback={game.title.slice(0, 2).toUpperCase()}/><div><div className="lib-name">{game.title}</div><div className="lib-sub">{game.source} · {game.version} · {game.note}</div></div><Badge kind={game.policy === 'mods-off' ? 'warn' : 'plain'}>{game.policy === 'mods-off' ? 'Mods off' : game.version === 'account' ? 'Account' : 'Found'}</Badge></div>)}</div>}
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
