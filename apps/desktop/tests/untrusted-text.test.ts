// S8.1 desktop finding 5, from the review probe: text from other people keeps
// no raw direction overrides or invisible characters, and remote package ids
// and versions have a display length limit.
import React, { isValidElement, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Invites, compatLabel } from '../src/components/Invites';
import { PresenceStatus } from '../src/components/PresenceStatus';
import { MAX_PACKAGE_TEXT, boundedText, contactName, identityProfile, visibleText } from '../src/api/socialMapping';
import { MockApi } from '../src/api/mock';
import { inviteFixtures } from '../src/api/fixtures';
import type { Contact, Identity, InviteLists, InviteSyncReport } from '../src/api/types';

const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[] }));
vi.mock('../src/features', () => ({ mockMode: false, features: { invites: true, social: false, tips: false, zapTips: true, create: false, friends: true, identity: true, settings: true, exampleCatalog: false } }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.states[index], (value: T | ((old: T) => T)) => { hooks.states[index] = typeof value === 'function' ? (value as (old: T) => T)(hooks.states[index] as T) : value; }];
        },
        useEffect: (effect: () => void | (() => void), dependencies?: readonly unknown[]) => {
            if (!hooks.enabled) return;
            const index = hooks.effectCursor++;
            const previous = hooks.dependencies[index];
            if (previous && dependencies && previous.length === dependencies.length && dependencies.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.dependencies[index] = dependencies;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
        useRef: <T,>(value: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = { current: value };
            return hooks.states[index];
        },
        useId: () => 's81-id',
    };
});
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return text((node as ReactElement<Record<string, unknown>>).props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const settle = async () => { for (let i = 0; i < 50; i++) await Promise.resolve(); };
function render(component: () => React.ReactElement) {
    hooks.cursor = 0; hooks.effectCursor = 0; hooks.enabled = true;
    const root = component(); const tree = (root.type as (props: unknown) => React.ReactElement)(root.props);
    hooks.enabled = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
}
afterEach(() => { hooks.cleanups.forEach(cleanup => cleanup?.()); hooks.states = []; hooks.dependencies = []; hooks.cleanups = []; hooks.effects = []; vi.restoreAllMocks(); });

const RLO = '\u202E';
const ZWSP = '\u200B';
const local: Identity = { kind: 'local', pubkey: 'f'.repeat(64), npub: 'npub1exampleowner' };
async function invitesHtml(packageId: string, displayName: string) {
    const now = Math.floor(Date.now() / 1000);
    const book: InviteLists = inviteFixtures(now); book.hosted = [];
    book.received[0]!.packageId = packageId;
    const api = new MockApi(0);
    vi.spyOn(api, 'getIdentity').mockResolvedValue(local);
    const social = (await api.getSocial())!;
    social.contacts[0]!.profile!.displayName = displayName;
    vi.spyOn(api, 'getSocial').mockResolvedValue(social);
    vi.spyOn(api, 'getInvites').mockResolvedValue(book);
    const report: InviteSyncReport = { ...book, summary: { accepted: 0, rejected: {}, flowApplied: 0, flowRefused: {}, answered: ['wss://relay.test'], failed: [], relays: [], truncated: false } };
    vi.spyOn(api, 'syncInvites').mockResolvedValue(report);
    const props = { api, revision: 0, open: vi.fn(), notify: vi.fn() };
    render(() => React.createElement(Invites, props)); await settle();
    const tree = render(() => React.createElement(Invites, props));
    return { shown: text(tree), html: renderToStaticMarkup(tree) };
}

describe('untrusted text outside game links', () => {
    it('escapes a direction override in a remote package id and a contact name', async () => {
        const { shown, html } = await invitesHtml(`${RLO}tfarCykS`, `Alex${RLO}`);
        expect(html.includes(RLO), 'raw U+202E reaches the rendered invite').toBe(false);
        expect(shown).toContain('Alex\\u{202E} invited you to \\u{202E}tfarCykS');
        expect(html).toContain('<bdi>Alex\\u{202E}</bdi>');
    });
    it('bounds the display length of a remote package id', async () => {
        const { shown } = await invitesHtml('x'.repeat(5000), 'Alex');
        expect(shown).toContain(`invited you to ${'x'.repeat(MAX_PACKAGE_TEXT)}…`);
        expect(shown).not.toContain('x'.repeat(MAX_PACKAGE_TEXT + 1));
    });
    it('bounds remote versions in the compatibility label', () => {
        const label = compatLabel({ status: 'updateRequired', installed: '0.1.1', wanted: `${'9'.repeat(1000)}${RLO}` });
        expect(label).toBe(`Update required: installed 0.1.1, wanted ${'9'.repeat(MAX_PACKAGE_TEXT)}…`);
    });
    it('shows presence status and timestamp without exposing the remote title or package id', () => {
        const now = Math.floor(Date.now() / 1000);
        const html = renderToStaticMarkup(React.createElement(PresenceStatus, { presence: { npub: 'npub1x', state: 'online', packageId: 'skycraft', packageTitle: `Sky${ZWSP}Craft${RLO}`, sentAt: now, expiresAt: now + 180 }, now }));
        expect(/[\u200B\u202E]/u.test(html), 'raw format controls reach the presence label').toBe(false);
        expect(html).not.toContain('Craft'); expect(html).not.toContain('skycraft');
        expect(html).toContain('>Online</span>');
        expect(html).toContain(`Last update <time dateTime="${new Date(now * 1000).toISOString()}">`);
    });
    it('escapes names wherever contactName is used', () => {
        const contact: Contact = { pubkey: 'a'.repeat(64), npub: 'npub1examplealex', petname: `Pal${RLO}`, profile: null } as Contact;
        expect(contactName(contact)).toBe('Pal\\u{202E}');
        expect(identityProfile(local, { ownProfile: { displayName: `Me${ZWSP}` } } as never).displayName).toBe('Me\\u{200B}');
    });
    it('escapes the added invisible and blank characters', () => {
        const added = ['\u00AD', '\u034F', '\u115F', '\u1160', '\u180E', '\u3164', '\uFFA0', '\uFE00', '\uFE0F', '\u17B4', '\u180B', '\u180F', '\uFFF9', '\u{E0000}', '\u{E0041}', '\u{E007F}'];
        for (const char of added) expect(visibleText(`a${char}b`)).toBe(`a\\u{${char.codePointAt(0)!.toString(16).toUpperCase()}}b`);
        expect(visibleText('SkyCraft é 日本 🎮')).toBe('SkyCraft é 日本 🎮');
    });
    it('cuts by characters, not UTF-16 units, before escaping', () => {
        expect(boundedText('🎮'.repeat(3), 2)).toBe('🎮🎮…');
        expect(boundedText(`ab${RLO}`, 3)).toBe('ab\\u{202E}');
        expect(boundedText('abcd', 4)).toBe('abcd');
    });
});
