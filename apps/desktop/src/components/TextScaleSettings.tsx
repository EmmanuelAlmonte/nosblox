import { useState } from 'react';
import { readTextScale, setTextScale, textScales, type TextScale } from '../theme/textScale';

export function TextScaleSettings() {
    const [choice, setChoice] = useState(readTextScale);
    const [pending, setPending] = useState(false);
    const [error, setError] = useState('');
    const change = async (next: TextScale) => {
        setPending(true);
        setError('');
        try {
            const saved = await setTextScale(next);
            setChoice(next);
            if (!saved) setError('This device could not save the setting. It lasts until NosBlox closes.');
        } catch {
            setError('Could not change text size. Try again.');
        } finally {
            setPending(false);
        }
    };
    return <div className="panel settings-theme">
        <h2>Text size</h2>
        <fieldset className="theme-choice" disabled={pending}>
            <legend className="visually-hidden">Text size</legend>
            {textScales.map(scale => <label className="check" key={scale}>
                <input type="radio" name="text-scale" value={scale} checked={choice === scale} onChange={() => void change(scale)}/>
                {scale}%
            </label>)}
        </fieldset>
        <p className="hint">Enlarges labels and controls together. Only this device.</p>
        {error && <p className="error-text" role="alert">{error}</p>}
    </div>;
}
