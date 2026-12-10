import { useState } from 'react';
import { safeLaunchActive } from './safeLaunch';
// Theme choice (hub redesign HX3): System follows prefers-color-scheme (dark when the system
// says nothing), Dark and Light set data-theme on the root element. Kept in browser storage,
// which can be missing or throw; then the choice reads as System and lasts until nosblox closes.
export const THEME_KEY = 'nosblox.theme';
export const themeChoices = ['system', 'dark', 'light'] as const;
export type ThemeChoice = typeof themeChoices[number];
export const themeNames: Record<ThemeChoice, string> = { system: 'System', dark: 'Dark', light: 'Light' };

export function readTheme(): ThemeChoice {
    if (safeLaunchActive()) return 'system';
    try {
        const value = globalThis.localStorage?.getItem(THEME_KEY);
        return value === 'dark' || value === 'light' ? value : 'system';
    }
    catch { return 'system'; }
}
/** Saves the choice; returns false when this device cannot keep it. */
export function writeTheme(choice: ThemeChoice): boolean {
    if (safeLaunchActive()) return false;
    try {
        if (choice === 'system') globalThis.localStorage.removeItem(THEME_KEY);
        else globalThis.localStorage.setItem(THEME_KEY, choice);
        return true;
    }
    catch { return false; }
}
/** Sets or removes data-theme on the root element. Does nothing where there is no document. */
export function applyTheme(choice: ThemeChoice, root: { dataset?: DOMStringMap } | null | undefined = globalThis.document?.documentElement): void {
    const dataset = root?.dataset;
    if (!dataset) return;
    if (choice === 'system') delete dataset.theme;
    else dataset.theme = choice;
}
export function useTheme(): [ThemeChoice, (choice: ThemeChoice) => boolean] {
    const [choice, setChoice] = useState(readTheme);
    return [choice, next => {
        if (safeLaunchActive()) return false;
        setChoice(next); applyTheme(next); return writeTheme(next);
    }];
}
