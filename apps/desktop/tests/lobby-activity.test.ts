import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it } from 'vitest';
import type { PortSession } from '../src/api/types';
import { LobbyActivity, observeSeats } from '../src/components/LobbyActivity';

it('records only observed seat changes after a baseline, with a bounded history', () => {
    const first = observeSeats(null, [1, 9]);
    expect(first.events).toEqual([]);
    expect(observeSeats(first, [9, 1])).toBe(first);
    let activity = observeSeats(first, [1, 20]);
    expect(activity.events).toEqual([{ seat: 9, kind: 'vacated' }, { seat: 20, kind: 'occupied' }]);
    activity = observeSeats(activity, [1, 9]);
    expect(activity.events.at(-1)).toEqual({ seat: 9, kind: 'occupied' });
    for (let n = 0; n < 20; n++) activity = observeSeats(activity, [1, 30 + n]);
    expect(activity.events).toHaveLength(12);
    expect(observeSeats(null, [1, 9]).events).toEqual([]);
});

it('only shows seat activity for a known running host lobby and does not render names or addresses', () => {
    const host: PortSession = {
        id: 'session', running: true, kind: 'host', address: 'private-address', join: null,
        lobby: { phase: 'lobby', max: 8, host: 1, players: [{ seat: 1, name: 'private-name' }] },
    };
    const render = (session: PortSession | null, identity: string | null = 'private-identity') =>
        renderToStaticMarkup(createElement(LobbyActivity, { session, identity }));
    const markup = render(host);
    expect(markup).toContain('No seat changes observed yet.');
    expect(markup).not.toContain('private-');
    expect(render(host, null)).toBe('');
    expect(render(null)).toBe('');
    expect(render({ ...host, lobby: null })).toBe('');
    expect(render({ ...host, running: false })).toBe('');
    expect(render({ ...host, kind: 'join' })).toBe('');
});
