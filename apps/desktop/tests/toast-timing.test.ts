import type { ReactElement } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TOAST_MS, Toast } from '../src/App';
import type { ToastTone } from '../src/components/shared';

// DOM-free hook runner for one Toast: its state, ref and timer effect are real; effects rerun
// when their dependencies change, like React.
const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, deps: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[], effects: [] as (() => void)[] }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = initial;
            return [hooks.states[index], (value: T) => { hooks.states[index] = value; }];
        },
        useRef: <T,>(value: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = { current: value };
            return hooks.states[index];
        },
        useEffect: (effect: () => void | (() => void), deps?: readonly unknown[]) => {
            const index = hooks.cursor++;
            const previous = hooks.deps[index];
            if (previous && deps && deps.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.deps[index] = deps;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
    };
});
type Tree = ReactElement<Record<string, (event?: unknown) => void>>;
function mount(tone: ToastTone) {
    const dismiss = vi.fn();
    let stamp = 1;
    const render = (): Tree => {
        hooks.cursor = 0;
        const tree = Toast({ message: 'Example', tone, dismiss, stamp }) as Tree;
        hooks.effects.splice(0).forEach(effect => effect());
        return tree;
    };
    return { dismiss, render, repeat: () => { stamp++; return render(); } };
}
afterEach(() => { hooks.cleanups.forEach(cleanup => cleanup?.()); hooks.states = []; hooks.deps = []; hooks.cleanups = []; hooks.effects = []; vi.useRealTimers(); });

describe('toast timing', () => {
    it.each([['success', 5000], ['info', 5000], ['error', 8000]] as const)('a %s toast goes away by itself after %i ms', (tone, ms) => {
        vi.useFakeTimers();
        const toast = mount(tone); toast.render();
        expect(TOAST_MS[tone]).toBe(ms);
        vi.advanceTimersByTime(ms - 1); expect(toast.dismiss).not.toHaveBeenCalled();
        vi.advanceTimersByTime(1); expect(toast.dismiss).toHaveBeenCalledTimes(1);
    });
    it('pauses while hovered and starts its full time again after', () => {
        vi.useFakeTimers();
        const toast = mount('error'); const tree = toast.render();
        vi.advanceTimersByTime(7000);
        tree.props.onMouseEnter!(); toast.render();
        vi.advanceTimersByTime(60_000); expect(toast.dismiss).not.toHaveBeenCalled();
        tree.props.onMouseLeave!(); toast.render();
        vi.advanceTimersByTime(TOAST_MS.error - 1); expect(toast.dismiss).not.toHaveBeenCalled();
        vi.advanceTimersByTime(1); expect(toast.dismiss).toHaveBeenCalledTimes(1);
    });
    it('pauses while keyboard focus is inside it', () => {
        vi.useFakeTimers();
        const toast = mount('info'); const tree = toast.render();
        tree.props.onFocus!(); toast.render();
        vi.advanceTimersByTime(60_000); expect(toast.dismiss).not.toHaveBeenCalled();
        tree.props.onBlur!({ currentTarget: { contains: () => false }, relatedTarget: null }); toast.render();
        vi.advanceTimersByTime(TOAST_MS.info); expect(toast.dismiss).toHaveBeenCalledTimes(1);
    });
    it('a repeat of the same message restarts its time', () => {
        vi.useFakeTimers();
        const toast = mount('error'); toast.render();
        vi.advanceTimersByTime(7000); toast.repeat();
        vi.advanceTimersByTime(7000); expect(toast.dismiss).not.toHaveBeenCalled();
        vi.advanceTimersByTime(1000); expect(toast.dismiss).toHaveBeenCalledTimes(1);
    });
});
