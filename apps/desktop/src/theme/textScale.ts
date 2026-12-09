// A per-device preference. Native zoom lets the webview reflow the entire interface
// at the new logical viewport width instead of enlarging text inside fixed boxes.
export const textScales = [100, 115, 130] as const;
export type TextScale = typeof textScales[number];
export const TEXT_SCALE_KEY = 'nosblox.text-scale';
let sessionScale: TextScale | undefined;

export function readTextScale(): TextScale {
    if (sessionScale !== undefined) return sessionScale;
    try {
        const stored = globalThis.localStorage.getItem(TEXT_SCALE_KEY);
        return textScales.find(scale => String(scale) === stored) ?? 100;
    } catch {
        return 100;
    }
}

export async function setTextScale(scale: TextScale): Promise<boolean> {
    const core = globalThis.window?.__TAURI__?.core;
    if (!core) throw new Error('Could not change text size.');
    await core.invoke('text_scale_set', { percent: scale });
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

export async function restoreTextScale(): Promise<void> {
    const saved = readTextScale();
    if (saved === 100) return;
    // A possible webview failure must not prevent boot or erase the saved choice.
    try {
        await setTextScale(saved);
    } catch { /* Profile remains reachable so the choice can be changed. */ }
}
