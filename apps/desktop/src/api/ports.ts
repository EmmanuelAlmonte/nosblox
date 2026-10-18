import type { PortFolders, PortStatus, PortTask, PortTaskKind } from './types';
// Shared by TauriApi and MockApi for the BO2Rust page (docs/design/ports-m4.md, slice 1).

/** The only port nosblox can build and run. */
export const PORT_ID = 'bo2rust';
export const hasPortPage = (id: string): boolean => id === PORT_ID;

/** "CODE: message (CLI exit 1)" from the host, split into its code and plain text. */
export function portError(error: unknown): { code: string | null; text: string } {
    const raw = (error instanceof Error ? error.message : typeof error === 'string' ? error : '').trim();
    if (!raw) return { code: null, text: 'The action could not finish. Try again.' };
    const withoutExit = raw.replace(/\s*\(CLI exit -?\d+\)$/, '');
    const match = /^([A-Z][A-Z0-9_]{2,63}):\s*([\s\S]*)$/.exec(withoutExit);
    if (!match) return { code: null, text: withoutExit };
    const text = match[2]!.trim();
    return { code: match[1]!, text: text ? text.charAt(0).toUpperCase() + text.slice(1) : match[1]! };
}

/**
 * Long port actions (a build can take many minutes) keep running when the page closes.
 * The page reads the running action, or the last one's failure, when it opens again.
 */
export class PortTasks {
    private tasks = new Map<string, PortTask>();
    current(id: string): PortTask | null { return this.tasks.get(id) ?? null; }
    clear(id: string): void { if (!this.tasks.get(id)?.running) this.tasks.delete(id); }
    run<T>(id: string, kind: PortTaskKind, work: () => Promise<T>): Promise<T> {
        const current = this.tasks.get(id);
        // Stop may always run; everything else waits for the running action.
        if (current?.running && kind !== 'stopping')
            return Promise.reject(new Error('PORT_BUSY: BO2Rust is still busy. Wait for it to finish.'));
        let finish!: () => void;
        const task: PortTask = { kind, running: true, error: null, done: new Promise<void>(resolve => { finish = resolve; }) };
        this.tasks.set(id, task);
        const result = (async () => work())();
        result.then(() => { if (this.tasks.get(id) === task) this.tasks.delete(id); }, error => {
            task.error = error instanceof Error ? error.message : String(error);
        }).finally(() => { task.running = false; finish(); });
        return result;
    }
}

// EXAMPLE DATA for mock mode only: the pinned rev is real (manifests/bo2rust.json), the
// sizes, hashes, folders and session ids are made up.
export const exampleRev = '26e88487dbca1979eca1ad046da839a07d8988ef';
export const exampleOutputs = [
    { path: 'release/t6-session.exe', size: 18_432_512, sha256: '5e1f0c3a9b7d2e4f6a8c0b1d3e5f7a9c2b4d6e8f0a1c3e5b7d9f2a4c6e8b0d1f' },
    { path: 'release/t6-client.exe', size: 41_287_680, sha256: '9a2c4e6f8b0d1f3a5c7e9b2d4f6a8c0e1b3d5f7a9c2e4b6d8f0a3c5e7b9d1f2a' },
];
export const examplePortFolders: PortFolders = { source: null, gameDir: null, assetsDir: 'C:\\Users\\you\\AppData\\Local\\nosblox\\ports\\bo2rust\\assets' };
export const exampleGameDir = 'C:\\Program Files (x86)\\Steam\\steamapps\\common\\Call of Duty Black Ops II';
export const exampleSource = 'C:\\Users\\you\\Documents\\BO2Rust';
export function emptyPortStatus(): PortStatus {
    return {
        package: PORT_ID,
        content: { gameDir: null, missing: ['zone/all/common_mp.ff', 'zone/all/mp_raid.ff'] },
        runtime: { rev: exampleRev, built: false, approved: false, outputs: [] },
        assets: { profile: false, transform: false, bound: false },
        session: { running: false, id: null },
    };
}
