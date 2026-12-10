import { useState } from 'react';

export function JoinTimingReport({ read }: { read: () => readonly number[] }) {
    const [timings, setTimings] = useState<readonly number[] | null>(null);
    return <section className="panel" aria-label="Internet join timing">
        <h2>Internet join timing</h2>
        <p>Time from dispatching Internet Join to getting lobby confirmation back. Includes local setup and signaling; it is not network latency or time since the invitation was sent.</p>
        <p className="hint">Successful BO2Rust joins only. Up to eight runs from this open launcher, oldest first. Nothing is written or sent.</p>
        <button type="button" className="btn" onClick={() => setTimings(read())}>{timings === null ? 'Show recent join times' : 'Refresh join times'}</button>
        {timings?.length === 0 && <p role="status">No successful Internet joins recorded in this launcher.</p>}
        {timings && timings.length > 0 && <ol aria-label="Successful join durations">
            {timings.map((ms, index) => <li key={index}>{(ms / 1000).toFixed(2)} seconds</li>)}
        </ol>}
    </section>;
}
