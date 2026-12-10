import { SocialSettings } from '../components/SocialSettings';
import { StoragePanel } from '../components/StorageBreakdown';
import '../components/social.css';
import { features, mockMode } from '../features';
import { ZapHistory } from '../components/ZapHistory';
import { useState } from 'react';
import { SupportActivityPanel } from '../components/SupportActivityPanel';
import { InternetPlaytestPanel } from '../components/JoinTimingReport';
import { onWindows } from '../platform';
import { methodNames } from '../api/policy';
import type { LauncherApi, PaymentMethod, Settings } from '../api/types';
import { messageOf, Status, useLoad, type Notify } from '../components/shared';
import { useDevMode } from '../devMode';
import { themeChoices, themeNames, useTheme } from '../theme/theme';
import { TextScaleSettings } from '../components/TextScaleSettings';
import { AppearanceBackupPanel } from '../components/AppearanceBackupPanel';
import type { AppearanceBackup } from '../theme/appearanceBackup';
import { setTextScale } from '../theme/textScale';
import { safeLaunchActive } from '../theme/safeLaunch';
export function SettingsScreen({ api, revision, saved, notify }: {
    api: LauncherApi;
    revision: number;
    saved: () => void;
    notify: Notify;
}) {
    // Profile (hub-redesign.md 6.1): identity, privacy, tips and look; relays under Advanced.
    return <section className="profile"><div className="page-head"><h1 className="display">Profile</h1></div><SocialSettings api={api} revision={revision} saved={saved}/>{!safeLaunchActive() && <ThemeSettings/>}{!mockMode && <StoragePanel/>}<DeveloperSettings/><SupportActivityPanel/>
        {!mockMode && <InternetPlaytestPanel read={onWindows() && api.recentInternetJoinTimings ? () => api.recentInternetJoinTimings!() : undefined}/>}
        {mockMode && <MockSettingsScreen api={api} revision={revision} saved={saved} notify={notify}/>}{features.zapTips && <ZapHistory api={api} revision={revision}/>}</section>;
}
/** Light, dark or the Windows setting, kept on this device only. */
export function ThemeSettings() {
    const [choice, setChoice] = useTheme();
    const [error, setError] = useState('');
    const [scaleRevision, setScaleRevision] = useState(0);
    const restoreAppearance = async (backup: AppearanceBackup) => {
        const scaleSaved = await setTextScale(backup.textScale);
        const themeSaved = setChoice(backup.theme);
        setError('');
        setScaleRevision(n => n + 1);
        return scaleSaved && themeSaved;
    };
    return <><div className="panel settings-theme"><h2>Look</h2><fieldset className="theme-choice"><legend className="visually-hidden">Theme</legend>{themeChoices.map(value => <label className="check" key={value}><input type="radio" name="theme" value={value} checked={choice === value} onChange={() => setError(setChoice(value) ? '' : 'This device could not save the setting. It lasts until nosblox closes.')}/>{themeNames[value]}</label>)}</fieldset><p className="hint">Only this device.</p>{error && <p className="error-text" role="alert">{error}</p>}</div>{!mockMode && <><TextScaleSettings key={scaleRevision}/><AppearanceBackupPanel theme={choice} apply={restoreAppearance}/></>}</>;
}
/** Per-device switch for test-only controls. Off by default. */
export function DeveloperSettings() {
    const [on, setOn] = useDevMode();
    const [error, setError] = useState('');
    return <div className="panel settings-developer"><h2>Developer mode</h2><label className="check"><input type="checkbox" checked={on} onChange={e => setError(setOn(e.target.checked) ? '' : 'This device could not save the setting. It lasts until nosblox closes.')}/>Show test controls</label><p className="hint">Off by default. Adds Test on this PC (2 windows) to the BO2Rust page. Only this device.</p>{error && <p className="error-text" role="alert">{error}</p>}</div>;
}
function MockSettingsScreen({ api, revision, saved, notify }: Parameters<typeof SettingsScreen>[0]) {
    const [load, retry] = useLoad(async () => ({ settings: await api.getSettings(), catalog: await api.listCatalog() }), revision);
    return <section><Status state={load} retry={retry} empty={load.status === 'ready' && load.data.catalog.length === 0}/>{load.status === 'ready' && load.data.catalog.length > 0 && <SettingsForm key={`${revision}`} api={api} initial={load.data.settings} saved={saved} notify={notify}/>}</section>;
}
function SettingsForm({ api, initial, saved, notify }: {
    api: LauncherApi;
    initial: Settings;
    saved: () => void;
    notify: Notify;
}) {
    const [settings, set] = useState(initial);
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    function change<K extends keyof Settings>(key: K, value: Settings[K]) { set(previous => ({ ...previous, [key]: value })); }
    const save = async () => {
        setBusy(true);
        setError('');
        try {
            set(await api.saveSettings(settings));
            saved();
            notify('Settings saved.');
        }
        catch (e) {
            setError(messageOf(e));
        }
        finally {
            setBusy(false);
        }
    };
    return <div className="settings-stack">
    <div className="panel"><h2>Payment methods</h2><p>Choose how to pay tips and set your default.</p><div className="method-table">{(Object.keys(methodNames) as PaymentMethod[]).map(method => <div className="settings-row" key={method}><label className="check"><input type="checkbox" checked={settings.enabled[method]} onChange={e => change('enabled', { ...settings.enabled, [method]: e.target.checked })}/>{methodNames[method]}</label><label className="check"><input type="radio" name="default-method" aria-label={`Default ${methodNames[method]}`} checked={settings.defaultMethod === method} disabled={!settings.enabled[method]} onChange={() => change('defaultMethod', method)}/>Default</label></div>)}</div>
      <h3>Amount routing rules</h3><p className="hint">Send larger tips to your phone or ask for Windows Hello.</p>
      {settings.rules.length === 0 && <p className="hint">No routing rules yet.</p>}
      {settings.rules.map((rule, index) => <div className="rule" key={rule.id}><label>Over <input aria-label={`Rule ${index + 1} threshold in sats`} type="number" min="0" max="1000000" value={Number.isNaN(rule.over) ? '' : rule.over} onChange={e => change('rules', settings.rules.map(r => r.id === rule.id ? { ...r, over: e.target.value === '' ? NaN : Number(e.target.value) } : r))}/> sats</label><select aria-label={`Rule ${index + 1} action`} value={rule.action} onChange={e => change('rules', settings.rules.map(r => r.id === rule.id ? { ...r, action: e.target.value as 'device' | 'hello' } : r))}><option value="device">Send to my phone</option><option value="hello">Require Windows Hello</option></select><button className="small-btn" onClick={() => change('rules', settings.rules.filter(r => r.id !== rule.id))}>Remove</button></div>)}
      <button className="btn" onClick={() => change('rules', [...settings.rules, { id: `example-rule-${Date.now()}`, over: 5000, action: 'device' }])}>Add amount rule</button>
    </div>
    <div className="two"><div className="panel"><h2>Tip wallet (NWC)</h2><p className="badge b-ok">{settings.nwcConnected ? 'Sub-wallet connected' : 'Disconnected'}</p><p>A dedicated sub-wallet with a small balance is recommended.</p><div className="two compact"><label className="field">Per-zap cap, sats<input type="number" min="1" max="1000000" value={Number.isNaN(settings.perZapCap) ? '' : settings.perZapCap} onChange={e => change('perZapCap', e.target.value === '' ? NaN : Number(e.target.value))}/></label><label className="field">Per-day cap, sats<input type="number" min="1" max="1000000" value={Number.isNaN(settings.perDayCap) ? '' : settings.perDayCap} onChange={e => change('perDayCap', e.target.value === '' ? NaN : Number(e.target.value))}/></label></div><label className="check"><input type="checkbox" checked={settings.allowance} onChange={e => change('allowance', e.target.checked)}/>Optional small allowance</label><p className="hint">Off by default. Windows Hello is required for payments.</p><button className="btn" onClick={() => { change('nwcConnected', !settings.nwcConnected); notify(settings.nwcConnected ? 'Wallet disconnected. Save to apply. Revoke the connection in your wallet.' : 'Sub-wallet selected. Save to apply.', 'info'); }}>{settings.nwcConnected ? 'Disconnect wallet' : 'Connect sub-wallet'}</button></div>
    <div className="panel"><h2>Identity</h2><label className="check"><input type="radio" name="identity" checked={settings.identity === 'remote'} onChange={() => change('identity', 'remote')}/>Remote signer (NIP-46)</label><p className="hint">Approve signing requests on your phone.</p><label className="check"><input type="radio" name="identity" checked={settings.identity === 'vault'} onChange={() => change('identity', 'vault')}/>Key held in the vault</label><p className="hint">Approve signing requests with Windows Hello.</p><button className="btn" onClick={() => notify('Identity setup preview.', 'info')}>Preview identity setup</button></div></div>
    <div className="two"><div className="panel"><h2>Friends list visibility</h2><label className="check"><input type="radio" name="friends-visibility" checked={settings.friendsVisibility === 'private'} onChange={() => change('friendsVisibility', 'private')}/>Private · default</label><label className="check"><input type="radio" name="friends-visibility" checked={settings.friendsVisibility === 'published'} onChange={() => change('friendsVisibility', 'published')}/>Published</label><p className="hint">Private: only you see your friends list. Published: your friends list is public on Nostr.</p></div><div className="panel"><h2>Trust policy</h2><label className="check"><input type="radio" name="trust-policy" checked={settings.trustPolicy === 'approve-version'} onChange={() => change('trustPolicy', 'approve-version')}/>Unverified native code needs approval for each version</label><label className="check"><input type="radio" name="trust-policy" checked={settings.trustPolicy === 'reviewed-only'} onChange={() => change('trustPolicy', 'reviewed-only')}/>Reviewed only</label><p className="hint">Approval applies to each release version.</p></div></div>
    <div className="panel"><h2>Relays</h2><p>Choose the relays for your account.</p>{settings.relays.map((relay, i) => <label className="field" key={i}>Relay {i + 1}<input value={relay} onChange={e => change('relays', settings.relays.map((value, index) => index === i ? e.target.value : value))}/></label>)}</div>
    {error && <p className="error-text" role="alert">{error}</p>}<div className="actions settings-save"><button className="btn btn-play" disabled={busy} onClick={() => void save()}>{busy ? 'Saving…' : 'Save settings'}</button><span className="hint">Resets when the window reloads.</span></div>
  </div>;
}
