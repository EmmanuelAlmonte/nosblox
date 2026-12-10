import { useId, useRef, useState } from 'react';
import { TileText } from '../TileText';
import { draftLimit, draftMetadata, type DraftMetadata } from './draftMetadata';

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

type Preview = { name: string; version: string; summary: string | null };
const tipRoles = { author: 'Author', porter: 'Porter', upstream: 'Upstream', component: 'Component' } as const;
type TipDeclaration = { keyHint: string; role: keyof typeof tipRoles; weight: number };
type DraftResult = { messages: string[]; preview: Preview | null; tips?: TipDeclaration[] | null };
const messages = (...lines: string[]): DraftResult => ({ messages: lines, preview: null });
const unavailable = () => messages('Draft check unavailable.');

function readPreview(value: unknown): Preview | null {
    if (!value || typeof value !== 'object') return null;
    const { name, version, summary } = value as Record<string, unknown>;
    const text = (part: unknown, max: number): part is string =>
        typeof part === 'string' && part.length > 0 && [...part].length <= max;
    return text(name, 120) && text(version, 64) && (summary === null || text(summary, 280))
        ? { name, version, summary } : null;
}

function readTipDeclarations(value: unknown): TipDeclaration[] | null {
    if (!Array.isArray(value) || value.length > 8) return null;
    const tips: TipDeclaration[] = [];
    for (const entry of value) {
        if (!entry || typeof entry !== 'object') return null;
        const { keyHint, role, weight } = entry as Record<string, unknown>;
        if (typeof keyHint !== 'string' || !/^[0-9a-f]{8}…[0-9a-f]{8}$/.test(keyHint)
            || typeof role !== 'string' || !Object.hasOwn(tipRoles, role)
            || typeof weight !== 'number' || !Number.isInteger(weight) || weight < 1 || weight > 10000) return null;
        tips.push({ keyHint, role: role as keyof typeof tipRoles, weight });
    }
    return tips;
}

export async function checkDraft(text: string): Promise<DraftResult> {
    if (new TextEncoder().encode(text).length > draftLimit) return messages(findings['too-large']);
    try {
        const result = await window.__TAURI__?.core?.invoke<unknown>('draft_manifest_check', { text });
        if (!result || typeof result !== 'object') return unavailable();
        const { findings: codes, preview, tipDeclarations } = result as Record<string, unknown>;
        if (!Array.isArray(codes) || !codes.every(code => typeof code === 'string' && Object.hasOwn(findings, code))) {
            return unavailable();
        }
        if (codes.length > 0) return messages(...codes.map(code => findings[code as keyof typeof findings]));
        const card = readPreview(preview);
        if (preview !== null && !card) return unavailable();
        return {
            messages: [
                'Draft matches the package manifest rules. Nothing was approved or verified outside the pasted text.',
                ...(preview === null ? ['No suitable name and version for a catalog preview.'] : []),
            ],
            preview: card,
            tips: readTipDeclarations(tipDeclarations),
        };
    } catch {
        return unavailable();
    }
}

export function DraftTipDeclarations({ tips }: { tips: TipDeclaration[] | null }) {
    return <details>
        <summary>Declared tip recipients</summary>
        <p>Declared in this draft, not verified. Shortened public keys and relative weights only. No payout is calculated or sent.</p>
        {tips === null ? <p>These declarations could not be previewed.</p>
            : tips.length === 0 ? <p>No tip recipients declared.</p>
                : <ol>{tips.map(({ keyHint, role, weight }, index) => <li key={index}>
                    {tipRoles[role]} · <code>{keyHint}</code> · Weight {weight}
                </li>)}</ol>}
    </details>;
}

export function DraftCatalogPreview({ preview }: { preview: Preview }) {
    return <article className="tile draft-catalog-preview" aria-label="Draft preview">
        <div className="tile-body">
            <span className="eyebrow">Draft preview</span>
            <TileText title={preview.name} detail={`Version ${preview.version}`}/>
            {preview.summary && <p>{preview.summary}</p>}
        </div>
    </article>;
}

export function DraftManifestCheck() {
    const id = useId();
    const [text, setText] = useState('');
    const [result, setResult] = useState<DraftResult | null>(null);
    const [edits, setEdits] = useState<DraftMetadata | null>(null);
    const [editNote, setEditNote] = useState('');
    const [busy, setBusy] = useState(false);
    const generation = useRef(0);
    const oversized = new TextEncoder().encode(text).length > draftLimit;
    return <details className="how-check">
        <summary>Draft manifest check</summary>
        <p id={`${id}-hint`}>Paste a package manifest to check its JSON and required metadata locally. Nothing is saved, downloaded, installed, or published.</p>
        <label htmlFor={id}>Package manifest JSON (up to 64 KiB)</label>
        <textarea id={id} className="draft-manifest-input" aria-describedby={`${id}-hint`}
            value={text} rows={6} spellCheck={false} onChange={event => {
                generation.current++;
                setText(event.currentTarget.value);
                setResult(null);
                setEdits(null);
                setEditNote('');
                setBusy(false);
            }}/>
        <button type="button" className="checks-how" disabled={busy || oversized || !text.trim()} onClick={async () => {
            const current = ++generation.current;
            setBusy(true);
            setResult(null);
            setEdits(null);
            setEditNote('');
            try {
                const checked = await checkDraft(text);
                if (generation.current !== current) return;
                setResult(checked);
                const fields = checked.preview?.summary ? draftMetadata(text) : null;
                if (fields && fields.original.title.trim() === checked.preview?.name
                    && fields.original.summary.trim() === checked.preview?.summary) setEdits(fields.original);
            } finally {
                if (generation.current === current) setBusy(false);
            }
        }}>Check draft</button>
        <div role="status">
            {oversized ? findings['too-large'] : busy ? 'Checking draft…' : result?.messages.map(message => <p key={message}>{message}</p>)}
        </div>
        {result?.preview && <DraftCatalogPreview preview={result.preview}/>}
        {result?.tips !== undefined && <DraftTipDeclarations tips={result.tips}/>}
        {edits && <fieldset disabled={busy}>
            <legend>Edit catalog text</legend>
            <label htmlFor={`${id}-title`}>Display name</label>
            <input id={`${id}-title`} className="draft-manifest-input" value={edits.title} maxLength={120}
                onChange={event => { setEditNote(''); setEdits({ ...edits, title: event.currentTarget.value }); }}/>
            <label htmlFor={`${id}-summary`}>Summary</label>
            <textarea id={`${id}-summary`} className="draft-manifest-input" value={edits.summary} maxLength={280}
                onChange={event => { setEditNote(''); setEdits({ ...edits, summary: event.currentTarget.value }); }}/>
            <button type="button" className="checks-how" onClick={async () => {
                const fields = draftMetadata(text);
                if (!fields) return;
                const next = fields.replace(edits);
                if (next === text) { setEditNote('No changes to apply.'); return; }
                const current = ++generation.current;
                setBusy(true);
                setEditNote('');
                try {
                    const checked = await checkDraft(next);
                    if (generation.current !== current) return;
                    if (checked.preview?.name !== edits.title.trim() || checked.preview?.summary !== edits.summary.trim()) {
                        setEditNote('Not applied. Enter a valid display name and short summary. The draft text is unchanged.');
                        return;
                    }
                    setText(next);
                    setResult(checked);
                    setEditNote('Applied to the draft text above. Nothing was saved.');
                } finally {
                    if (generation.current === current) setBusy(false);
                }
            }}>Check and apply to draft text</button>
            <p role="status">{editNote}</p>
        </fieldset>}
    </details>;
}
