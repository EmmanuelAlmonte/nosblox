// Stale-while-revalidate reads for the real API. Each CLI read costs 1–2 seconds (the host
// spawns the CLI per call), so a repeat read returns the last result at once and refreshes
// it in the background; concurrent reads of one command share one call. Mutations invalidate
// the reads they can change, so the next read waits for fresh data instead of serving the old.

/** Optional API surface: screens use it to show the last data at once and to hear when it changes. */
export interface DataCache {
    /** Bumped by every invalidation; data remembered under an older generation is not shown. */
    dataGeneration(): number;
    /** Called when a background refresh brought different data, or after an invalidation. */
    onDataChange(listener: () => void): () => void;
}
export function dataCache(api: unknown): DataCache | null {
    const candidate = api as Partial<DataCache> | null;
    return candidate && typeof candidate.dataGeneration === 'function' && typeof candidate.onDataChange === 'function' ? candidate as DataCache : null;
}

/** A read younger than this is served without a background refresh. */
export const FRESH_MS = 2_000;

interface Entry { has: boolean; value: unknown; json: string; at: number; inflight: Promise<unknown> | null }

export class ReadCache implements DataCache {
    private entries = new Map<string, Entry>();
    private generation = 0;
    private listeners = new Set<() => void>();
    constructor(private readonly now: () => number = () => Date.now(), private readonly freshMs = FRESH_MS) {}
    dataGeneration(): number { return this.generation; }
    onDataChange(listener: () => void): () => void {
        this.listeners.add(listener);
        return () => { this.listeners.delete(listener); };
    }
    /** Share pending reads. Return stale data during refresh unless the caller needs a fresh result. */
    read<T>(key: string, load: () => Promise<T>, waitForRefresh = false): Promise<T> {
        let entry = this.entries.get(key);
        if (!entry) { entry = { has: false, value: undefined, json: '', at: 0, inflight: null }; this.entries.set(key, entry); }
        if (!entry.has) return this.load(key, entry, load);
        // A background failure keeps the last good value; the next read tries again.
        if (this.now() - entry.at >= this.freshMs) {
            const refresh = this.load(key, entry, load);
            if (waitForRefresh) return refresh;
            refresh.catch(() => undefined);
        }
        return Promise.resolve(entry.value as T);
    }
    private load<T>(key: string, entry: Entry, load: () => Promise<T>): Promise<T> {
        if (entry.inflight) return entry.inflight as Promise<T>;
        const call: Promise<T> = load().then(value => {
            // Invalidated while in flight: the result may predate the mutation, so it is not kept.
            if (this.entries.get(key) !== entry) return value;
            const json = JSON.stringify(value) ?? '';
            const changed = entry.has && entry.json !== json;
            Object.assign(entry, { has: true, value, json, at: this.now() });
            if (changed) this.emit();
            return value;
        }).finally(() => { if (entry.inflight === call) entry.inflight = null; });
        entry.inflight = call;
        return call;
    }
    /**
     * Drops every read whose key matches without announcing a change: the next read waits for the
     * CLI, and the caller tells its own listeners (SL4: the session-changed event re-reads quietly).
     */
    forget(match: (key: string) => boolean): void {
        for (const key of [...this.entries.keys()]) if (match(key)) this.entries.delete(key);
    }
    /** Drops every read whose key matches, so the next read waits for the CLI. */
    invalidate(match: (key: string) => boolean): void {
        for (const key of [...this.entries.keys()]) if (match(key)) this.entries.delete(key);
        this.generation += 1;
        this.emit();
    }
    private emit(): void { for (const listener of [...this.listeners]) listener(); }
}

// Screen-level memory: the last data each screen showed, per API object, so a revisit renders
// it at once. It is forgotten when the API's data generation moves on (after a mutation).
const memory = new WeakMap<object, Map<string, { generation: number; data: unknown }>>();
const generationOf = (api: object): number => dataCache(api)?.dataGeneration() ?? 0;
/** `generation` is the API's data generation when the load started, so data that predates a mutation is never recalled. */
export function remember(api: object, key: string, data: unknown, generation = generationOf(api)): void {
    if (generation !== generationOf(api)) return;
    let store = memory.get(api);
    if (!store) { store = new Map(); memory.set(api, store); }
    store.set(key, { generation, data });
}
export function recall<T>(api: object, key: string): T | undefined {
    const entry = memory.get(api)?.get(key);
    return entry && entry.generation === generationOf(api) ? entry.data as T : undefined;
}
