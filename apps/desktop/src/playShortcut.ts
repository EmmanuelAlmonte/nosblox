export const playShortcut = 'Alt+4';

/** Only the package page's explicitly marked Play button is eligible; never activate it. */
export function focusPackagePlay(stage: HTMLElement | null): boolean {
    const button = stage?.querySelector<HTMLButtonElement>('button[data-play-shortcut]');
    if (!button || button.matches(':disabled, [aria-disabled="true"]') ||
        button.closest('[hidden], [inert], [aria-hidden="true"]') || !button.getClientRects().length ||
        getComputedStyle(button).visibility !== 'visible') return false;
    button.focus();
    return button.ownerDocument.activeElement === button;
}
