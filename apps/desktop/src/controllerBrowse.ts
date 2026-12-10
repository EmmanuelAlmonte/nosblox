const sampleMs = 100;
const railTarget = '.nav-rail .nav-list button.nav-item';
const detailsTarget = '#stage button.tile-open';
const targets = `${railTarget}, ${detailsTarget}`;
const editable = 'form, input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="dialog"]';
const directions = [12, 13, 14, 15]; // Up, down, left, right in the standard mapping.
const browseButtons = [0, ...directions]; // A (south) and the D-pad.
const allowedRail = ['home', 'games', 'discover'] as const;
type BrowsePage = (typeof allowedRail)[number];
export type BrowseRoute = { kind: 'rail'; page: BrowsePage } | { kind: 'details'; id: string };

export function isBrowsePage(page: string | null): page is BrowsePage {
    return allowedRail.some(allowed => allowed === page);
}

/** D-pad focus and an explicit browse-only A route; never press a DOM control. */
export function controllerBrowse(host: Window, browse: (intent: BrowseRoute) => void): () => void {
    if (typeof host.navigator?.getGamepads !== 'function') return () => {};
    const doc = host.document;
    const indexes = new Set<number>();
    let timer: number | undefined;
    let neutral = false;
    let checkedInitially = false;
    let marked: HTMLButtonElement | undefined;
    const possible = (pad: Gamepad | null | undefined): pad is Gamepad =>
        !!pad?.connected && pad.mapping === 'standard';
    const foreground = () => doc.visibilityState === 'visible' && doc.hasFocus();
    const pads = () => {
        try { return host.navigator.getGamepads(); }
        catch { return []; }
    };
    const clearMark = () => { marked?.removeAttribute('data-controller-focus'); marked = undefined; };
    const stop = () => {
        if (timer !== undefined) {
            host.clearInterval(timer);
            doc.removeEventListener('focusout', clearMark);
        }
        timer = undefined;
        neutral = false;
        clearMark();
    };
    const blocked = () => !!doc.querySelector('dialog[open], [aria-modal="true"]') || !!doc.activeElement?.closest(editable);
    const visible = (button: HTMLButtonElement) => button.isConnected &&
        !button.matches(':disabled, [aria-disabled="true"]') &&
        !button.closest('[hidden], [inert], [aria-hidden="true"]') &&
        !!button.getClientRects().length && host.getComputedStyle(button).visibility === 'visible';
    const move = (delta: -1 | 1) => {
        if (blocked()) return;
        const active = doc.activeElement;
        const buttons = Array.from(doc.querySelectorAll<HTMLButtonElement>(targets)).filter(visible);
        const index = buttons.findIndex(button => button === active);
        if (index < 0 && active && active !== doc.body && active !== doc.documentElement && active.id !== 'stage') return;
        const next = index >= 0 ? buttons[index + delta] : buttons.find(button => button.hasAttribute('aria-current')) ?? buttons[0];
        if (!next) return;
        next.focus();
        if (doc.activeElement === next) {
            clearMark();
            marked = next;
            next.setAttribute('data-controller-focus', '');
        }
    };
    const openFocused = () => {
        if (!marked || marked !== doc.activeElement || blocked() || !visible(marked)) return;
        const page = marked.getAttribute('data-controller-rail');
        const id = marked.getAttribute('data-controller-details');
        const route: BrowseRoute | null = marked.matches(railTarget) && isBrowsePage(page) ? { kind: 'rail', page }
            : marked.matches(detailsTarget) && id && /^[a-z0-9-]{1,80}$/.test(id) ? { kind: 'details', id } : null;
        if (!route) return;
        clearMark();
        browse(route);
    };
    const tick = () => {
        if (!foreground()) { stop(); return; }
        const live = pads();
        const previous = indexes.values().next().value;
        for (const index of indexes) if (!possible(live[index])) indexes.delete(index);
        const index = indexes.values().next().value;
        if (index === undefined) { stop(); return; }
        if (index !== previous) neutral = false;
        const pressed = browseButtons.filter(i => live[index]?.buttons[i]?.pressed);
        if (pressed.length === 0) { neutral = true; return; }
        if (!neutral) return;
        neutral = false;
        if (pressed.length !== 1) return;
        if (pressed[0] === 0) openFocused();
        else move(pressed[0] === 12 || pressed[0] === 14 ? -1 : 1);
    };
    const sync = () => {
        if (!foreground()) { stop(); return; }
        if (!checkedInitially) {
            checkedInitially = true;
            for (const pad of pads()) if (possible(pad)) indexes.add(pad.index);
        }
        if (indexes.size && timer === undefined) {
            doc.addEventListener('focusout', clearMark);
            timer = host.setInterval(tick, sampleMs);
        }
    };
    const connected = (event: GamepadEvent) => {
        if (!possible(event.gamepad)) return;
        indexes.add(event.gamepad.index);
        sync();
    };
    const disconnected = (event: GamepadEvent) => {
        indexes.delete(event.gamepad.index);
        stop();
        sync();
    };
    host.addEventListener('gamepadconnected', connected);
    host.addEventListener('gamepaddisconnected', disconnected);
    host.addEventListener('focus', sync);
    host.addEventListener('blur', stop);
    doc.addEventListener('visibilitychange', sync);
    sync();
    return () => {
        stop();
        host.removeEventListener('gamepadconnected', connected);
        host.removeEventListener('gamepaddisconnected', disconnected);
        host.removeEventListener('focus', sync);
        host.removeEventListener('blur', stop);
        doc.removeEventListener('visibilitychange', sync);
    };
}
