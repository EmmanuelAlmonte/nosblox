import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import { advanceLaunchTimeline, LaunchTimeline, type LaunchAttempt } from '../src/components/LaunchTimeline';

const render = (attempt: LaunchAttempt) => renderToStaticMarkup(createElement(LaunchTimeline, { attempt }));

it('advances on the bridge signal and displays only measured durations when the command returns', () => {
    const start = { requestedAt: 100 };
    expect(render(start)).toContain('Waiting for the launcher: in progress');
    expect(render(start)).not.toContain('Running the launch and session command');
    const command = advanceLaunchTimeline(start, 'command', 1350);
    expect(render(command)).toContain('Waiting for the launcher: 1.3 s');
    expect(render(command)).toMatch(/aria-current="step">Running the launch and session command: in progress/);
    expect(advanceLaunchTimeline(command, 'command', 1500)).toBe(command);
    const result = advanceLaunchTimeline(command, 'finished', 4750);
    expect(render(result)).toContain('Running the launch and session command: 3.4 s');
    expect(render(result)).toContain('Launch command finished');
    expect(render(result)).not.toContain('aria-current');
});

it('does not invent a bridge step after early failure or when IPC omits the start', () => {
    const start = { requestedAt: 100 };
    const failed = advanceLaunchTimeline(start, 'failed', 550);
    expect(render(failed)).toContain('Launch request (no start signal): less than a second');
    expect(render(failed)).toContain('Launch did not complete');
    expect(render(failed)).not.toContain('Running the launch and session command');
    expect(advanceLaunchTimeline(failed, 'command', 600)).toBe(failed);
    expect(advanceLaunchTimeline(failed, 'finished', 650)).toBe(failed);
    const retry = { requestedAt: 700 };
    expect(render(retry)).not.toContain('Launch did not complete');
    const missingSignal = advanceLaunchTimeline(retry, 'finished', 2100);
    expect(render(missingSignal)).toContain('Launch command finished');
    expect(render(missingSignal)).not.toContain('Running the launch and session command');
});
