import { useId, useState } from 'react';

const limit = 64 * 1024;
const findings = {
    'too-large': 'Paste no more than 64 KiB of JSON.',
    'json-object': 'Enter one valid JSON object.',
    license: 'Add the required license text.',
    'artifact-hash': 'Supply a valid SHA-256 pin for each declared artifact.',
    'artifact-source': 'Supply an HTTPS source URL for each declared artifact.',
    'runtime-downloads': 'Check the runtime download declaration, description, and HTTPS sources.',
    unresolved: 'Fill in unresolved manifest values.',
    'manifest-fields': 'Some package fields are missing or do not meet the manifest requirements.',
} as const;

export async function checkDraft(text: string): Promise<string[]> {
    if (new TextEncoder().encode(text).length > limit) return [findings['too-large']];
    try {
        const result = await window.__TAURI__?.core?.invoke<unknown>('draft_manifest_check', { text });
        if (!Array.isArray(result) || !result.every(code => typeof code === 'string' && Object.hasOwn(findings, code))) {
            return ['Draft check unavailable.'];
        }
        return result.length > 0 ? result.map(code => findings[code as keyof typeof findings])
            : ['Draft matches the package manifest rules. Nothing was approved or verified outside the pasted text.'];
    } catch {
        return ['Draft check unavailable.'];
    }
}

export function DraftManifestCheck() {
    const id = useId();
    const [text, setText] = useState('');
    const [result, setResult] = useState<string[]>([]);
    const [busy, setBusy] = useState(false);
    const oversized = new TextEncoder().encode(text).length > limit;
    return <details className="how-check">
        <summary>Draft manifest check</summary>
        <p id={`${id}-hint`}>Paste a package manifest to check its JSON and required metadata locally. Nothing is saved, downloaded, installed, or published.</p>
        <label htmlFor={id}>Package manifest JSON (up to 64 KiB)</label>
        <textarea id={id} className="draft-manifest-input" aria-describedby={`${id}-hint`}
            value={text} rows={6} spellCheck={false} readOnly={busy} onChange={event => {
                setText(event.currentTarget.value);
                setResult([]);
            }}/>
        <button type="button" className="checks-how" disabled={busy || oversized || !text.trim()} onClick={async () => {
            setBusy(true);
            setResult([]);
            try {
                setResult(await checkDraft(text));
            } finally {
                setBusy(false);
            }
        }}>Check draft</button>
        <div role="status">
            {oversized ? findings['too-large'] : busy ? 'Checking draft…' : result.map(message => <p key={message}>{message}</p>)}
        </div>
    </details>;
}
