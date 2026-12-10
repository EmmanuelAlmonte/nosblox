import { useState } from 'react';
import { captureSupportActivity, supportActivityPreview, type SupportActivityRow } from '../supportActivity';

export function SupportActivityPanel() {
    const [snapshot, setSnapshot] = useState<{
        rows: readonly SupportActivityRow[]; excluded: ReadonlySet<SupportActivityRow>;
    } | null>(null);
    const refresh = () => {
        const rows = captureSupportActivity();
        // Retain choices only for the same surviving rows, even when two
        // projected lines look identical. No identity goes into the export.
        setSnapshot(previous => ({ rows, excluded: new Set(rows.filter(row => previous?.excluded.has(row))) }));
    };
    const include = (row: SupportActivityRow, selected: boolean) => {
        setSnapshot(previous => {
            if (!previous?.rows.includes(row)) return previous;
            const excluded = new Set(previous.excluded);
            if (selected) excluded.delete(row);
            else excluded.add(row);
            return { rows: previous.rows, excluded };
        });
    };
    const preview = snapshot ? supportActivityPreview(snapshot.rows.filter(row => !snapshot.excluded.has(row))) : '';
    return <section className="panel" aria-label="Support">
        <h2>Support</h2>
        <p>Preview recent launcher activity before copying it to share. It omits messages, account details, paths and network addresses. Game and system logs aren’t included.</p>
        <button type="button" className="btn" onClick={refresh}>
            {snapshot === null ? 'Preview launcher activity' : 'Refresh preview'}
        </button>
        {snapshot?.rows.length === 0 && <p className="hint" role="status">No launcher activity yet.</p>}
        {!!snapshot?.rows.length && <details>
            <summary>Choose which entries to include</summary>
            <fieldset>
                <legend>Included in the copyable preview</legend>
                {snapshot.rows.map((row, index) => <label className="check" key={index}>
                    <input type="checkbox" checked={!snapshot.excluded.has(row)}
                        onChange={event => include(row, event.currentTarget.checked)}/>
                    {row.line}
                </label>)}
            </fieldset>
        </details>}
        {!!snapshot?.rows.length && !preview && <p className="hint" role="status">No activity entries selected.</p>}
        {preview && <>
            <label className="field">Launcher activity preview<textarea readOnly rows={8} value={preview}/></label>
            <p className="hint">Select and copy what you want to share. Nothing is uploaded.</p>
        </>}
    </section>;
}
