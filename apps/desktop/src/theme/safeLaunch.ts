declare global {
    interface Window {
        readonly __NOSBLOX_SAFE_LAUNCH__?: true;
    }
}

/** Set by the desktop boot script, not by browser state, environment data or a URL. */
export function safeLaunchActive(): boolean {
    const host = globalThis.window;
    return !!host?.__TAURI__ && host.__NOSBLOX_SAFE_LAUNCH__ === true;
}
