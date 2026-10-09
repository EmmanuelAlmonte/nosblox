import React, { isValidElement, type ReactElement, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { Dialog } from '../src/components/shared';
import { SignerApprovalBanner, SignerApprovalContext, SignerApprovalProvider } from '../src/components/SignerApprovalBanner';
import { MockApi } from '../src/api/mock';
import type { SignerAuthRequest } from '../src/api/types';

// Isolated component hooks and native-dialog doubles exercise context and lifecycle
// together without adding a DOM dependency.
const hooks = vi.hoisted(() => ({
    current: null as Fiber | null, cursor: 0, context: null as unknown, dirty: false, nextId: 0,
}));
interface Slot { value?: unknown; dependencies?: readonly unknown[]; cleanup?: void | (() => void); }
interface Fiber { slots: Slot[]; pending: (() => void)[]; }
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    const slot = () => {
        const index = hooks.cursor++;
        return hooks.current!.slots[index] ??= {};
    };
    const same = (a?: readonly unknown[], b?: readonly unknown[]) => a && b && a.length === b.length && a.every((value, i) => Object.is(value, b[i]));
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const state = slot();
            if (!('value' in state)) state.value = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [state.value, (update: T | ((previous: T) => T)) => {
                state.value = typeof update === 'function' ? (update as (previous: T) => T)(state.value as T) : update;
                hooks.dirty = true;
            }];
        },
        useRef: <T,>(initial: T) => { const state = slot(); return state.value ??= { current: initial }; },
        useId: () => { const state = slot(); return state.value ??= `dialog-${++hooks.nextId}`; },
        useContext: () => hooks.context,
        useCallback: <T,>(callback: T, dependencies: readonly unknown[]) => {
            const state = slot();
            if (!same(state.dependencies, dependencies)) { state.value = callback; state.dependencies = dependencies; }
            return state.value;
        },
        useEffect: (effect: () => void | (() => void), dependencies?: readonly unknown[]) => {
            const state = slot();
            if (same(state.dependencies, dependencies)) return;
            state.dependencies = dependencies;
            hooks.current!.pending.push(() => { state.cleanup?.(); state.cleanup = effect(); });
        },
    };
});
type Element = ReactElement<Record<string, unknown>>;
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    return isValidElement<Record<string, unknown>>(node) ? [node, ...elements(node.props.children)] : [];
}
function mount(root: () => ReactNode) {
    const fibers = new Map<string, Fiber>();
    const nodes = new Map<string, { showModal: ReturnType<typeof vi.fn>; close: ReturnType<typeof vi.fn> }>();
    let tree: ReactNode;
    const render = () => {
        let rounds = 0;
        do {
            hooks.dirty = false;
            const seen = new Set<string>();
            const effects: (() => void)[] = [];
            const visit = (node: ReactNode, path: string): ReactNode => {
                if (Array.isArray(node)) return node.map((child, i) => visit(child, `${path}/${i}`));
                if (!isValidElement<Record<string, unknown>>(node)) return node;
                if (node.type === SignerApprovalContext.Provider) {
                    const previous = hooks.context; hooks.context = node.props.value;
                    const children = visit(node.props.children as ReactNode, `${path}/provider`);
                    hooks.context = previous; return children;
                }
                if (typeof node.type === 'function') {
                    seen.add(path);
                    const fiber = fibers.get(path) ?? { slots: [], pending: [] };
                    fibers.set(path, fiber); hooks.current = fiber; hooks.cursor = 0;
                    const result = (node.type as (props: unknown) => ReactNode)(node.props);
                    const children = visit(result, `${path}/render`);
                    effects.push(...fiber.pending.splice(0)); return children;
                }
                if (node.type === 'dialog') {
                    const native = nodes.get(path) ?? { showModal: vi.fn(), close: vi.fn() };
                    nodes.set(path, native);
                    (node.props.ref as { current: unknown }).current = native;
                }
                return React.cloneElement(node, { key: node.key ?? path }, visit(node.props.children as ReactNode, `${path}/children`));
            };
            tree = visit(root(), 'root');
            for (const [path, fiber] of fibers) if (!seen.has(path)) {
                fiber.slots.forEach(slot => slot.cleanup?.()); fibers.delete(path);
            }
            effects.forEach(effect => effect());
            if (++rounds > 8) throw new Error('Component updates did not settle.');
        } while (hooks.dirty);
        return tree;
    };
    render();
    return {
        render, html: () => renderToStaticMarkup(tree), tree: () => tree,
        clickOpen: () => {
            const button = elements(tree).find(element => element.type === 'button' && element.props.children === 'Open');
            expect(button).toBeDefined(); (button!.props.onClick as () => void)();
        },
        unmount: () => { fibers.forEach(fiber => fiber.slots.forEach(slot => slot.cleanup?.())); fibers.clear(); },
    };
}
let mounted: ReturnType<typeof mount> | undefined;
afterEach(() => { mounted?.unmount(); mounted = undefined; vi.restoreAllMocks(); vi.unstubAllGlobals(); hooks.context = null; });
const settle = async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); };
const prompts = (node: unknown) => elements(node).filter(element => element.props['aria-label'] === 'Signer approval');
async function setup() {
    hooks.nextId = 0;
    vi.stubGlobal('document', { activeElement: null, body: {}, getElementById: () => ({ focus: () => {} }) });
    vi.stubGlobal('HTMLElement', class {});
    const api = new MockApi(0);
    let receive: (request: SignerAuthRequest) => void = () => {};
    const stop = vi.fn();
    const subscribe = vi.spyOn(api, 'onSignerAuthUrl').mockImplementation(async handler => { receive = handler; return stop; });
    const open = vi.spyOn(api, 'openSignerAuthUrl').mockResolvedValue(undefined);
    return { api, receive: (request: SignerAuthRequest) => receive(request), open, subscribe, stop };
}
const request = { host: 'signer.example.test', url: 'https://signer.example.test/approve' };
describe('signer approval dialog routing', () => {
    it('shows the prompt inside an open dialog, opens there, and moves back to the page on close', async () => {
        const { api, receive, open, subscribe, stop } = await setup();
        let dialogOpen = true;
        mounted = mount(() => React.createElement(SignerApprovalProvider, { api, children: React.createElement('div', {},
            React.createElement(SignerApprovalBanner),
            dialogOpen && React.createElement(Dialog, { title: 'Connect', onClose: () => { dialogOpen = false; }, children: 'Connection form' }),
        ) }));
        await settle(); receive(request); mounted.render();
        const dialog = elements(mounted.tree()).find(element => element.type === 'dialog')!;
        expect(prompts(dialog)).toHaveLength(1); expect(prompts(mounted.tree())).toHaveLength(1);
        const content = dialog.props.children as ReactNode[];
        expect(prompts(content[1])).toHaveLength(1); expect(content[2]).toBe('Connection form');
        mounted.clickOpen(); await settle(); mounted.render();
        expect(open).toHaveBeenCalledExactlyOnceWith(request.url);
        const close = elements(dialog).find(element => element.type === 'button' && element.props['aria-label'] === 'Close dialog')!;
        (close.props.onClick as () => void)(); mounted.render();
        expect(elements(mounted.tree()).filter(element => element.type === 'dialog')).toHaveLength(0);
        expect(prompts(mounted.tree())).toHaveLength(1); expect(mounted.html()).toContain(request.host);
        expect(subscribe).toHaveBeenCalledOnce();
        mounted.unmount(); expect(stop).toHaveBeenCalledOnce(); mounted = undefined;
    });
    it('renders only in the topmost nested dialog and moves to the remaining dialog', async () => {
        const { api, receive } = await setup();
        let nested = false;
        mounted = mount(() => React.createElement(SignerApprovalProvider, { api, children: React.createElement('div', {},
            React.createElement(SignerApprovalBanner),
            React.createElement(Dialog, { title: 'Outer', onClose: () => {}, children: [
                'Outer content', nested && React.createElement(Dialog, { key: 'inner', title: 'Inner', onClose: () => { nested = false; }, children: 'Inner content' }),
            ] }),
        ) }));
        await settle(); receive(request); mounted.render();
        nested = true; mounted.render();
        const dialogs = elements(mounted.tree()).filter(element => element.type === 'dialog');
        expect(dialogs).toHaveLength(2); expect(prompts(mounted.tree())).toHaveLength(1);
        expect(prompts(dialogs[1])).toHaveLength(1);
        const directOuter = (dialogs[0]!.props.children as ReactNode[]).filter(child => isValidElement<Record<string, unknown>>(child) && child.props['aria-label'] === 'Signer approval');
        expect(directOuter).toHaveLength(0);
        const close = elements(dialogs[1]).find(element => element.type === 'button' && element.props['aria-label'] === 'Close dialog')!;
        (close.props.onClick as () => void)(); mounted.render();
        const remaining = elements(mounted.tree()).find(element => element.type === 'dialog')!;
        expect(prompts(remaining)).toHaveLength(1); expect(prompts(mounted.tree())).toHaveLength(1);
    });
    it('keeps Dialog working without a provider, with no prompt or error', async () => {
        await setup();
        mounted = mount(() => React.createElement(Dialog, { title: 'Standalone', onClose: () => {}, children: 'Standalone content' }));
        expect(mounted.html()).toContain('Standalone content'); expect(mounted.html()).toContain('<dialog');
        expect(prompts(mounted.tree())).toHaveLength(0); expect(mounted.html()).not.toContain('role="alert"');
    });
});
