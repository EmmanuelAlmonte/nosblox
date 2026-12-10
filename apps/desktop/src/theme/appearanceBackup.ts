import { themeChoices, type ThemeChoice } from './theme';
import { textScales, type TextScale } from './textScale';

export interface AppearanceBackup { version: 1; theme: ThemeChoice; textScale: TextScale }

export function formatAppearanceBackup(theme: ThemeChoice, textScale: TextScale): string {
    return JSON.stringify({ version: 1, theme, textScale } satisfies AppearanceBackup, null, 2);
}

export function readAppearanceBackup(text: string): AppearanceBackup | null {
    if (text.length > 512) return null;
    try {
        const value: unknown = JSON.parse(text);
        if (typeof value !== 'object' || value === null || Array.isArray(value)) return null;
        if (Object.keys(value).sort().join(',') !== 'textScale,theme,version') return null;
        // The allowed document is flat. JSON.parse collapses duplicate keys;
        // count real member separators (not colons inside a quoted string).
        if (text.match(/"(?:\\[\s\S]|[^"\\])*"|:/g)?.filter(token => token === ':').length !== 3) return null;
        const { version, theme, textScale } = value as Record<string, unknown>;
        const appearance = themeChoices.find(choice => choice === theme);
        const size = textScales.find(choice => choice === textScale);
        return version === 1 && appearance !== undefined && size !== undefined
            ? { version, theme: appearance, textScale: size } : null;
    } catch {
        return null;
    }
}
