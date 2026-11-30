import { useEffect, useRef, useState } from 'react';
import { relayRestrictedText } from '../api/socialErrors';

export const relayKeyTexts = {
    copy: 'Copy my key',
    copied: "Your key (npub) is copied. Send it to the relay's owner.",
    failed: 'Could not copy. Your key is in Profile.',
} as const;

/** True when an inline social error says a relay refuses this account (RELAY_RESTRICTED). */
export const offersKeyCopy = (message: string, npub?: string | null): npub is string =>
    message === relayRestrictedText && Boolean(npub);

/**
 * The small Copy my key button shown under an inline RELAY_RESTRICTED error, so the player can
 * send their npub to the relay's owner. Nothing for any other error or without an npub.
 */
export function CopyMyKey({ message, npub }: { message: string; npub?: string | null }) {
    const [note, setNote] = useState('');
    const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    useEffect(() => () => clearTimeout(timer.current), []);
    if (!offersKeyCopy(message, npub)) return null;
    const copy = async () => {
        try { await navigator.clipboard.writeText(npub); setNote(relayKeyTexts.copied); }
        catch { setNote(relayKeyTexts.failed); }
        clearTimeout(timer.current); timer.current = setTimeout(() => setNote(''), 4000);
    };
    return <p className="relay-key-copy">
        <button type="button" className="small-btn" onClick={() => void copy()}>{relayKeyTexts.copy}</button>
        <span className="hint" role="status">{note}</span>
    </p>;
}
