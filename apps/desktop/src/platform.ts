// The PC's platform, for wording only (a path hint, a Windows-only firewall line) and for
// offering the macOS folder picker. Never a security decision: the host checks every path.
export function onMac(): boolean {
    try { return /Mac/i.test(globalThis.navigator?.userAgent ?? ''); }
    catch { return false; }
}
export function onWindows(): boolean {
    try { return /Windows/i.test(globalThis.navigator?.userAgent ?? ''); }
    catch { return false; }
}
/** The host has a system folder picker (ADR 0017): macOS and Windows. */
export const hasFolderPicker = (): boolean => onMac() || onWindows();
/** An example absolute path in this PC's own form. */
export const pathPlaceholder = (): string => onMac() ? '/Users/…' : 'C:\\…';
