/** Recover signaling after correcting a fast PC clock. Call only after explicit user confirmation. */
export async function resetSignalClockFloor(confirmed: true): Promise<void> {
    const core = window.__TAURI__?.core;
    if (!core) throw new Error('The desktop host is unavailable.');
    await core.invoke<null>('signal_reset_clock_floor', { confirmed });
}
