import { safeLaunchActive } from './safeLaunch';

// A per-device preference. Native zoom lets the webview reflow the entire interface
// at the new logical viewport width instead of enlarging text inside fixed boxes.
export const textScales = [100, 115, 130] as const;
export type TextScale = typeof textScales[number];
export const TEXT_SCALE_KEY = 'nosblox.text-scale';
let sessionScale: TextScale | undefined;
let startupRestore: Promise<void> | undefined;

export function readTextScale(): TextScale {
    if (safeLaunchActive()) return 100;
    if (sessionScale !== undefined) return sessionScale;
    try {
        const stored = globalThis.localStorage.getItem(TEXT_SCALE_KEY);
        return textScales.find(scale => String(scale) === stored) ?? 100;
    } catch {
        return 100;
    }
}

async function applyTextScale(scale: TextScale): Promise<void> {
    const core = globalThis.window?.__TAURI__?.core;
    if (!core) throw new Error('Could not change text size.');
    await core.invoke('text_scale_set', { percent: scale });
}

export async function setTextScale(scale: TextScale): Promise<boolean> {
    if (safeLaunchActive()) return false;
    // A slow startup request must not apply its old zoom after the player's choice.
    if (startupRestore) await startupRestore;
    await applyTextScale(scale);
    sessionScale = scale;
    try {
        if (scale === 100) globalThis.localStorage.removeItem(TEXT_SCALE_KEY);
        else globalThis.localStorage.setItem(TEXT_SCALE_KEY, String(scale));
        sessionScale = undefined;
        return true;
    } catch {
        return false;
    }
}

export function restoreTextScale(): Promise<void> {
    if (startupRestore) return startupRestore;
    const saved = readTextScale();
    if (saved === 100) return Promise.resolve();
    // Restore is read-only. A webview rejection must not prevent a later user change.
    startupRestore = applyTextScale(saved).catch(() => {}).finally(() => { startupRestore = undefined; });
    return startupRestore;
}
