import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { Header, connectionLabel, menuFocusIndex, tipPaymentsLabel } from '../src/components/Header';
import { defaultSettings } from '../src/api/fixtures';
import type { Profile, Settings, SocialSnapshot } from '../src/api/types';
import type { LoadState } from '../src/components/shared';

const profile: LoadState<Profile> = { status: 'ready', data: { displayName: 'Emma', avatarInitial: 'E', npub: 'npub1example…emma' } };
const settings: LoadState<Settings> = { status: 'ready', data: defaultSettings };
const social: LoadState<SocialSnapshot> = { status: 'ready', data: { owner: 'example', ownProfile: null, contacts: [], relays: defaultSettings.relays.map(url => ({ url, read: true, write: true })), syncedAt: null, relayListPublished: false, privateOnly: false } };
const markup = (page: 'discover' | 'settings' = 'discover', profileState: LoadState<Profile> = profile, settingsState: LoadState<Settings> = settings) => renderToStaticMarkup(React.createElement(Header, { page, profile: profileState, settings: settingsState, social: settingsState.status === 'ready' ? social : settingsState, navigate: () => {}, mockLabel: 'Mock data' }));

describe('header', () => {
    it('shows the profile name and initial without protocol chips or extra controls', () => {
        const html = markup();
        expect(html).toContain('Emma');
        expect(html).toContain('class="profile-avatar" aria-hidden="true">E</span>');
        expect(html).not.toContain('npub');
        expect(html).not.toContain('Tips:');
        expect(html).not.toMatch(/>Settings<|settings-link|dev-button/);
        expect(html.match(/aria-haspopup="menu"/g)).toHaveLength(1);
        expect(html).toContain('aria-expanded="false"');
    });
    it('has one labelled connection indicator and a described tooltip', () => {
        const html = markup();
        expect(html.match(/class="header-tooltip-anchor connection-indicator"/g)).toHaveLength(1);
        expect(html).toContain('aria-label="3 relays"');
        expect(html).toMatch(/connection-indicator" role="img" tabindex="0"[^>]*aria-describedby=/);
        expect(html).toContain('role="tooltip">3 relays');
    });
    it('preserves nav, mock badge and the Settings current state', () => {
        expect(markup()).toMatch(/>Discover<.*>Library<.*>Create</);
        expect(markup()).toContain('Mock data');
        expect(markup()).toContain('Static recon fixtures');
        expect(markup('settings')).toMatch(/class="profile-button"[^>]*aria-current="page"/);
    });
    it('renders profile loading and failure without inventing an identity', () => {
        expect(markup('discover', { status: 'loading' })).toContain('Loading profile…');
        expect(markup('discover', { status: 'error', message: 'failed' })).toContain('Profile unavailable');
    });
    it('renders the connection loading and failure states accessibly', () => {
        expect(markup('discover', profile, { status: 'loading' })).toContain('aria-label="Loading relays…"');
        expect(markup('discover', profile, { status: 'error', message: 'failed' })).toContain('aria-label="Relays unavailable"');
    });
});

describe('header labels and keyboard movement', () => {
    it('handles relay count, singular, zero, loading and failure', () => {
        expect(connectionLabel(social)).toBe('3 relays');
        expect(connectionLabel({ status: 'ready', data: { ...social.data, relays: [{ url: 'one', read: true, write: true }] } })).toBe('1 relay');
        expect(connectionLabel({ status: 'ready', data: { ...social.data, relays: [] } })).toBe('No relays');
        expect(connectionLabel({ status: 'loading' })).toBe('Loading relays…');
        expect(connectionLabel({ status: 'error', message: 'failed' })).toBe('Relays unavailable');
    });
    it('counts private relays with public relays', () => {
        expect(connectionLabel({ status: 'ready', data: { relays: [
            { url: 'wss://public.test', read: true, write: true },
            { url: 'ws://192.168.1.1', read: true, write: true, private: true, plaintextConfirmed: true },
        ] } })).toBe('2 relays');
    });
    it('gives the payment method context, including unavailable settings', () => {
        expect(tipPaymentsLabel(settings)).toBe('Tip payments · Phone QR');
        expect(tipPaymentsLabel({ status: 'loading' })).toBe('Tip payments · Loading…');
        expect(tipPaymentsLabel({ status: 'error', message: 'failed' })).toBe('Tip payments · Unavailable');
        expect(tipPaymentsLabel({ status: 'ready', data: { ...defaultSettings, defaultMethod: 'phone' } })).toBe('Tip payments · Send to my phone');
    });
    it('wraps arrow movement and supports first/last item', () => {
        expect(menuFocusIndex('ArrowDown', 2, 3)).toBe(0);
        expect(menuFocusIndex('ArrowUp', 0, 3)).toBe(2);
        expect(menuFocusIndex('Home', 2, 3)).toBe(0);
        expect(menuFocusIndex('End', 0, 3)).toBe(2);
        expect(menuFocusIndex('Tab', 0, 3)).toBeNull();
    });
});

describe('header small-text contrast', () => {
    function luminance(hex: string): number {
        const rgb = [1, 3, 5].map(start => parseInt(hex.slice(start, start + 2), 16) / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4);
        return rgb[0]! * .2126 + rgb[1]! * .7152 + rgb[2]! * .0722;
    }
    it.each([['#ecebf3', '#16141d'], ['#aaa5bb', '#16141d'], ['#ecebf3', '#2a2142']])('has AA contrast for %s on %s', (text, background) => {
        expect((luminance(text) + .05) / (luminance(background) + .05)).toBeGreaterThanOrEqual(4.5);
    });
});
