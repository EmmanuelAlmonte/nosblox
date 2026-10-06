import { useState } from 'react';
import type { LauncherApi, LauncherPackage } from '../api/types';
import { Cover } from '../components/Cover';
import { Badge, Status, useLoad } from '../components/shared';
type ScreenProps = {
    api: LauncherApi;
    revision: number;
    open: (id: string, play?: boolean) => void;
};
export function Discover({ api, revision, open }: ScreenProps) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision);
    const [filter, setFilter] = useState('All');
    const catalog = load.status === 'ready' ? load.data : [];
    const featured = catalog.find(p => p.id === 'skycraft');
    const filtered = catalog.filter(p => filter === 'All' || (filter === 'Mashups' && p.kind === 'passthrough') || (filter === 'Native ports' && p.kind === 'port') || (filter === 'Ready to play' && p.ready && p.trust !== 'Blocked'));
    return <section><Status state={load} retry={retry} empty={load.status === 'ready' && catalog.length === 0}/>
    {featured && <article className="feature"><Cover games={featured.games}/><div className="feature-body"><div className="row"><Badge kind="mashup">Mashup</Badge><Badge>Multiplayer</Badge><Badge>Free</Badge></div><h1 className="display">SkyCraft</h1><p>{featured.description}</p><div className={`ready ${featured.gamePresent ? 'ok-text' : 'warn-text'}`}>{featured.readiness}</div><div className="actions"><button className="btn btn-play" onClick={() => open(featured.id, true)}>Play</button><button className="btn" onClick={() => open(featured.id)}>Details</button></div></div></article>}
    {catalog.length > 0 && <><div className="section-head"><h2>Discover</h2><div className="filters" role="group" aria-label="Filter">{['All', 'Mashups', 'Native ports', 'Ready to play'].map(name => <button key={name} aria-pressed={filter === name} onClick={() => setFilter(name)}>{name}</button>)}</div></div><div className="grid">{filtered.map(pkg => <PackageCard key={pkg.id} pkg={pkg} open={open}/>)}</div>{filtered.length === 0 && <div className="state-box"><p>No packages match this filter.</p><button className="btn" onClick={() => setFilter('All')}>Show all</button></div>}</>}
  </section>;
}
function PackageCard({ pkg, open }: {
    pkg: LauncherPackage;
    open: ScreenProps['open'];
}) {
    return <button className="card" onClick={() => open(pkg.id)} aria-label={`${pkg.title}, ${pkg.kind === 'port' ? 'Native port' : 'Mashup'}, ${pkg.readiness}`}><Cover games={pkg.games} port={pkg.kind === 'port'}/><span className="card-body"><span className="row"><span className="card-title">{pkg.title}</span><Badge kind={pkg.kind === 'port' ? 'port' : 'mashup'}>{pkg.kind === 'port' ? 'Native port' : 'Mashup'}</Badge></span><span className="card-sub">{pkg.creator}</span><span className={`ready ${pkg.gamePresent ? 'ok-text' : 'warn-text'}`}>{pkg.readiness}</span></span></button>;
}
export function Library({ api, revision, open }: ScreenProps) {
    const [load, retry] = useLoad(async () => ({ catalog: await api.listCatalog(), games: await api.detectGames() }), revision);
    const data = load.status === 'ready' ? load.data : null;
    const installed = data?.catalog.filter(p => ['installed', 'playing', 'drift-blocked', 'recovered', 'starting'].includes(p.state)) ?? [];
    return <section><div className="section-head first"><h1 className="display">Library</h1><span className="hint">Every install is recorded.</span></div><Status state={load} retry={retry}/>{data && <>
    <div className="section-head"><h2>Installed</h2><span className="hint">Uninstall can restore the original files.</span></div>{installed.length === 0 ? <div className="state-box"><p>No packages installed yet.</p><span className="hint">Play a package from Discover to add it to your library.</span></div> : <div className="lib-table">{installed.map(pkg => <div className="lib-row" key={pkg.id}><span className="gicon">{pkg.kind === 'port' ? 'RS' : 'SK'}</span><div><div className="lib-name">{pkg.title}</div><div className="lib-sub">{pkg.version} · {pkg.state === 'drift-blocked' ? 'Version mismatch · launch blocked' : pkg.state === 'recovered' ? 'Recovered after reboot · no session running' : pkg.state}</div></div><button className="btn" onClick={() => open(pkg.id)}>Open</button></div>)}</div>}
    <div className="section-head"><h2>Games on this PC</h2></div><p className="hint">Your games from Steam and the Microsoft Store.</p>{data.games.length === 0 ? <div className="state-box">No games found.</div> : <div className="lib-table">{data.games.map(game => <div className="lib-row" key={game.id}><span className="gicon">{game.title.slice(0, 2).toUpperCase()}</span><div><div className="lib-name">{game.title}</div><div className="lib-sub">{game.source} · {game.version} · {game.note}</div></div><Badge kind={game.policy === 'mods-off' ? 'warn' : 'plain'}>{game.policy === 'mods-off' ? 'Mods off' : game.version === 'account' ? 'Account' : 'Found'}</Badge></div>)}</div>}
  </>}</section>;
}
export function Create({ api, revision }: {
    api: LauncherApi;
    revision: number;
}) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision);
    return <section><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.length === 0}/>{load.status === 'ready' && load.data.length > 0 && <div className="panel create-panel"><span className="eyebrow">Create</span><h1 className="display">Build a mod with your coding agent</h1><p>Copy the nosblox package guide into Claude Code or Codex, say which games you want to combine, and test your build here with live logs. Publishing signs your release with your Nostr key.</p><div className="actions"><button className="btn" disabled>Copy package guide</button><button className="btn" disabled>Open a local project</button></div><p className="hint">Coming later.</p></div>}</section>;
}
