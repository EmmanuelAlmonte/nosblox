/** D5 address/syntax policy for UI and preview. Rust remains authoritative. */
export function relayUrlPolicy(value: string): 'secure' | 'lan-plaintext' | 'invalid' {
    // Rust str::trim uses Unicode White_Space (JS trim also removes the BOM).
    const input = value.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, '');
    const [scheme, rest] = input.split('://');
    const authority = rest?.split(/[/?#]/)[0] ?? '';
    // Match Rust's raw spelling checks before URL can discard controls or
    // percent-decode a hostname. Escapes in the path remain allowed.
    if (!scheme || !/^(ws|wss)$/i.test(scheme) || !authority || /[\s\p{Cc}%\\]/u.test(authority)) return 'invalid';
    try {
        const url = new URL(input);
        if (!authority || !url.hostname || authority.includes('@') || url.username || url.password || input.includes('?') || input.includes('#')) return 'invalid';
        if (url.protocol === 'wss:') return 'secure';
        if (url.protocol !== 'ws:') return 'invalid';
        if (authority.startsWith('[')) {
            // URL rejects zone ids; D5 excludes IPv6 ULA and mapped IPv4.
            const first = url.hostname.slice(1, -1).split(':')[0] ?? '';
            return /^[0-9a-f]{4}$/i.test(first) && (parseInt(first, 16) & 0xffc0) === 0xfe80 ? 'lan-plaintext' : 'invalid';
        }
        // Check the original spelling, before URL normalizes legacy numeric hosts.
        const host = authority.split(':')[0] ?? '';
        const parts = host.split('.');
        if (parts.length !== 4 || parts.some(part => !/^(0|[1-9][0-9]{0,2})$/.test(part) || Number(part) > 255)) return 'invalid';
        const [a, b] = parts.map(Number);
        return a === 10 || a === 172 && b! >= 16 && b! <= 31 || a === 192 && b === 168 || a === 169 && b === 254 ? 'lan-plaintext' : 'invalid';
    }
    catch { return 'invalid'; }
}
