import { useState } from 'react';
// Developer mode: a per-device switch for test-only controls (the BO2Rust two-window run).
// Off by default. Kept in browser storage, which can be missing or throw; then it reads as off.
export const DEV_MODE_KEY = 'nosblox.developerMode';

export function readDevMode(): boolean {
    try { return globalThis.localStorage?.getItem(DEV_MODE_KEY) === '1'; }
    catch { return false; }
}
/** Saves the switch; returns false when this device cannot keep it. */
export function writeDevMode(on: boolean): boolean {
    try {
        if (on) globalThis.localStorage.setItem(DEV_MODE_KEY, '1');
        else globalThis.localStorage.removeItem(DEV_MODE_KEY);
        return true;
    }
    catch { return false; }
}
export function useDevMode(): [boolean, (on: boolean) => boolean] {
    const [on, setOn] = useState(readDevMode);
    return [on, value => { setOn(value); return writeDevMode(value); }];
}
