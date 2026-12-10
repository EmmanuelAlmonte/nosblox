export type DraftMetadata = { title: string; summary: string };
export const draftLimit = 64 * 1024;

/** Locate only existing v2 display values. Everything outside their spans is untouched. */
export function draftMetadata(source: string) {
    if (new TextEncoder().encode(source).length > draftLimit) return null;
    let root: unknown;
    try { root = JSON.parse(source) as unknown; } catch { return null; }
    if (!root || typeof root !== 'object' || Array.isArray(root)) return null;
    const { schema_version: schema, title, summary } = root as Record<string, unknown>;
    if (schema !== 2 || typeof title !== 'string' || typeof summary !== 'string') return null;

    // JSON.parse checks the syntax first. The walk only distinguishes whole
    // strings from structural tokens; unquoted colons count raw object members.
    const tokens = [...source.matchAll(/"(?:\\[\s\S]|[^"\\])*"|[{}[\]:]/g)];
    let depth = 0, members = 0;
    const spans: Partial<Record<keyof DraftMetadata, [number, number]>> = {};
    tokens.forEach(([token], i) => {
        if (token === '{' || token === '[') depth++;
        if (token === '}' || token === ']') depth--;
        if (token !== ':') return;
        members++;
        if (depth !== 1) return;
        const rawKey = tokens[i - 1]?.[0];
        if (!rawKey?.startsWith('"')) return;
        const key: unknown = JSON.parse(rawKey);
        const value = tokens[i + 1];
        if ((key === 'title' || key === 'summary') && value?.[0].startsWith('"')) {
            spans[key] = [value.index, value.index + value[0].length];
        }
    });
    // Parsing collapses duplicates, even when escaped keys decode to the same
    // string. Every discarded member reduces the count at least once.
    const pending = [root];
    for (let next: object | undefined; (next = pending.pop());) {
        if (!Array.isArray(next)) members -= Object.keys(next).length;
        for (const value of Object.values(next)) {
            if (value && typeof value === 'object') pending.push(value);
        }
    }
    if (members !== 0 || !spans.title || !spans.summary) return null;

    const original = { title, summary };
    return {
        original,
        replace(edits: DraftMetadata) {
            let edited = source;
            const fields = (['title', 'summary'] as const)
                .map(key => ({ key, span: spans[key]! }))
                .sort((a, b) => b.span[0] - a.span[0]);
            for (const { key, span: [start, end] } of fields) {
                if (edits[key] !== original[key]) {
                    edited = edited.slice(0, start) + JSON.stringify(edits[key]) + edited.slice(end);
                }
            }
            return edited;
        },
    };
}
