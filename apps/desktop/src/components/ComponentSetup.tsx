import { useEffect, useRef, useState } from 'react';
import type { Component, ComponentDiagnosis, ComponentGuide, ComponentScan, FoundComponentFile, LauncherApi } from '../api/types';
import { ComponentWatch, componentError, componentStatus, fileName, importDropped, shortName, sourceLabels, sourceNames, type WatchStatus } from '../api/components';
import './setup.css';
// "What you need" for the manual prerequisites: a Get button that opens the official page,
// automatic pickup from the download folders, window drops, plain guidance and wrong-file
// explanations. Every accepted file matched a recorded pin in the CLI.

interface ComponentUpdate { cached: boolean; satisfiedInPlace: boolean; }
const merge = (component: Component, update: ComponentUpdate | undefined): Component => update
    ? { ...component, cached: update.cached, satisfiedInPlace: update.satisfiedInPlace, verified: update.cached || update.satisfiedInPlace }
    : component;
const updateOf = (component: Component): ComponentUpdate => ({ cached: component.cached ?? (component.verified && !component.satisfiedInPlace), satisfiedInPlace: !!component.satisfiedInPlace });
function satisfiedMessage(component: Component, found: FoundComponentFile | undefined): string {
    const name = shortName(component);
    if (component.satisfiedInPlace) return `${name} is already installed in your Skyrim folder.`;
    return found ? `${name} found in ${sourceLabels[found.source]} and checked.` : `${name} file checked.`;
}

export type ComponentSetup = ReturnType<typeof useComponentSetup>;
/**
 * State for the prerequisites on one package screen. While `enabled` and something is missing it
 * watches the download folders (every 3 s, up to 15 minutes) and listens for window drops.
 * `resetKey` changes when the package reloads, which replaces local results with the CLI's.
 */
export function useComponentSetup({ api, components, enabled, resetKey }: { api: LauncherApi; components: Component[]; enabled: boolean; resetKey: string }) {
    const [key, setKey] = useState(resetKey);
    const [updates, setUpdates] = useState<Record<string, ComponentUpdate>>({});
    const [found, setFound] = useState<Record<string, FoundComponentFile>>({});
    const [diagnoses, setDiagnoses] = useState<ComponentDiagnosis[]>([]);
    const [searched, setSearched] = useState<ComponentScan['searched']>([]);
    const [watch, setWatch] = useState<WatchStatus>('idle');
    const [watchError, setWatchError] = useState('');
    const [round, setRound] = useState(0);
    const [announcement, setAnnouncement] = useState('');
    const [opened, setOpened] = useState<Record<string, boolean>>({});
    const [pageErrors, setPageErrors] = useState<Record<string, string>>({});
    const [hover, setHover] = useState(false);
    const [dropErrors, setDropErrors] = useState<{ path: string; message: string }[]>([]);
    const [checking, setChecking] = useState(false);
    const [manualPath, setManualPath] = useState('');
    const [manualError, setManualError] = useState('');
    const [manualArchiveMatch, setManualArchiveMatch] = useState<string | null>(null);
    const archiveView = useRef(0);
    useEffect(() => {
        setManualArchiveMatch(null);
        return () => { archiveView.current++; };
    }, [enabled, resetKey]);
    if (key !== resetKey) {
        setKey(resetKey);
        setUpdates({});
        setDiagnoses([]);
    }
    const merged = components.map(c => merge(c, updates[c.id]));
    const missing = merged.filter(c => !c.verified);
    const active = enabled && missing.length > 0;
    const latest = useRef({ merged, found });
    latest.current = { merged, found };
    const mounted = useRef(true);
    useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);

    const applyScan = (scan: ComponentScan): string[] => {
        const before = latest.current;
        const notes: string[] = [];
        for (const result of scan.components) {
            const previous = before.merged.find(c => c.id === result.id);
            if (previous && !previous.verified && (result.cached || result.satisfiedInPlace))
                notes.push(satisfiedMessage({ ...previous, satisfiedInPlace: result.satisfiedInPlace }, result.found ?? before.found[result.id]));
        }
        setUpdates(prev => ({ ...prev, ...Object.fromEntries(scan.components.map(c => [c.id, { cached: c.cached, satisfiedInPlace: c.satisfiedInPlace }])) }));
        setFound(prev => ({ ...prev, ...Object.fromEntries(scan.components.flatMap(c => c.found ? [[c.id, c.found]] : [])) }));
        setDiagnoses(scan.diagnoses);
        setSearched(scan.searched);
        return notes;
    };
    const applyComponent = (component: Component) => setUpdates(prev => ({ ...prev, [component.id]: updateOf(component) }));
    const announce = (notes: string[]) => { if (notes.length) setAnnouncement(notes.join(' ')); };
    const applyRef = useRef(applyScan);
    applyRef.current = applyScan;

    useEffect(() => {
        if (!active) {
            setWatch('idle');
            return;
        }
        const watcher = new ComponentWatch({
            scan: () => api.scanComponents({ import: true }),
            onScan: scan => { setWatchError(''); announce(applyRef.current(scan)); },
            onError: error => setWatchError(componentError(error).message),
            onEnd: reason => {
                setWatch(reason === 'satisfied' ? 'idle' : reason);
                if (reason === 'timeout') setAnnouncement('Stopped looking after 15 minutes. Press Check again when the download is done.');
            },
        });
        setWatch('watching');
        watcher.start();
        return () => watcher.stop();
    }, [api, active, round]);

    const handleDrop = async (paths: string[]) => {
        setChecking(true);
        setDropErrors([]);
        const outcomes = await importDropped(api, paths);
        if (!mounted.current) return;
        const notes: string[] = [];
        for (const outcome of outcomes) {
            if (outcome.component) {
                applyComponent(outcome.component);
                notes.push(`${shortName(outcome.component)} file checked.`);
            }
            if (outcome.scan) {
                const picked = applyScan(outcome.scan);
                notes.push(...(picked.length ? picked : [`No matching files in ${fileName(outcome.path)}.`]));
            }
        }
        const errors = outcomes.flatMap(o => o.error ? [{ path: o.path, message: o.error.message }] : []);
        setDropErrors(errors);
        announce([...notes, ...errors.map(e => `${fileName(e.path)}: ${e.message}`)]);
        setChecking(false);
    };
    const dropRef = useRef(handleDrop);
    dropRef.current = handleDrop;
    useEffect(() => {
        if (!enabled) return;
        let live = true;
        let stop: (() => void) | undefined;
        api.onFileDrop({
            hover: over => { if (live) setHover(over); },
            drop: paths => { if (live) void dropRef.current(paths); },
        }).then(unlisten => { if (live) stop = unlisten; else unlisten(); }, () => { /* Drops unavailable; the manual box remains. */ });
        return () => { live = false; stop?.(); setHover(false); };
    }, [api, enabled]);

    const get = async (component: Component) => {
        const name = shortName(component);
        setPageErrors(prev => {
            const next = { ...prev };
            delete next[component.id];
            return next;
        });
        try {
            await api.openComponentPage(component.id);
            if (!mounted.current) return;
            setOpened(prev => ({ ...prev, [component.id]: true }));
            setAnnouncement(`The ${name} page is open in your browser.`);
            // The player is downloading now: look again even if an earlier watch ended.
            if (enabled && watch !== 'watching') setRound(n => n + 1);
        }
        catch (error) {
            if (mounted.current) setPageErrors(prev => ({ ...prev, [component.id]: componentError(error).message }));
        }
    };
    const checkManual = async () => {
        const path = manualPath.trim();
        if (!path || checking) return;
        const view = archiveView.current;
        setManualArchiveMatch(null);
        setChecking(true);
        setManualError('');
        try {
            const component = await api.importComponentFile(path);
            if (!mounted.current) return;
            applyComponent(component);
            if (view === archiveView.current && component.verified && component.cached === true && latest.current.merged.some(required => required.id === component.id)) {
                setManualArchiveMatch(component.id);
            }
            setManualPath('');
            setAnnouncement(`${shortName(component)} file checked.`);
        }
        catch (error) {
            if (mounted.current) setManualError(componentError(error).message);
        }
        finally {
            if (mounted.current) setChecking(false);
        }
    };
    return {
        components: merged, missing, found, diagnoses, searched, watch, watchError, enabled, announcement, opened, pageErrors, hover, dropErrors, checking, manualPath, manualError, manualArchiveMatch,
        restart: () => setRound(n => n + 1), get, checkManual, setManualPath,
    };
}

function Guide({ name, guide }: { name: string; guide: ComponentGuide }) {
    return <div className="guide">
        <p>Press <b>Get {name}</b> to open the official Nexus Mods page in your web browser.</p>
        <p className="file-label"><span className="file-label-section">File to download · {guide.section}</span>{guide.fileLabel}</p>
        {guide.steps.length > 0 && <ol className="list">{guide.steps.map(step => <li key={step}>{step}</li>)}</ol>}
        {guide.avoid.length > 0 && <><p className="guide-avoid">Avoid:</p><ul className="list">{guide.avoid.map(item => <li key={item}>{item}</li>)}</ul></>}
    </div>;
}

/** One prerequisite: status line (icon and text), Get button, guide and wrong-file explanations. */
export function ComponentRequirement({ component, found, diagnoses, watch, opened, pageError, disabled, onGet }: {
    component: Component;
    found?: FoundComponentFile;
    diagnoses: ComponentDiagnosis[];
    watch: WatchStatus;
    opened: boolean;
    pageError?: string;
    disabled: boolean;
    onGet: () => void;
}) {
    const status = componentStatus(component, found, component.verified ? undefined : diagnoses[0], watch);
    const name = shortName(component);
    return <div className="req setup-req">
        <span className={`ico ico-${status.tone}`} aria-hidden="true">{status.symbol}</span>
        <div className="req-text">
            <b>{component.title}</b>
            <p className={status.tone === 'ok' ? 'ok-text' : status.tone === 'bad' ? 'error-text' : status.tone === 'warn' ? 'warn-text' : undefined}>{status.text}</p>
            {!component.verified && <>
                {diagnoses.map(d => <p className="error-text wrong-file" key={`${d.path}-${d.code}`}><b>{fileName(d.path)}</b>: {d.message}</p>)}
                {opened && <p className="hint">The page is open in your browser. Keep this window open; nosblox picks up the file when the download finishes.</p>}
                {pageError && <p className="error-text" role="alert">{pageError}</p>}
                {component.presentNote && <p className="warn-text">{component.presentNote}</p>}
                {component.guide ? <Guide name={name} guide={component.guide}/> : component.instructions && <p>{component.instructions}</p>}
            </>}
        </div>
        {!component.verified && <button className="btn accept get-btn" disabled={disabled} onClick={onGet}>Get {name}</button>}
    </div>;
}

/** The prerequisite rows, one per manual component. */
export function ComponentRows({ setup, disabled }: { setup: Pick<ComponentSetup, 'components' | 'found' | 'diagnoses' | 'watch' | 'opened' | 'pageErrors' | 'get'>; disabled: boolean }) {
    return <>{setup.components.map(component => <ComponentRequirement key={component.id} component={component} found={setup.found[component.id]}
        diagnoses={setup.diagnoses.filter(d => d.component === component.id)} watch={setup.watch} opened={!!setup.opened[component.id]}
        pageError={setup.pageErrors[component.id]} disabled={disabled} onGet={() => void setup.get(component)}/>)}</>;
}

/** Drop hint, watch status, other files found, where nosblox looks, the manual path box and the live status. */
export function ComponentSetupExtras({ setup }: { setup: Omit<ComponentSetup, 'get' | 'manualArchiveMatch'> }) {
    const missing = setup.missing.length > 0;
    const others = setup.diagnoses.filter(d => d.component === null || !setup.components.some(c => c.id === d.component));
    return <div className="setup-extras">
        {missing && setup.enabled && <div className={`drop-zone${setup.hover ? ' is-over' : ''}`}>
            {setup.hover ? <p><b>Drop the file to check it.</b></p> : <p><b>Already downloaded?</b> Drag the .7z or .zip file onto this window. You can also drop a downloads folder.</p>}
        </div>}
        {missing && setup.enabled && <div className="watch-line">
            {setup.watch === 'watching' && <p>Watching your Downloads, Vortex and Mod Organizer 2 download folders. nosblox checks every 3 seconds.</p>}
            {setup.watch === 'timeout' && <p>Stopped looking after 15 minutes.</p>}
            {setup.watch === 'failed' && <p className="error-text">Could not check your download folders. {setup.watchError}</p>}
            {setup.watch !== 'watching' && <button className="small-btn" onClick={setup.restart}>Check again</button>}
        </div>}
        {setup.watch === 'watching' && setup.watchError && <p className="hint">Last check failed: {setup.watchError}</p>}
        {setup.checking && <p className="hint">Checking the file…</p>}
        {setup.dropErrors.length > 0 && <div role="alert">{setup.dropErrors.map(e => <p className="error-text wrong-file" key={e.path}><b>{fileName(e.path)}</b>: {e.message}</p>)}</div>}
        {missing && others.length > 0 && <div className="other-files"><p className="hint">Other files that look related but are not the right ones:</p>{others.map(d => <p className="error-text wrong-file" key={`${d.path}-${d.code}`}><b>{fileName(d.path)}</b>: {d.message}</p>)}</div>}
        {missing && setup.searched.length > 0 && <details className="disclosure"><summary>Where nosblox looks</summary><ul className="list">{setup.searched.map(s => <li key={`${s.source}-${s.path}`}>{sourceNames[s.source]}: <code>{s.path}</code>{s.exists ? '' : ' (not found on this PC)'}</li>)}</ul></details>}
        {missing && <details className="disclosure"><summary>Choose a file manually</summary>
            <p className="hint">Paste the full path of the downloaded file. nosblox checks its size and SHA-256 against the recorded file and works out which one it is.</p>
            {setup.manualError && <p className="error-text" role="alert">{setup.manualError}</p>}
            <label className="field">Downloaded file path<input type="text" value={setup.manualPath} onChange={e => setup.setManualPath(e.target.value)} onKeyDown={e => { if (e.key === 'Enter') void setup.checkManual(); }} placeholder="C:\Users\you\Downloads\file.7z" autoComplete="off" spellCheck={false}/></label>
            <button className="btn" disabled={setup.checking || !setup.manualPath.trim()} onClick={() => void setup.checkManual()}>{setup.checking ? 'Checking…' : 'Check file'}</button>
        </details>}
        <p className="status-line" role="status">{setup.announcement}</p>
    </div>;
}
