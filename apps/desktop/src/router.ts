// The window's pages and where Back goes (hub redesign HX4, hub-redesign.md 6.1).
// Pure functions so the back behaviour is tested without a DOM.
export const navPages = ['home', 'games', 'discover', 'together', 'profile'] as const;
export type NavPage = typeof navPages[number];
/** `create` is the mock-only Create preview; `package`, `how-checks` and `updates` are opened from other pages. */
export type Page = NavPage | 'create' | 'package' | 'how-checks' | 'updates';
export const pageNames: Record<Page, string> = {
    home: 'Home', games: 'My games', discover: 'Discover', together: 'Play together', profile: 'Profile',
    create: 'Create', package: 'Game', 'how-checks': 'How checks work', updates: 'Updates',
};
/**
 * A step of the item page that a link preselects (HX14): `update` opens the update's first step,
 * `remove` and `repair` their confirmation, `approve` the consent screen. A flow only opens a
 * dialog or a step; every change still needs its own click there.
 */
export type ItemFlow = 'update' | 'remove' | 'approve' | 'repair';
export interface Route {
    page: Page;
    packageId: string;
    autoPlay: boolean;
    /** The item page step to open, or null. Only `openPackage` sets it; every other move clears it. */
    flow: ItemFlow | null;
    /** Pages to return to, oldest first. A rail choice starts a new trail. */
    trail: Page[];
}
const MAX_TRAIL = 20;
/** Page names from older builds and review URLs. */
export function pageFromName(name: string | null | undefined): Page | null {
    if (name === 'library') return 'games';
    if (name === 'settings') return 'profile';
    return name && Object.hasOwn(pageNames, name) ? name as Page : null;
}
export function startRoute(page: Page = 'home', packageId = 'skycraft'): Route {
    // Updates opens from My games (hub-redesign.md 6.1: installed entries live there).
    const trail: Page[] = page === 'updates' ? ['games'] : page === 'package' || page === 'how-checks' ? ['home'] : [];
    return { page, packageId, autoPlay: false, flow: null, trail };
}
/** A rail choice: that page, with nothing to go back to. */
export function goTo(route: Route, page: Page): Route {
    return { ...route, page, autoPlay: false, flow: null, trail: [] };
}
function push(route: Route): Page[] {
    // Opening a second game from a game page replaces it, so Back skips the first game.
    return route.page === 'package' ? route.trail : [...route.trail, route.page].slice(-MAX_TRAIL);
}
export function openPackage(route: Route, packageId: string, autoPlay = false, flow: ItemFlow | null = null): Route {
    // A flow never comes with autoPlay: it opens a step, it never starts anything.
    return { page: 'package', packageId, autoPlay: flow ? false : autoPlay, flow, trail: push(route) };
}
export function openPage(route: Route, page: Page): Route {
    if (route.page === page) return route;
    return { ...route, page, autoPlay: false, flow: null, trail: [...route.trail, route.page].slice(-MAX_TRAIL) };
}
/** Back returns to the page this one was opened from; Home when there is none. */
export function goBack(route: Route): Route {
    const previous = route.trail.at(-1) ?? 'home';
    return { ...route, page: previous, autoPlay: false, flow: null, trail: route.trail.slice(0, -1) };
}
export function backTarget(route: Route): Page {
    return route.trail.at(-1) ?? 'home';
}
/** The rail item to highlight: the page itself, or the rail page the current one was opened from. */
export function railSection(route: Route): NavPage | null {
    const isNav = (page: Page): page is NavPage => (navPages as readonly string[]).includes(page);
    if (isNav(route.page)) return route.page;
    for (let i = route.trail.length - 1; i >= 0; i--) {
        const page = route.trail[i]!;
        if (isNav(page)) return page;
    }
    return null;
}
