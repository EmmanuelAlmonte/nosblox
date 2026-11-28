import { useId, type ReactElement } from 'react';
import { checkTexts, chipFacts, type CheckFact, type CheckKind } from './checkFacts';
import './checks.css';
// The badge set and the "What nosblox checked" panel (docs/design/hub-redesign.md 4.4).
// Each badge names a check; none is drawn as a verdict: no tick, no "all good" colour.
// Every fixed string lives in `checkTexts`; facts come from `deriveCheckFacts`.

const paths: Record<CheckKind | 'missing', ReactElement> = {
    hash: <path d="M5 9h14M5 15h14M10 4L8 20M16 4l-2 16"/>,
    source: <path d="M4 11l8-7 8 7v9H4zM10 20v-5h4v5"/>,
    licence: <path d="M7 3h7l4 4v14H7zM14 3v4h4M10 12h5M10 16h5"/>,
    build: <path d="M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5"/>,
    capabilities: <><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></>,
    approval: <><circle cx="8" cy="12" r="4"/><path d="M12 12h9M18 12v3M21 12v3"/></>,
    blocklist: <><circle cx="12" cy="12" r="9"/><path d="M5.6 5.6l12.8 12.8"/></>,
    review: <><path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/></>,
    revoked: <><circle cx="12" cy="12" r="9"/><path d="M5.6 5.6l12.8 12.8"/></>,
    report: <><path d="M5 3h14v18H5zM9 8h6M9 12h6M9 16h3"/></>,
    provenance: <path d="M4 6h16v12H4zM8 10h8M8 14h4"/>,
    rebuilt: <path d="M4 12a8 8 0 1 0 2-5M4 3v5h5"/>,
    missing: <path d="M6 12h12"/>,
};

/** A decorative stroke icon for one fact; a fact with no data gets a dash. */
export function CheckIcon({ fact }: { fact: Pick<CheckFact, 'kind' | 'tone'> }) {
    return <svg className="checks-icon" aria-hidden="true" focusable="false" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
        {paths[fact.tone === 'missing' ? 'missing' : fact.kind]}
    </svg>;
}

export interface CheckChipsProps {
    facts: readonly CheckFact[];
    /** Show at most this many chips (blocking facts come first). Default: all. */
    limit?: number;
}

/**
 * The compact chip row for tiles and the hero. Each chip carries its description for screen
 * readers and as a hover title; the full text is in the panel, so nothing is hover-only.
 */
export function CheckChips({ facts, limit }: CheckChipsProps) {
    const shown = chipFacts(facts).slice(0, limit ?? undefined);
    if (shown.length === 0) return null;
    return <ul className="checks-chips" aria-label={checkTexts.chipsLabel}>
        {shown.map((fact, index) => <li key={`${fact.kind}-${index}`} className="checks-chip" data-tone={fact.tone} title={fact.description}>
            <CheckIcon fact={fact}/><bdi>{fact.label}</bdi><span className="checks-sr">. {fact.description}</span>
        </li>)}
    </ul>;
}

export interface CheckPanelProps {
    facts: readonly CheckFact[];
    /** Opens the "How checks work" page. */
    onHowChecks: () => void;
    /** Heading level of the panel title. Default 2. */
    headingLevel?: 2 | 3;
}

/** The full "What nosblox checked" panel for the item page and the consent screen. The honesty line appears here once. */
export function CheckPanel({ facts, onHowChecks, headingLevel = 2 }: CheckPanelProps) {
    const id = useId();
    const Heading = headingLevel === 3 ? 'h3' : 'h2';
    return <section className="checks-panel" aria-labelledby={`${id}-title`}>
        <Heading id={`${id}-title`} className="checks-title">{checkTexts.panelTitle}</Heading>
        <ul className="checks-list">
            {facts.map((fact, index) => <li key={`${fact.kind}-${index}`} className="checks-fact" data-tone={fact.tone} data-kind={fact.kind}>
                <CheckIcon fact={fact}/>
                <div className="checks-body">
                    <p className="checks-label"><bdi>{fact.label}</bdi></p>
                    <p className="checks-description"><bdi>{fact.description}</bdi></p>
                    {fact.details.length > 0 && <details className="checks-details">
                        <summary>{checkTexts.detailsSummary}</summary>
                        <dl>{fact.details.map((item, at) => <div key={at}>
                            <dt><bdi>{item.label}</bdi></dt>
                            <dd>{item.code ? <code><bdi>{item.value}</bdi></code> : <bdi>{item.value}</bdi>}</dd>
                        </div>)}</dl>
                    </details>}
                </div>
            </li>)}
        </ul>
        <p className="checks-honesty">{checkTexts.honesty}</p>
        <button type="button" className="checks-how" onClick={onHowChecks}>{checkTexts.howButton}</button>
    </section>;
}
