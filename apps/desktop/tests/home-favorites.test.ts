import { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it, vi } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { HomeFavoriteButton } from '../src/components/HomeFavorites';
import { HomeContent } from '../src/screens/HomeScreen';

// Only HomeContent's preference hook is simulated; real tiles and buttons render normally.
const hooks = vi.hoisted(() => ({ active: false, next: 0, values: [] as unknown[], cleanup: undefined as (() => void) | undefined }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            if (!hooks.active) return actual.useState(initial);
            const slot = hooks.next++;
            if (!(slot in hooks.values)) hooks.values[slot] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.values[slot], (next: T) => { hooks.values[slot] = next; }];
        },
        useRef: <T,>(initial: T) => {
            if (!hooks.active) return actual.useRef(initial);
            const slot = hooks.next++;
            if (!(slot in hooks.values)) hooks.values[slot] = { current: initial };
            return hooks.values[slot];
        },
        useEffect: (...args: Parameters<typeof actual.useEffect>) => {
            if (!hooks.active) return actual.useEffect(...args);
            if (!hooks.cleanup) hooks.cleanup = args[0]() || undefined;
        },
    };
});
function unmount() {
    hooks.cleanup?.();
    hooks.cleanup = undefined;
    hooks.values = [];
}
function elements(node: unknown): ReactElement<Record<string, unknown>>[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}

it.each(['queued changes', 'detached Home'])('keeps saved catalog pins through %s, restores IDs and unpins', scenario => {
    const key = 'nosblox.home-favorites';
    const values = new Map([[key, JSON.stringify(['missing-catalog-entry'])]]);
    vi.stubGlobal('localStorage', {
        getItem: (name: string) => values.get(name) ?? null,
        setItem: (name: string, value: string) => { values.set(name, value); },
        removeItem: (name: string) => { values.delete(name); },
    });
    const mod = { ...catalogFixtures[0]!, id: 'example-mod', displayTitle: 'A demo mod', state: 'installed' as const };
    const port = { ...catalogFixtures.find(pkg => pkg.kind === 'port')!, id: 'example-port', displayTitle: 'A demo port' };
    const no = () => {};
    const home = (catalog = [mod, port]) => {
        hooks.active = true; hooks.next = 0;
        try {
            return HomeContent({ load: { status: 'ready', data: catalog }, retry: no, open: no, online: null, together: no, discover: no });
        } finally { hooks.active = false; }
    };
    const shelf = (tree: unknown) => elements(tree).find(el => el.props['aria-label'] === 'Favorites');
    const pick = (tree: unknown, id: string) => elements(tree).find(el => el.type === HomeFavoriteButton && (el.props.pkg as { id: string }).id === id);
    const click = (tree: unknown, id: string) => {
        const control = pick(tree, id);
        expect(control).toBeDefined();
        const button = HomeFavoriteButton(control!.props as unknown as Parameters<typeof HomeFavoriteButton>[0]);
        (button!.props.onClick as () => void)();
    };
    try {
        const firstPaint = home();
        expect(shelf(firstPaint)).toBeUndefined(); // Missing entries stay out of the shelf.
        click(firstPaint, port.id);
        click(scenario === 'queued changes' ? firstPaint : home(), mod.id);
        expect(JSON.parse(values.get(key)!)).toEqual(['missing-catalog-entry', port.id, mod.id]);
        unmount(); // Fresh mount reloads saved IDs without a backend request.
        const restored = home([{ ...mod, displayTitle: 'Renamed mod' }, port]);
        const html = renderToStaticMarkup(shelf(restored)!);
        expect(html.indexOf('A demo port')).toBeLessThan(html.indexOf('Renamed mod'));
        expect(html.match(/aria-pressed="true"/g)).toHaveLength(2);
        if (scenario === 'detached Home') {
            click(firstPaint, mod.id);
            expect(JSON.parse(values.get(key)!)).toEqual(['missing-catalog-entry', port.id, mod.id]);
        }
        click(shelf(restored), mod.id);
        click(shelf(home()), port.id);
        expect(shelf(home())).toBeUndefined();
    } finally {
        unmount();
        vi.unstubAllGlobals();
    }
});
