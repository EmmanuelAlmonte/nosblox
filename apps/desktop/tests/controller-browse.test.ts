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
        const button = {
            click: vi.fn(),
            focus: vi.fn(() => { doc.activeElement = button; }),
            getClientRects: () => kind === 'hidden' ? [] : [{}],
            matches: () => kind === 'disabled',
            closest: () => null,
            hasAttribute: () => kind === 'current',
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
    const destroy = controllerBrowse(host as unknown as Window);
    return {
        doc, rail, hidden, disabled, card, getGamepads, destroy, home, editor,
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
