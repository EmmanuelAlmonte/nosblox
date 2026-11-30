import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CopyMyKey, offersKeyCopy, relayKeyTexts } from '../src/components/CopyMyKey';
import { relayRestrictedText, socialErrorMessage } from '../src/api/socialErrors';

// DOM-free: one render, then the click handler is called by hand.
const hooks = vi.hoisted(() => ({ note: '' }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual, useState: () => [hooks.note, (value: string) => { hooks.note = value; }], useEffect: () => {}, useRef: <T,>(value: T) => ({ current: value }) };
});
afterEach(() => { hooks.note = ''; vi.unstubAllGlobals(); vi.useRealTimers(); });
const npub = 'npub1exampleowner';
type Tree = React.ReactElement<{ children: React.ReactElement<{ onClick: () => void }>[] }>;
const render = (message: string, key: string | null = npub) => CopyMyKey({ message, npub: key }) as Tree | null;

describe('Copy my key (RELAY_RESTRICTED)', () => {
    it('maps the code to the plain copy, apart from unreachable', () => {
        expect(socialErrorMessage('RELAY_RESTRICTED: detail')).toBe(relayRestrictedText);
        expect(relayRestrictedText).toBe("Your relay doesn't accept this account yet. Ask the relay's owner to add your key.");
        expect(socialErrorMessage('RELAY_UNREACHABLE: detail')).toBe("Couldn't reach any relay.");
    });
    it('shows only for the restricted error and a known npub', () => {
        expect(offersKeyCopy(relayRestrictedText, npub)).toBe(true);
        expect(render("Couldn't reach any relay.")).toBeNull();
        expect(render(socialErrorMessage('RELAY_AUTH_REQUIRED: x'))).toBeNull();
        expect(render(relayRestrictedText, null)).toBeNull();
        const html = renderToStaticMarkup(React.createElement(CopyMyKey, { message: relayRestrictedText, npub }));
        expect(html).toContain('<button type="button" class="small-btn">Copy my key</button>');
        expect(html).toContain('role="status"');
    });
    it('copies the npub and says so; a refused clipboard points to Profile', async () => {
        vi.useFakeTimers();
        const writeText = vi.fn().mockResolvedValue(undefined);
        vi.stubGlobal('navigator', { clipboard: { writeText } });
        render(relayRestrictedText)!.props.children[0]!.props.onClick();
        await vi.waitFor(() => expect(hooks.note).toBe(relayKeyTexts.copied));
        expect(writeText).toHaveBeenCalledWith(npub);
        vi.advanceTimersByTime(4000); expect(hooks.note).toBe('');
        writeText.mockRejectedValue(new Error('denied'));
        render(relayRestrictedText)!.props.children[0]!.props.onClick();
        await vi.waitFor(() => expect(hooks.note).toBe(relayKeyTexts.failed));
    });
});
