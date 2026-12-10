import { useState } from 'react';

/** A local playtest note from measured durations, not from diagnostics or invitation metadata. */
export function joinTimingMarkdown(timings: readonly number[], date = new Date()): string {
    const measured = timings.filter(ms => Number.isSafeInteger(ms) && ms >= 0).slice(-8);
    if (!measured.length) return '';
    return [
        '# BO2Rust Internet Join playtest',
        '',
        `Prepared on ${date.toISOString().slice(0, 10)} (UTC).`,
        '',
        'Successful joins from this launcher window, oldest first. Times run from command dispatch through native lobby confirmation, including local setup and signaling.',
        '',
        '| Run | Join to lobby confirmation |',
        '| --- | ---: |',
        ...measured.map((ms, index) => `| ${index + 1} | ${(ms / 1000).toFixed(2)} s |`),
        '',
        'Not measured here: invitation send time, network latency, failed joins, gameplay, or match results.',
    ].join('\n');
}

const internetTemplate = `# NosBlox public internet playtest

Run date (UTC):
Launcher and game build versions:
Machines used (Windows / 24 GB Mac):
Observed game transport (direct public internet / public relay / not verified):

## Launcher smoke (either computer)
- [ ] If a game-free device is available, verify Home, catalog and Profile there. Don’t uninstall a game for this check.
- [ ] Verify an unavailable game does not block the launcher or other catalog entries.

## Public internet match (both computers, separate internet connections)
- [ ] Host opens a lobby. Guest receives and accepts the invite; the native game confirms admission.
- [ ] Confirm the game transport from evidence. If unknown, record “not verified”; do not infer it from signaling.
- [ ] Windows: game renders and plays; record the observed round result and return to lobby.
- [ ] 24 GB Mac: game renders and plays; record the observed round result and return to lobby.
- [ ] Compare both round results and verify both players can rematch.

Notes (observations and blockers only; omit accounts, addresses, and raw logs):

One machine is enough for the smoke checks, not for the public internet match. Leave untested boxes blank.`;

export function InternetPlaytestPanel({ read }: { read?: () => readonly number[] }) {
    return <section className="panel">
        <h2>Internet playtest</h2>
        <details className="disclosure">
            <summary>Two-computer playtest template</summary>
            <p className="hint">Blank checklist, not a test result. Select and copy it to record your own observations.</p>
            <label className="field">Markdown playtest template<textarea readOnly rows={12} value={internetTemplate}/></label>
        </details>
        {read && <JoinTimingReport read={read}/>}
    </section>;
}

export function JoinTimingReport({ read }: { read: () => readonly number[] }) {
    const [timings, setTimings] = useState<readonly number[] | null>(null);
    const [preview, setPreview] = useState('');
    return <section aria-label="Internet join timing">
        <h3>Internet join timing</h3>
        <p>Time from dispatching Internet Join to getting lobby confirmation back. Includes local setup and signaling; it is not network latency or time since the invitation was sent.</p>
        <p className="hint">Successful BO2Rust joins only. Up to eight runs from this open launcher, oldest first. Nothing is written or sent.</p>
        <button type="button" className="btn" onClick={() => { setTimings(read()); setPreview(''); }}>{timings === null ? 'Show recent join times' : 'Refresh join times'}</button>
        {timings?.length === 0 && <p role="status">No successful Internet joins recorded in this launcher.</p>}
        {timings && timings.length > 0 && <>
            <ol aria-label="Successful join durations">
                {timings.map((ms, index) => <li key={index}>{(ms / 1000).toFixed(2)} seconds</li>)}
            </ol>
            <button type="button" className="btn" onClick={() => setPreview(joinTimingMarkdown(timings))}>Preview Markdown playtest report</button>
        </>}
        {preview && <>
            <label className="field">Markdown playtest report<textarea readOnly rows={11} value={preview}/></label>
            <p className="hint">Review, select and copy the report yourself. Nothing is uploaded.</p>
        </>}
    </section>;
}
