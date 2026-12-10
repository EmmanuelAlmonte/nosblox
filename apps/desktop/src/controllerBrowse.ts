const sampleMs = 100;
const targets = '.nav-rail .nav-list button.nav-item, #stage button.tile-open';
const editable = 'form, input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="dialog"]';
const directions = [12, 13, 14, 15]; // Up, down, left, right in the standard mapping.

/** D-pad browse focus only. No click, key synthesis, game input or persistence. */
export function controllerBrowse(host: Window): () => void {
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
    const move = (delta: -1 | 1) => {
        const active = doc.activeElement;
        if (doc.querySelector('dialog[open], [aria-modal="true"]') || active?.closest(editable)) return;
        const buttons = Array.from(doc.querySelectorAll<HTMLButtonElement>(targets)).filter(button =>
            !button.matches(':disabled, [aria-disabled="true"]') &&
            !button.closest('[hidden], [inert], [aria-hidden="true"]') &&
            !!button.getClientRects().length && host.getComputedStyle(button).visibility === 'visible'
        );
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
    const tick = () => {
        if (!foreground()) { stop(); return; }
        const live = pads();
        const previous = indexes.values().next().value;
        for (const index of indexes) if (!possible(live[index])) indexes.delete(index);
        const index = indexes.values().next().value;
        if (index === undefined) { stop(); return; }
        if (index !== previous) neutral = false;
        const pressed = directions.filter(i => live[index]?.buttons[i]?.pressed);
        if (pressed.length === 0) { neutral = true; return; }
        if (!neutral) return;
        neutral = false;
        if (pressed.length === 1) move(pressed[0] === 12 || pressed[0] === 14 ? -1 : 1);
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
