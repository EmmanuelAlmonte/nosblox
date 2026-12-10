export interface LaunchAttempt {
    requestedAt: number;
    commandAt?: number;
    result?: { kind: 'finished' | 'failed'; at: number };
}

/** Only the first bridge start and terminal result belong to an attempt. */
export function advanceLaunchTimeline(attempt: LaunchAttempt, phase: 'command' | 'finished' | 'failed', at: number): LaunchAttempt {
    if (attempt.result) return attempt;
    if (phase === 'command') return attempt.commandAt === undefined ? { ...attempt, commandAt: Math.max(attempt.requestedAt, at) } : attempt;
    return { ...attempt, result: { kind: phase, at: Math.max(attempt.commandAt ?? attempt.requestedAt, at) } };
}

function duration(ms: number): string {
    return ms < 1000 ? 'less than a second' : `${(ms / 1000).toFixed(1)} s`;
}

/** Measures observed launcher milestones, not game readiness, loading stages or game time. */
export function LaunchTimeline({ attempt }: { attempt: LaunchAttempt }) {
    const { requestedAt, commandAt, result } = attempt;
    const waitingUntil = commandAt ?? result?.at;
    return <section aria-label="Launch timeline" className="status-line">
        <h3>Launch timeline</h3>
        <ol aria-live="polite">
            <li aria-current={waitingUntil === undefined ? 'step' : undefined}>
                {result && commandAt === undefined ? 'Launch request (no start signal)' : 'Waiting for the launcher'}: {waitingUntil === undefined ? 'in progress' : duration(waitingUntil - requestedAt)}
            </li>
            {commandAt !== undefined && <li aria-current={!result ? 'step' : undefined}>
                Running the launch and session command: {result ? duration(result.at - commandAt) : 'in progress'}
            </li>}
            {result && <li>{result.kind === 'finished' ? 'Launch command finished' : 'Launch did not complete. Review the result and try again.'}</li>}
        </ol>
        <p className="hint">The command may stay active until the game closes. These times do not measure game loading.</p>
    </section>;
}
