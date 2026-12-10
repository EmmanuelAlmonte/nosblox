import { afterEach, expect, it, vi } from 'vitest';
import { focusPackagePlay } from '../src/playShortcut';

afterEach(() => vi.unstubAllGlobals());

it('focuses only a visible, available Play control and never clicks it', () => {
    const ownerDocument = { activeElement: null as unknown };
    const button = {
        ownerDocument,
        matches: vi.fn().mockReturnValue(false),
        closest: vi.fn().mockReturnValue(null),
        getClientRects: vi.fn().mockReturnValue([{}]),
        focus: vi.fn(() => { ownerDocument.activeElement = button; }),
        click: vi.fn(),
    };
    vi.stubGlobal('getComputedStyle', () => ({ visibility: 'visible' }));
    const querySelector = vi.fn().mockReturnValueOnce(null).mockReturnValue(button);
    const stage = { querySelector } as unknown as HTMLElement;
    expect(focusPackagePlay(stage)).toBe(false);
    button.matches.mockReturnValueOnce(true);
    expect(focusPackagePlay(stage)).toBe(false);
    button.closest.mockReturnValueOnce({});
    expect(focusPackagePlay(stage)).toBe(false);
    button.getClientRects.mockReturnValueOnce([]);
    expect(focusPackagePlay(stage)).toBe(false);
    expect(focusPackagePlay(stage)).toBe(true);
    expect(querySelector).toHaveBeenLastCalledWith('button[data-play-shortcut]');
    expect(button.focus).toHaveBeenCalledTimes(1);
    expect(button.click).not.toHaveBeenCalled();
});
