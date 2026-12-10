import { useId } from 'react';
import { checkTexts } from '../components/checks/checkFacts';
import { DraftManifestCheck } from '../components/checks/DraftManifestCheck';
import { mockMode } from '../features';
import '../components/checks/checks.css';
// "How checks work" (docs/design/hub-redesign.md 4.1 to 4.4): each check in plain words,
// what it shows and what it does not. Every fixed string lives in `checkTexts.how`.

export interface HowChecksScreenProps {
    /** Returns to the page that opened this one. */
    onBack: () => void;
}

export function HowChecksScreen({ onBack }: HowChecksScreenProps) {
    const id = useId();
    const how = checkTexts.how;
    const section = (key: string, title: string, body: readonly string[]) => <section className="how-section" aria-labelledby={`${id}-${key}`}>
        <h2 id={`${id}-${key}`}>{title}</h2>
        {body.map((text, index) => <p key={index}>{text}</p>)}
    </section>;
    return <article className="how-checks" aria-labelledby={`${id}-title`}>
        <button type="button" className="checks-how how-back" onClick={onBack}>{how.back}</button>
        <h1 id={`${id}-title`}>{how.title}</h1>
        <p className="how-intro">{how.intro}</p>
        <section className="how-section" aria-labelledby={`${id}-checks`}>
            <h2 id={`${id}-checks`}>{how.checksTitle}</h2>
            <ul className="how-list">{how.checks.map(check => <li key={check.name} className="how-check">
                <h3>{check.name}</h3>
                <dl>
                    <div><dt>{how.whatShows}</dt><dd>{check.shows}</dd></div>
                    <div><dt>{how.whatNot}</dt><dd>{check.not}</dd></div>
                </dl>
            </li>)}</ul>
        </section>
        {section('verdict', how.verdictTitle, how.verdict)}
        {section('version', how.versionTitle, [how.version])}
        {section('blocklist', how.blocklistTitle, how.blocklist)}
        {section('not-run', how.notRunTitle, [how.notRun])}
        {!mockMode && <DraftManifestCheck/>}
    </article>;
}

export default HowChecksScreen;
