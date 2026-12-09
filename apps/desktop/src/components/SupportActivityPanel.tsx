import { useState } from 'react';
import { supportActivityPreview } from '../supportActivity';

export function SupportActivityPanel() {
    const [preview, setPreview] = useState<string | null>(null);
    return <section className="panel" aria-label="Support">
        <h2>Support</h2>
        <p>Preview recent launcher activity before copying it to share. It omits messages, account details, paths and network addresses. Game and system logs aren’t included.</p>
        <button type="button" className="btn" onClick={() => setPreview(supportActivityPreview())}>
            {preview === null ? 'Preview launcher activity' : 'Refresh preview'}
        </button>
        {preview === '' && <p className="hint" role="status">No launcher activity yet.</p>}
        {preview && <>
            <label className="field">Launcher activity preview<textarea readOnly rows={8} value={preview}/></label>
            <p className="hint">Select and copy what you want to share. Nothing is uploaded.</p>
        </>}
    </section>;
}
