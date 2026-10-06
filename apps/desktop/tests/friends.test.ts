import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { FriendsContent, FriendsHeading, InviteFriendRow } from '../src/components/Friends';
import { MockApi } from '../src/api/mock';
import type { Friend } from '../src/api/types';

const noop = () => {};
async function rail(scenario: 'fresh' | 'game-missing' = 'fresh') {
    const api = new MockApi();
    api.setScenario(scenario, 'normal');
    return renderToStaticMarkup(React.createElement(FriendsContent, {
        friends: await api.listFriends(), invites: await api.listInvites(),
        busy: false, respond: noop, open: noop,
    }));
}

describe('Friends rail', () => {
    it('shows the invite ownership label and icon beside Accept', async () => {
        const markup = await rail();
        expect(markup).toContain('Accept SkyCraft invite: You own both');
        expect(markup).toContain('aria-hidden="true">✓</span> You own both');
    });
    it('keeps Accept enabled when Skyrim is missing and names the requirement', async () => {
        const markup = await rail('game-missing');
        expect(markup).toContain('Accept SkyCraft invite: Needs Skyrim Special Edition');
        expect(markup).toMatch(/<button[^>]*aria-label="Accept SkyCraft invite: Needs Skyrim Special Edition"[^>]*>Accept/);
        expect(markup).not.toContain('disabled');
    });
    it('offers Casey View with the missing game, rather than a bare Join', async () => {
        const markup = await rail();
        expect(markup).toContain('View Casey’s package: Needs Fallout 4');
        const casey = markup.slice(markup.indexOf('>Casey</div>'), markup.indexOf('>Sam</div>'));
        expect(casey).toContain('>View</button>');
        expect(casey).toContain('Needs Fallout 4');
        expect(casey).not.toContain('>Join</button>');
        expect(markup).toContain('Join Alex’s package: You own both');
    });
    it('uses one letter alone inside presence rings and keeps presence text', async () => {
        const markup = await rail();
        for (const presence of ['playing', 'online', 'offline']) {
            expect(markup).toContain(`friend-avatar presence-${presence}`);
            expect(markup).toContain(`· ${presence}`);
        }
        for (const initial of ['A', 'C', 'S', 'R']) expect(markup).toContain(`<span>${initial}</span></span>`);
        expect(markup).not.toContain('▶');
        expect(markup).not.toContain('friend-play-glyph');
        expect(markup).not.toMatch(/<span>(AL|CA|SA|RI)<\/span>/);
        expect(markup).not.toContain('class="avatar');
    });
});

describe('Friends heading tooltips', () => {
    it('links the hidden networking sentence and private lock tooltip to focusable icons', () => {
        const markup = renderToStaticMarkup(React.createElement(FriendsHeading, { visibility: 'private' }));
        expect(markup).not.toMatch(/<p[ >]/);
        expect(markup).not.toContain('private list');
        expect(markup).toContain('Private: only you see your friends list.');
        expect(markup).toContain('<rect');
        expect(markup).toContain('tabindex="0"');
        const ids = [...markup.matchAll(/aria-describedby="([^"]+)"/g)].map(match => match[1]);
        expect(ids).toHaveLength(2);
        for (const id of ids) expect(markup).toContain(`id="${id}" role="tooltip" class="friend-tooltip" hidden=""`);
        expect(markup).toContain('Game traffic uses the game’s own networking.');
    });
    it('shows the globe and approved copy for published visibility', () => {
        const markup = renderToStaticMarkup(React.createElement(FriendsHeading, { visibility: 'published' }));
        expect(markup).toContain('<ellipse');
        expect(markup).toContain('Published: your friends list is public on Nostr.');
        expect(markup).not.toContain('<rect');
    });
});

describe('Invite dialog rows', () => {
    it.each(['playing', 'online', 'offline'] as const)('shares the single-letter %s avatar and presence text', presence => {
        const friend: Friend = { id: 'alex', name: 'Alex', npub: 'npub1examplealex', presence, activity: 'In nosblox' };
        const markup = renderToStaticMarkup(React.createElement(InviteFriendRow, { friend, checked: false, busy: false, select: noop }));
        expect(markup).toContain(`friend-avatar presence-${presence}`);
        expect(markup).toContain('<span>A</span></span>');
        expect(markup).not.toContain('▶');
        expect(markup).toContain(`${presence} · npub1example…`);
        expect(markup).toContain('type="checkbox"');
        expect(markup).not.toContain('class="avatar');
    });
});
