import { useEffect, useRef, useState } from 'react';
import type { LauncherPackage } from '../api/types';
import './home-favorites.css';

const key = 'nosblox.home-favorites';
const validId = (value: unknown): value is string => typeof value === 'string' && /^[a-z0-9][a-z0-9_-]{0,127}$/i.test(value);

function readFavorites(): string[] {
    try {
        const raw: unknown = JSON.parse(globalThis.localStorage.getItem(key) ?? 'null');
        if (Array.isArray(raw)) return [...new Set(raw.filter(validId))];
    } catch { /* An unavailable or corrupt preference starts empty. */ }
    return [];
}

export function toggleHomeFavorite(ids: readonly string[], id: string): string[] {
    if (!validId(id)) return [...ids];
    const next = ids.includes(id) ? ids.filter(item => item !== id) : [...ids, id];
    if (next.length) globalThis.localStorage.setItem(key, JSON.stringify(next));
    else globalThis.localStorage.removeItem(key);
    return next;
}

export function useHomeFavorites() {
    const [ids, setIds] = useState(readFavorites);
    const [error, setError] = useState(false);
    const current = useRef({ active: true, ids });
    useEffect(() => {
        const view = current.current;
        view.active = true;
        return () => { view.active = false; };
    }, []);
    const toggle = (id: string) => {
        const view = current.current;
        if (!view.active) return;
        try {
            // Multiple callbacks from the same paint build on the latest
            // successful local save, not the older rendered list.
            view.ids = toggleHomeFavorite(view.ids, id);
            setIds(view.ids);
            setError(false);
        } catch {
            setError(true);
        }
    };
    return { ids, toggle, error };
}

/** Resolve saved IDs against the current catalog. Missing entries do not render ghost cards. */
export function homeFavorites(catalog: LauncherPackage[], pinned: readonly string[]): LauncherPackage[] {
    const byId = new Map(catalog.map(pkg => [pkg.id, pkg]));
    return pinned.flatMap(id => byId.get(id) ?? []);
}

export function HomeFavoriteButton({ pkg, pinned, toggle }: { pkg: LauncherPackage; pinned: boolean; toggle: (id: string) => void }) {
    if (!validId(pkg.id)) return null;
    return <button type="button" className="home-pin" aria-label={`Favorite ${pkg.displayTitle}`} aria-pressed={pinned}
        title={pinned ? 'Unpin from Home favorites' : 'Pin to Home favorites'} onClick={() => toggle(pkg.id)}>
        <span aria-hidden="true">{pinned ? '★' : '☆'}</span>
    </button>;
}
