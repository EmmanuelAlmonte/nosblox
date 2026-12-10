import { useState } from 'react';
import { formatStorage, getStorageBreakdown, storageLabels, type StorageBreakdown } from '../api/storage';
import { useLoad, Status } from './shared';

export function StorageRows({ usage }: { usage: StorageBreakdown }) {
    return <dl aria-live="polite">{(Object.keys(storageLabels) as (keyof StorageBreakdown)[]).map(category =>
        <div className="settings-row" key={category}>
            <dt>{storageLabels[category]}</dt>
            <dd>{usage[category].partial ? 'At least ' : ''}{formatStorage(usage[category].bytes, usage[category].partial)}</dd>
        </div>
    )}</dl>;
}

function StorageResult() {
    const [state, refresh] = useLoad(getStorageBreakdown, 'storage');
    return <>
        <Status state={state} retry={refresh}/>
        {state.status === 'ready' && <>
            <StorageRows usage={state.data}/>
            {Object.values(state.data).some(usage => usage.partial) &&
                <p className="hint">Some files couldn’t be counted.</p>}
            <button className="btn" onClick={refresh}>Refresh storage</button>
        </>}
    </>;
}

export function StoragePanel() {
    const [started, setStarted] = useState(false);
    return <section className="panel">
        <h2>Storage breakdown</h2>
        <p>See the file sizes of builds, cached archives, and logs in the local NosBlox data folder. This doesn’t scan installed games or delete files.</p>
        {started ? <StorageResult/> : <button className="btn" onClick={() => setStarted(true)}>Check storage</button>}
    </section>;
}
