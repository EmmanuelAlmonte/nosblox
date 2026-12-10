import { afterEach, expect, it, vi } from 'vitest';
import { controllerBrowse } from '../src/controllerBrowse';

function fixture({ supported = true, present = false, front = true } = {}) {
    let focused = front;
    let dialog = false;
    const home: object = { closest: () => null };
    const editor = { closest: () => ({}) };
    let direction: number | null = null;
    let mapping = 'standard';
    const doc = Object.assign(new EventTarget(), {
        visibilityState: 'visible',
        hasFocus: () => focused,
        activeElement: home,
        body: home,
        querySelector: () => dialog ? {} : null,
        querySelectorAll: (): object[] => [rail, hidden, disabled, card],
    });
    const target = (kind: 'current' | 'hidden' | 'disabled' | 'card') => {
        const data = new Map<string, string>();
        if (kind === 'current') data.set('data-controller-rail', 'home');
        if (kind === 'card') data.set('data-controller-details', 'demo-package');
        const button = {
            data,
            isConnected: true,
            disabled: kind === 'disabled',
            hidden: kind === 'hidden',
            click: vi.fn(),
            focus: vi.fn(() => { doc.activeElement = button; }),
            getClientRects: (): object[] => button.hidden ? [] : [{}],
            matches: (selector: string): boolean => selector.includes(':disabled') ? button.disabled
                : kind === 'card' ? selector === '#stage button.tile-open' : selector === '.nav-rail .nav-list button.nav-item',
            closest: () => null,
            hasAttribute: () => kind === 'current',
            getAttribute: (name: string) => data.get(name) ?? null,
            setAttribute: vi.fn(),
            removeAttribute: vi.fn(),
        };
        return button;
    };
    const rail = target('current'), hidden = target('hidden'), disabled = target('disabled'), card = target('card');
    const gamepad = () => ({
        index: 0, mapping, connected: present,
        buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: i === direction })),
    });
    const getGamepads = vi.fn(() => present ? [gamepad()] : []);
    const host = Object.assign(new EventTarget(), {
        navigator: supported ? { getGamepads } : {},
        document: doc,
        setInterval,
        clearInterval,
        getComputedStyle: () => ({ visibility: 'visible' }),
    });
    const event = (name: string) => host.dispatchEvent(Object.assign(new Event(name), { gamepad: gamepad() }));
    const browse = vi.fn();
    const destroy = controllerBrowse(host as unknown as Window, browse);
    return {
        doc, rail, hidden, disabled, card, getGamepads, destroy, home, editor, browse,
        button: (value: number | null) => { direction = value; vi.advanceTimersByTime(100); },
        advanceFocus: (value: boolean) => { focused = value; event(value ? 'focus' : 'blur'); },
        hide: (value: boolean) => { doc.visibilityState = value ? 'hidden' : 'visible'; doc.dispatchEvent(new Event('visibilitychange')); },
        connect: (type = 'standard') => { present = true; mapping = type; event('gamepadconnected'); },
        disconnect: () => { present = false; event('gamepaddisconnected'); },
        modal: (value: boolean) => { dialog = value; },
    };
}

afterEach(() => vi.useRealTimers());

it('does not poll when unsupported, absent, or connected with an unknown mapping', () => {
    vi.useFakeTimers();
    const unsupported = fixture({ supported: false, present: true });
    expect(unsupported.getGamepads).not.toHaveBeenCalled();
    unsupported.destroy();
    const dormant = fixture({ front: false });
    expect(dormant.getGamepads).not.toHaveBeenCalled();
    dormant.advanceFocus(true);
    expect(dormant.getGamepads).toHaveBeenCalledTimes(1);
    dormant.connect('');
    vi.advanceTimersByTime(1000);
    expect(dormant.getGamepads).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
    dormant.destroy();
});

it('A only opens a safe route on current controller-owned focus, never a button action', () => {
    vi.useFakeTimers();
    const f = fixture({ present: true });
    const press = (button: number) => { f.button(null); f.button(button); };
    press(0);
    expect(f.browse).not.toHaveBeenCalled();
    f.doc.activeElement = f.rail; // Focus reached by some other input does not authorize A.
    press(0);
    expect(f.browse).not.toHaveBeenCalled();
    f.doc.activeElement = f.home;
    press(13);
    f.button(0); // Switching directly from D-pad to A without neutral isn't a fresh press.
    expect(f.browse).not.toHaveBeenCalled();
    f.rail.data.set('data-controller-rail', 'profile');
    press(0);
    expect(f.browse).not.toHaveBeenCalled();
    f.rail.data.set('data-controller-rail', 'discover');
    press(0); f.button(0);
    expect(f.browse.mock.calls).toEqual([[{ kind: 'rail', page: 'discover' }]]);

    press(13);
    expect(f.card.focus).toHaveBeenCalledTimes(1);
    f.card.disabled = true;
    press(0);
    f.card.disabled = false;
    f.card.hidden = true;
    press(0);
    f.card.hidden = false;
    f.modal(true);
    press(0);
    f.modal(false);
    f.button(0);
    f.doc.activeElement = f.editor;
    press(0);
    f.doc.dispatchEvent(new Event('focusout'));
    f.doc.activeElement = f.card;
    press(0);
    expect(f.browse).toHaveBeenCalledTimes(1);
    f.doc.activeElement = f.rail;
    press(13);
    f.card.data.set('data-controller-details', '../outside');
    press(0);
    expect(f.browse).toHaveBeenCalledTimes(1);
    f.card.data.set('data-controller-details', 'demo-package');
    press(0); f.button(0);
    expect(f.browse.mock.calls).toEqual([[{ kind: 'rail', page: 'discover' }], [{ kind: 'details', id: 'demo-package' }]]);
    f.doc.activeElement = f.rail;
    press(13);
    f.hide(true);
    press(0);
    f.hide(false);
    f.button(0);
    f.disconnect();
    press(0);
    expect(f.browse).toHaveBeenCalledTimes(2);
    for (const item of [f.rail, f.hidden, f.disabled, f.card]) expect(item.click).not.toHaveBeenCalled();
    f.destroy();
});

it('moves only browse focus from a preconnected standard pad, then suspends and cleans up', () => {
    vi.useFakeTimers();
    const f = fixture({ present: true });
    expect(f.getGamepads).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(1);
    f.button(13); // Require neutral on initial attachment.
    expect(f.rail.focus).not.toHaveBeenCalled();
    f.button(null); f.button(13);
    expect(f.rail.focus).toHaveBeenCalledTimes(1);
    expect(f.rail.setAttribute).toHaveBeenCalledWith('data-controller-focus', '');
    f.button(13); // Holding does not repeat.
    expect(f.card.focus).not.toHaveBeenCalled();
    f.modal(true);
    f.button(null); f.button(13);
    f.modal(false);
    f.button(13);
    expect(f.card.focus).not.toHaveBeenCalled();
    f.doc.activeElement = f.editor;
    f.button(null); f.button(13);
    expect(f.card.focus).not.toHaveBeenCalled();
    f.doc.activeElement = f.rail;
    f.button(null); f.button(13);
    expect(f.card.focus).toHaveBeenCalledExactlyOnceWith();
    for (const item of [f.rail, f.hidden, f.disabled, f.card]) expect(item.click).not.toHaveBeenCalled();
    expect(f.hidden.focus).not.toHaveBeenCalled();
    expect(f.disabled.focus).not.toHaveBeenCalled();
    f.advanceFocus(false);
    expect(vi.getTimerCount()).toBe(0);
    expect(f.card.removeAttribute).toHaveBeenCalledWith('data-controller-focus');
    f.advanceFocus(true);
    f.button(12); // A held input after refocus must not move.
    expect(f.rail.focus).toHaveBeenCalledTimes(1);
    f.hide(true);
    expect(vi.getTimerCount()).toBe(0);
    f.hide(false);
    expect(vi.getTimerCount()).toBe(1);
    f.disconnect();
    expect(vi.getTimerCount()).toBe(0);
    f.connect();
    expect(vi.getTimerCount()).toBe(1);
    f.destroy();
    f.connect();
    expect(vi.getTimerCount()).toBe(0);
});
