import { useState } from 'react';
import type { LauncherApi, PaymentMethod, PaymentResult, PreparedTip, Settings, Visibility } from '../api/types';
import { methodNames, routePayment, splitTip, visibilityText } from '../api/policy';
import { Dialog, messageOf, Status, useLoad } from './shared';
import { ExampleCode } from './Cover';

export function TipDialog({ api, packageId, title, onClose, notify, revision }: { api: LauncherApi; packageId: string; title: string; onClose: () => void; notify: (message: string) => void; revision: number }) {
  const [load, retry] = useLoad(async () => ({ recipients: await api.resolveTipRecipients(packageId), settings: await api.getSettings() }), revision);
  const [amount, setAmount] = useState('500'); const [comment, setComment] = useState(''); const [visibility, setVisibility] = useState<Visibility>('public');
  const [chosenMethod, setMethod] = useState<PaymentMethod | null>(null); const [prepared, setPrepared] = useState<PreparedTip | null>(null);
  const [result, setResult] = useState<PaymentResult | null>(null); const [invoice, setInvoice] = useState(0); const [busy, setBusy] = useState(false); const [error, setError] = useState('');
  const data = load.status === 'ready' ? load.data : null;
  const method = chosenMethod ?? data?.settings.defaultMethod ?? 'qr';
  let parts: ReturnType<typeof splitTip> = []; let validation = ''; let routed: PaymentMethod = method;
  try {
    if (!/^\d+$/.test(amount)) throw new Error('Enter a whole amount from 1 to 1,000,000 sats.');
    if (data?.recipients.length) {
      parts = splitTip(Number(amount), data.recipients);
      if (parts.some(p => p.amount === 0)) throw new Error('Increase the amount so each recipient gets at least 1 sat.');
      routed = routePayment(method, Number(amount), data.settings).method;
    }
  } catch (e) { validation = messageOf(e); }
  const review = async () => {
    if (validation) { setError(validation); return; }
    setBusy(true); setError('');
    try { setMethod(routed); setPrepared(await api.prepareTip({ amount: Number(amount), comment, visibility })); }
    catch (e) { setError(messageOf(e)); } finally { setBusy(false); }
  };
  const pay = async () => {
    if (!prepared || busy) return; setBusy(true); setError('');
    try { const response = await api.payTip(method); setResult(response); if (response.kind === 'phone') notify(response.message); }
    catch (e) { setError(messageOf(e)); setPrepared(null); } finally { setBusy(false); }
  };
  return <Dialog title={`Tip ${title}'s creators`} onClose={onClose}>
    <p>Recipients come from the package’s tip split. This is example data. No payment leaves this app.</p>
    <Status state={load} retry={retry} empty={data?.recipients.length === 0} />
    {data && data.recipients.length > 0 && !result && <>
      <div className="recipients">{(prepared?.recipients ?? parts).map(r => <div className="recip" key={r.npub}><div><b>{r.name}</b><span className="hint">{r.role}</span>{prepared && <><span className="mono">{r.npub.slice(0, 12)}…{r.npub.slice(-4)}</span><span className="hint">Provider: {r.providerDomain}</span></>}</div><span className="mono">{r.amount.toLocaleString()} sats</span></div>)}</div>
      {!prepared && <>
        <fieldset><legend>Amount in sats</legend><div className="amounts">{[100, 500, 1000, 5000].map(n => <button key={n} aria-pressed={amount === String(n)} onClick={() => setAmount(String(n))}>{n.toLocaleString()}</button>)}</div><label className="field">Custom amount<input inputMode="numeric" value={amount} onChange={e => setAmount(e.target.value)} aria-invalid={!!validation} aria-describedby="tip-amount-error" /></label><span id="tip-amount-error" className="error-text">{validation}</span></fieldset>
        <label className="field">Comment <span className="hint">Optional · 280 characters</span><textarea value={comment} maxLength={280} rows={2} placeholder={`Thanks for ${title}`} onChange={e => setComment(e.target.value)} /></label>
        <fieldset><legend>Pay with</legend><div className="seg payment-methods">{(Object.keys(methodNames) as PaymentMethod[]).map(m => <button key={m} disabled={!data.settings.enabled[m]} aria-pressed={method === m} onClick={() => setMethod(m)}>{methodNames[m]}<span>{m === 'qr' ? 'Scan with any wallet' : m === 'phone' ? 'Pay on your device' : m === 'nwc' ? 'Windows Hello · example' : 'Wallet handoff · example'}</span></button>)}</div></fieldset>
        {routed !== method && <p className="notice">Your amount rule routes this tip to {methodNames[routed]}. The confirmation will show that method.</p>}
        <fieldset><legend>Visibility</legend><div className="seg">{(['public', 'anonymous', 'private'] as Visibility[]).map(v => <button key={v} aria-pressed={visibility === v} onClick={() => setVisibility(v)}>{v === 'public' ? 'Public zap' : v === 'anonymous' ? 'Anonymous' : 'Private tip'}<span>{v === 'public' ? 'Anyone can see it' : v === 'anonymous' ? 'Throwaway key' : 'No public receipt'}</span></button>)}</div></fieldset>
        <p className="hint">{visibilityText(visibility)}</p>
        <div className="actions"><button className="btn btn-zap-solid" disabled={busy || !!validation || parts.length === 0} onClick={() => void review()}>{busy ? 'Preparing…' : 'Review tip'}</button><button className="btn" onClick={onClose}>Cancel</button></div>
      </>}
      {prepared && <>
        <h3>Confirm this example tip</h3>
        <div className="confirm-box"><div>Total: <b>{prepared.amount.toLocaleString()} sats</b> to {prepared.recipients.length} recipients</div><div>How it is paid: {methodNames[method]}</div><div>Target: {title} · package release</div><div>Comment: {prepared.comment || 'No comment'}</div><div>{prepared.visibilityText}</div>{method === 'nwc' && <div>Local caps: {data.settings.perZapCap.toLocaleString()} per zap · {data.settings.perDayCap.toLocaleString()} per day. A Hello gesture is required.</div>}</div>
        <div className="actions"><button className="btn btn-zap-solid" disabled={busy} onClick={() => void pay()}>{busy ? method === 'nwc' ? 'Waiting for Windows Hello · example…' : 'Preparing example invoices…' : 'Confirm example tip'}</button><button className="btn" disabled={busy} onClick={() => setPrepared(null)}>Back</button></div>
      </>}
    </>}
    {result && <TipResult result={result} invoice={invoice} setInvoice={setInvoice} onClose={onClose} />}
    {error && <p className="error-text" role="alert">{error}</p>}
  </Dialog>;
}
function TipResult({ result, invoice, setInvoice, onClose }: { result: PaymentResult; invoice: number; setInvoice: (n: number) => void; onClose: () => void }) {
  if (result.kind === 'qr') {
    const part = result.invoices[invoice]!;
    return <><h3>Example code, not a real invoice</h3><div className="qr-wrap"><ExampleCode seed={part.exampleCode} /><div><b>{part.recipient} · {part.amount.toLocaleString()} sats</b><p>Invoice {invoice + 1} of {result.invoices.length}</p><p>Each recipient has a separate invoice. These codes cannot be paid.</p></div></div><p className="hint">No payment or receipt was checked. No split payment is claimed.</p><div className="actions">{invoice > 0 && <button className="btn" onClick={() => setInvoice(invoice - 1)}>Previous invoice</button>}{invoice < result.invoices.length - 1 && <button className="btn btn-zap-solid" onClick={() => setInvoice(invoice + 1)}>Next example invoice</button>}<button className="btn" onClick={onClose}>Done</button></div></>;
  }
  return <><div className="toast" role="status">{result.message}</div>{result.kind === 'handoff' && <code>{result.exampleCode}</code>}<button className="btn" onClick={onClose}>Done</button></>;
}
export function PaymentSettingsPreview({ settings }: { settings: Settings }) { return <span className="hint">Default: {methodNames[settings.defaultMethod]} · {settings.rules.length} routing rules</span>; }
