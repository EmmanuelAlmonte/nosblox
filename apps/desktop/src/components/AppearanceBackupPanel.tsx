import { useRef, useState } from 'react';
import { themeNames, type ThemeChoice } from '../theme/theme';
import { readTextScale } from '../theme/textScale';
import { formatAppearanceBackup, readAppearanceBackup, type AppearanceBackup } from '../theme/appearanceBackup';
import { safeLaunchActive } from '../theme/safeLaunch';

export function AppearanceBackupPanel({ theme, apply }: { theme: ThemeChoice; apply: (backup: AppearanceBackup) => Promise<boolean> }) {
    const [exported, setExported] = useState('');
    const [input, setInput] = useState('');
    const [review, setReview] = useState<AppearanceBackup | null>(null);
    const [busy, setBusy] = useState(false);
    const [status, setStatus] = useState('');
    // Invalidate an old Apply handler immediately, before React paints a new paste.
    const current = useRef({ input: '', review: null as AppearanceBackup | null, applying: false });
    const reviewBackup = () => {
        if (current.current.applying) return;
        const next = readAppearanceBackup(current.current.input);
        current.current.review = next;
        setReview(next);
        setStatus(next ? '' : 'That isn’t a supported appearance backup. Nothing changed.');
    };
    const restore = async () => {
        if (!review || current.current.review !== review || current.current.applying || safeLaunchActive()) return;
        current.current.applying = true;
        setBusy(true);
        setStatus('');
        try {
            const saved = await apply(review);
            current.current.review = null;
            current.current.input = '';
            setReview(null);
            setInput('');
            setStatus(saved ? 'Appearance restored on this device.' : 'Appearance applied, but this device couldn’t save all changes.');
        } catch {
            setStatus('Could not restore the appearance settings. Try again.');
        } finally {
            current.current.applying = false;
            setBusy(false);
        }
    };
    return <section className="panel" aria-label="Appearance backup">
        <h2>Appearance backup</h2>
        <p>Move your theme and text size to another device. This backup has no account or game data.</p>
        <button type="button" className="btn" disabled={busy} onClick={() => { setExported(formatAppearanceBackup(theme, readTextScale())); setStatus(''); }}>Preview backup</button>
        {exported && <>
            <label className="field">Appearance backup text<textarea rows={5} readOnly value={exported}/></label>
            <p className="hint">Select and copy the backup text to move it.</p>
        </>}
        <label className="field">Paste an appearance backup<textarea rows={4} maxLength={512} disabled={busy} value={input}
            onChange={event => {
                if (current.current.applying) return;
                current.current.input = event.target.value;
                current.current.review = null;
                setInput(event.target.value); setReview(null); setStatus('');
            }}/></label>
        <button type="button" className="btn" disabled={!input.trim() || busy} onClick={reviewBackup}>Review backup</button>
        {review && <>
            <p><strong>Theme:</strong> {themeNames[review.theme]} · <strong>Text size:</strong> {review.textScale}%</p>
            <p className="hint">Applying this backup replaces only those two settings on this device.</p>
            <button type="button" className="btn" disabled={busy} onClick={() => void restore()}>Apply appearance backup</button>
        </>}
        {status && <p role="status">{status}</p>}
    </section>;
}
