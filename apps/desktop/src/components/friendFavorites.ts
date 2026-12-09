// Local preference only: favorites are neither published nor synced across devices.
const prefix = 'nosblox.friend-favorites.';
const maxFriends = 5_000; // Matches the social contact limit.
export const isFriendKey = (value: unknown): value is string => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value);

export function readFriendFavorites(owner: string | null): ReadonlySet<string> {
    if (!isFriendKey(owner)) return new Set();
    try {
        const raw: unknown = JSON.parse(globalThis.localStorage.getItem(prefix + owner) ?? 'null');
        if (Array.isArray(raw)) return new Set(raw.slice(0, maxFriends).filter(isFriendKey));
    } catch { /* Unavailable or invalid preferences are equivalent to no pins. */ }
    return new Set();
}

export function writeFriendFavorites(owner: string, keys: ReadonlySet<string>): boolean {
    if (!isFriendKey(owner) || keys.size > maxFriends) return false;
    try {
        if (keys.size) globalThis.localStorage.setItem(prefix + owner, JSON.stringify([...keys]));
        else globalThis.localStorage.removeItem(prefix + owner);
        return true;
    } catch {
        return false;
    }
}

// Keep the existing order within the pinned and unpinned groups.
export function favoritesFirst<T extends { pubkey: string }>(contacts: readonly T[], favorites: ReadonlySet<string>): readonly T[] {
    if (!favorites.size) return contacts;
    const pinned: T[] = [], rest: T[] = [];
    for (const contact of contacts) (favorites.has(contact.pubkey) ? pinned : rest).push(contact);
    return pinned.concat(rest);
}
