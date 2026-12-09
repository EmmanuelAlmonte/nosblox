import type { LauncherApi, LauncherPackage } from '../api/types';
import { EntryTile, type PortTileStatus } from '../components/EntryTile';
import { homeFavorites, HomeFavoriteButton, useHomeFavorites } from '../components/HomeFavorites';
import { features } from '../features';
import { onlineLabel } from '../components/railSocial';
import { Status, useLoad, type LoadState } from '../components/shared';
import { DiscoverHero, isInstalled, jumpBackIn, sortPackages, usePortTile } from './CatalogScreens';
// Home (hub-redesign.md 6.1): jump back in, your games, friends online.

export function Home({ api, revision, open, online, together, discover }: {
    api: LauncherApi; revision: number;
    open: (id: string, play?: boolean) => void;
    /** Friends online from the rail summary; null when it could not be read. */
    online: number | null;
    together: () => void;
    discover: () => void;
}) {
    const [load, retry] = useLoad(() => api.listCatalog(), revision, { api, memo: 'catalog' });
    const port = usePortTile(api, revision, load.status === 'ready' ? load.data : null);
    return <HomeContent load={load} retry={retry} open={open} online={online} together={together} discover={discover} port={port}/>;
}
/** Installed entries first (most recently played first), then the rest; never the hero twice. BO2Rust counts as installed by its port-status. */
export function yourGames(catalog: LauncherPackage[], heroId: string | undefined, port?: PortTileStatus): LauncherPackage[] {
    const rest = catalog.filter(pkg => pkg.id !== heroId);
    return [...sortPackages(rest.filter(pkg => isInstalled(pkg, port)), 'played'), ...sortPackages(rest.filter(pkg => !isInstalled(pkg, port)), 'added')];
}
export function HomeContent({ load, retry, open, online, together, discover, port }: Omit<Parameters<typeof Home>[0], 'api' | 'revision'> & {
    load: LoadState<LauncherPackage[]>; retry: () => void;
    /** BO2Rust's state for its tile (usePortTile). */
    port?: PortTileStatus;
}) {
    const catalog = load.status === 'ready' ? load.data : [];
    // The hero and the shelf read BO2Rust's port-status too, as its tile does (no extra read).
    const hero = jumpBackIn(catalog, port);
    const shelf = yourGames(catalog, hero?.id, port);
    const favorites = useHomeFavorites();
    const pinned = homeFavorites(catalog, favorites.ids);
    const pin = (pkg: LauncherPackage) => <HomeFavoriteButton pkg={pkg} pinned={favorites.ids.includes(pkg.id)} toggle={favorites.toggle}/>;
    const tile = (pkg: LauncherPackage) => <li className="home-pin-card" key={pkg.id}>
        <EntryTile pkg={pkg} open={open} port={port}/>{pin(pkg)}
    </li>;
    return <section className="home">{!hero && <h1 className="display">Home</h1>}
        <Status state={load} retry={retry} empty={load.status === 'ready' && catalog.length === 0}/>
        {hero && <div className="home-pin-card"><DiscoverHero pkg={hero} open={open} port={port} eyebrow={isInstalled(hero, port) ? 'Jump back in' : 'Start here'}/>{pin(hero)}</div>}
        {favorites.error && <p className="error-text" role="alert">Could not save favorites on this device.</p>}
        {pinned.length > 0 && <section className="shelf" aria-label="Favorites"><div className="shelf-head"><h2>Favorites</h2><span className="hint">Pinned on this device</span></div>
            <ul className="shelf-row">{pinned.map(tile)}</ul></section>}
        {shelf.length > 0 && <section className="shelf" aria-label="Your games"><div className="shelf-head"><h2>Your games</h2><button className="small-btn" onClick={discover}>See all in Discover</button></div>
            <ul className="shelf-row">{shelf.map(tile)}</ul></section>}
        {features.friends && <section className="shelf" aria-label="Friends online"><div className="shelf-head"><h2>Friends online</h2><button className="small-btn" onClick={together}>Play together</button></div>
            <p className="hint">{online === null ? 'Friends appear here once you add them in Play together.' : onlineLabel(online) + '.'}</p></section>}
    </section>;
}
