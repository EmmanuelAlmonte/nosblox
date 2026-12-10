export const storageLabels = { builds: 'Builds', archives: 'Archives', logs: 'Logs' } as const;
type StorageCategory = keyof typeof storageLabels;
interface StorageUsage { bytes: number; partial: boolean }
export type StorageBreakdown = Record<StorageCategory, StorageUsage>;
const unavailable = 'Could not read NosBlox storage on this device.';

export function readStorage(value: unknown): StorageBreakdown {
    if (typeof value !== 'object' || value === null) throw new Error(unavailable);
    const row = (category: StorageCategory): StorageUsage => {
        const entry = (value as Record<string, unknown>)[category];
        if (typeof entry !== 'object' || entry === null) throw new Error(unavailable);
        const { bytes, partial } = entry as Partial<StorageUsage>;
        if (typeof bytes !== 'number' || !Number.isFinite(bytes) || !Number.isInteger(bytes) || bytes < 0
            || typeof partial !== 'boolean') throw new Error(unavailable);
        return { bytes, partial };
    };
    return { builds: row('builds'), archives: row('archives'), logs: row('logs') };
}

export async function getStorageBreakdown(): Promise<StorageBreakdown> {
    try {
        const core = window.__TAURI__?.core;
        if (!core) throw new Error(unavailable);
        return readStorage(await core.invoke('storage_breakdown'));
    } catch {
        throw new Error(unavailable);
    }
}

export function formatStorage(bytes: number, lowerBound = false): string {
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB', 'EiB'];
    // The native u64 can round in transit above JS's safe integer range.
    // Step conservatively below that approximation before choosing the unit.
    const counted = lowerBound && !Number.isSafeInteger(bytes) ? bytes - bytes * Number.EPSILON : bytes;
    let size = counted;
    let index = 0;
    while (size >= 1024 && index < units.length - 1) {
        size /= 1024;
        index++;
    }
    // Divide exact integers before formatting: an "at least" amount must
    // never round up to the next tenth, even right below a unit boundary.
    if (lowerBound) size = Number(BigInt(counted) * 10n / (1024n ** BigInt(index))) / 10;
    return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(size)} ${units[index]}`;
}
