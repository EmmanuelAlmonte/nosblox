import type { LauncherPackage } from '../../api/types';
// Package facts the manifests do not carry yet, as data (hub redesign HX5). The item page and the
// stepper are generic; this table supplies the extra "You'll need" lines, the tips before play,
// the platform line and the folder Remove may also delete. A package without an entry gets none.

export interface PackageExtras {
    /** Platforms the package is built and tested for. */
    platforms?: string;
    /** Extra "You'll need" lines that no check reads, such as an account. */
    needs?: { title: string; text: string }[];
    /** Shown on the Play step. */
    beforePlay?: string[];
    /** The folder outside the game that Remove can also delete, only on explicit opt-in. */
    externalState?: string;
}

const extras: Record<string, PackageExtras> = {
    skycraft: {
        platforms: 'Windows',
        needs: [{ title: 'Minecraft account', text: 'Sign in with your Microsoft account in bundled Prism 11.1.1 on first launch.' }],
        beforePlay: [
            'Back up your Skyrim saves. Early mods can break them.',
            'Budget about 3 GB of RAM for the hidden Minecraft.',
            'Friends join your Minecraft world over SkyCraft’s link. Each keeps their own Skyrim.',
        ],
        externalState: 'AppData\\Local\\SkyCraft',
    },
    bo2rust: {
        platforms: 'Windows · macOS on Apple Silicon',
        needs: [
            { title: 'Your own Black Ops II files', text: 'nosblox only reads your Black Ops II folder. It never copies or shares the game files.' },
            { title: 'The BO2Rust source folder', text: 'nosblox builds the pinned version on this PC.' },
        ],
    },
};

export const packageExtras = (pkg: Pick<LauncherPackage, 'id'>): PackageExtras => Object.hasOwn(extras, pkg.id) ? extras[pkg.id]! : {};

/** Every fixed string of the table, for the VA17 word test. */
export const packageExtraTexts = extras;
