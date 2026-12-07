import { useEffect, useMemo, useRef, useState, type Ref } from 'react';
import type { AppLifecycleApi } from '../api/types';
import { action as diagAction } from '../diag';
import { Dialog } from './shared';
// SL1 (docs/design/session-lifecycle.md section 5): nosblox stays open while a game runs.
// The backend hides or minimizes the window on the close button and asks before Quit; this
// file draws the one-time note and the quit dialog (rule 7: the web front end draws both).

export const keepOpenTexts = {
    note: 'nosblox stays open while your game runs. Stop the game to close it.',
    dismiss: 'Dismiss',
    title: 'Your game is still running',
    body: "If nosblox closes, friends can't join you and your game can't join them.",
    keep: 'Keep playing',
    stop: 'Stop the game and quit',
    stopping: 'Stopping the game…',
} as const;

/** Browser storage key: the note was shown and dismissed on this install. */
export const NOTE_KEY = 'nosblox.staysOpenNote';

/** Whether this install already showed (and the player dismissed) the note. Storage may be missing or throw. */
export function noteSeen(): boolean {
    try { return globalThis.localStorage?.getItem(NOTE_KEY) === '1'; }
    catch { return false; }
}
/** Remembers the note; returns false when this device cannot keep it (it then lasts until nosblox closes). */
export function rememberNote(): boolean {
    try { globalThis.localStorage.setItem(NOTE_KEY, '1'); return true; }
    catch { return false; }
}

export interface QuitState { open: boolean; pending: boolean; error: string }
export const closedQuit: QuitState = { open: false, pending: false, error: '' };

/** The error text a failed "Stop the game and quit" shows, verbatim as the backend wrote it. */
const errorText = (error: unknown): string => {
    const text = error instanceof Error ? error.message : typeof error === 'string' ? error : '';
    return text.trim() || 'The game could not be stopped. Try again.';
};

/**
 * The note and the quit dialog without React: the backend's events, the player's choices and
 * the stop command. `changed` is called after every change.
 */
export class KeepOpenModel {
    quit: QuitState = closedQuit;
    note = false;
    /** Dismissed in this run, even where storage cannot keep it. */
    private dismissed = false;
    constructor(private api: AppLifecycleApi, private changed: () => void) {}
    /** `lifecycle://stays-open`: the note, the first time only. */
    staysOpen(): void {
        if (this.note || this.dismissed || noteSeen()) return;
        this.note = true;
        this.changed();
    }
    dismissNote(): void {
        this.dismissed = true;
        rememberNote();
        this.note = false;
        this.changed();
    }
    /** `lifecycle://quit-asked`: the dialog opens with Keep playing focused. */
    quitAsked(): void {
        if (this.quit.open) return;
        this.quit = { open: true, pending: false, error: '' };
        this.changed();
    }
    /** Keep playing, Escape or ×: the dialog closes and nothing else changes. Ignored while Stop runs. */
    keepPlaying(): void {
        if (!this.quit.open || this.quit.pending) return;
        diagAction('quit-keep-playing', { page: 'shell' });
        this.quit = closedQuit;
        this.changed();
    }
    /** Stop the game and quit: on success nosblox exits; a failure keeps the dialog open with the error. */
    async stopAndQuit(): Promise<void> {
        if (!this.quit.open || this.quit.pending) return;
        const op = diagAction('quit-stop', { page: 'shell' });
        this.quit = { open: true, pending: true, error: '' };
        this.changed();
        try {
            if (!this.api.stopGameAndQuit) throw new Error('nosblox cannot stop the game from here. Use Stop on the game page.');
            await this.api.stopGameAndQuit(op);
        }
        catch (error) {
            this.quit = { open: true, pending: false, error: errorText(error) };
            this.changed();
        }
    }
}

export function StaysOpenNote({ show, onDismiss }: { show: boolean; onDismiss: () => void }) {
    if (!show) return null;
    return <section className="stays-open-note" aria-label="nosblox stays open">
        <p role="status">{keepOpenTexts.note}</p>
        <button className="btn" onClick={onDismiss}>{keepOpenTexts.dismiss}</button>
    </section>;
}

/** The quit dialog (rule 3). Escape and × are Keep playing; both buttons wait while Stop runs. */
export function QuitDialogContent({ state, onKeep, onStop, keepRef }: { state: QuitState; onKeep: () => void; onStop: () => void; keepRef?: Ref<HTMLButtonElement> }) {
    if (!state.open) return null;
    return <Dialog title={keepOpenTexts.title} onClose={onKeep}>
        <p>{keepOpenTexts.body}</p>
        <div className="actions">
            <button ref={keepRef} className="btn btn-play" disabled={state.pending} onClick={onKeep}>{keepOpenTexts.keep}</button>
            <button className="btn btn-danger" disabled={state.pending} onClick={onStop}>{state.pending ? keepOpenTexts.stopping : keepOpenTexts.stop}</button>
        </div>
        {state.error && <p className="error-text" role="alert">{state.error}</p>}
    </Dialog>;
}

/** [`QuitDialogContent`] with Keep playing focused once the dialog opened (the Dialog's own effect runs first). */
function QuitDialog(props: { state: QuitState; onKeep: () => void; onStop: () => void }) {
    const keep = useRef<HTMLButtonElement>(null);
    useEffect(() => { keep.current?.focus(); }, []);
    return <QuitDialogContent {...props} keepRef={keep}/>;
}

/** The shell's part of SL1: listens to the backend and draws the note and the quit dialog. */
export function KeepOpen({ api }: { api: AppLifecycleApi }) {
    const [, setRevision] = useState(0);
    const model = useMemo(() => new KeepOpenModel(api, () => setRevision(n => n + 1)), [api]);
    useEffect(() => api.onAppLifecycle?.({ staysOpen: () => model.staysOpen(), quitAsked: () => model.quitAsked() }), [api, model]);
    return <>
        <StaysOpenNote show={model.note} onDismiss={() => model.dismissNote()}/>
        {model.quit.open && <QuitDialog state={model.quit} onKeep={() => model.keepPlaying()} onStop={() => void model.stopAndQuit()}/>}
    </>;
}
