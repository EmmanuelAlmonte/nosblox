// Support gets an allowlisted projection of recent UI events, not diagnostic records.
// This memory-only list survives diagnostic flushes and is reset with the app.
const labels = {
    'ui.nav': 'Screen opened',
    'ui.action': 'Action started',
    'ui.toast': 'Message shown',
    'ui.state': 'State changed',
    'ui.error': 'Launcher error',
} as const;
const levels = new Set(['error', 'warn', 'info', 'debug', 'trace']);
const codes = new Set([
    'SERVER_EXITED', 'PROCESS_START', 'GAME_MISSING', 'CONTENT_MISSING', 'READINESS_TIMEOUT',
    'HOST_NOT_RUNNING', 'HOST_UNREACHABLE', 'LOCAL_NETWORK_BLOCKED', 'RELAY_AUTH_REQUIRED',
    'RELAY_AUTH_REFUSED', 'KEYCHAIN_UNAVAILABLE', 'PROTECT_FAILED',
]);
const limit = 24;
const recent: string[] = [];

export function rememberSupportEvent(event: string, level: unknown, code: unknown): void {
    if (!Object.hasOwn(labels, event)) return;
    const minute = new Date(Date.now()).toISOString().slice(0, 16) + 'Z';
    const levelNote = typeof level === 'string' && levels.has(level) ? ` [${level}]` : '';
    const codeNote = typeof code === 'string' && codes.has(code) ? ` · ${code}` : '';
    recent.push(`${minute} · ${labels[event as keyof typeof labels]}${levelNote}${codeNote}`);
    if (recent.length > limit) recent.shift();
}

export function supportActivityPreview(): string {
    return recent.length ? ['NosBlox launcher activity', ...recent].join('\n') : '';
}

export function resetSupportActivity(): void { recent.length = 0; }
