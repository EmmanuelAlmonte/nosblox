// Capability reports, diffs and evidence in the window (docs/design/verification-and-tips.md
// 2.3, 2.4, 2.5, 2.7; acceptance VA10 UI parts and VA17 for the desktop strings). Fixtures are
// report JSON written here in the shape the CLI sends; no file is read and nothing is analysed.
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { consentShown, evidenceTrust, fixedStrings, readDiff, readEvidence, readReport, reportTexts, reportViews, unavailableFiles } from '../src/api/reports';
import { EvidenceList, ReportBlock, ReportList, planViews } from '../src/components/CapabilityReports';
import { ConsentScreen } from '../src/components/setup/ConsentScreen';
import { consentView } from '../src/components/setup/consent';
import { consentTexts } from '../src/components/setup/setupTexts';
import { PortConsent, type PortView } from '../src/components/PortSetup';
import { MockApi } from '../src/api/mock';
import { TauriApi } from '../src/api/tauri';
import { PORT_ID, emptyPortStatus, examplePortFolders } from '../src/api/ports';
import type { InstallPlan, PortStatus } from '../src/api/types';
import screen from '../src/screens/PackageScreen.tsx?raw';
import consentSource from '../src/components/setup/ConsentScreen.tsx?raw';

const approvalsDigest = '9'.repeat(64);

const sha = (pair: string) => pair.repeat(32);
const A = sha('a1'); const B = sha('b2'); const C = sha('c3');
const report = (sha256: string, over: Record<string, unknown> = {}) => ({ schema_version: 1, analyzer: 2, sha256, size: 4096, format: 'pe', analysis: 'full', reason: null,
    pe: { machine: 'x64', kind: 'dll', imported_dlls: 2, imported_functions: 9 }, capabilities: [], notes: [], members: null, ...over });
const network = { id: 'network', count: 9, evidence: ['winhttp.dll!WinHttpOpen', 'ws2_32.dll!connect'] };
const diff = (over: Record<string, unknown> = {}) => ({ baseline_sha256: sha('0f'), reason: null, added: [], removed: [], notes_added: [], notes_removed: [], ...over });
const file = (sha256: string, name = 'Data/SKSE/Plugins/SkyCraft.dll') => ({ name, sha256 });
const one = (value: unknown, diffs: unknown = {}, unavailable?: unknown) => reportViews([file(A)], { [A]: value }, diffs, unavailable)[0]!;
// The synthetic files VA10 names, as their reports.
const machO = report(A, { format: 'macho', pe: null, notes: ['no-imports'], macho: { fat: false, slices: [{ machine: 'arm64', kind: 'exe', linked_libraries: 0, imported_symbols: 0 }] } });
const elf = report(A, { format: 'elf', analysis: 'none', reason: 'format-not-analysed', pe: null });
const importFreePe = report(A, { notes: ['no-imports'] });
const truncatedPe = report(A, { analysis: 'partial', reason: 'malformed', capabilities: [network] });
const RLO = String.fromCodePoint(0x202E);
const ESC = String.fromCodePoint(0x1B);

describe('report states: one fixed sentence or a capability list for every file', () => {
    it('lists capabilities with counts and notes for a full report', () => {
        const view = one(report(A, { capabilities: [network, { id: 'process-start', count: 2, evidence: ['kernel32.dll!CreateProcessW'] }], notes: ['loads-libraries-at-runtime'] }));
        expect(view).toMatchObject({ state: 'full', lead: 'This file can:', sentence: '', needsDownload: false });
        expect(view.capabilities.map(c => [c.text, c.count])).toEqual([['use the network', 9], ['start other programs', 2]]);
        expect(view.notes).toEqual(['loads libraries while running, so the import list is not the whole picture']);
    });
    it('says none of the listed capabilities were found, never that the file is harmless', () => {
        const view = one(importFreePe);
        expect(view).toMatchObject({ state: 'full-none', lead: '', capabilities: [] });
        expect(view.sentence).toBe('None of the listed capabilities found in what nosblox read. This is not a safety result.');
        expect(view.notes).toEqual(['lists no imports, which does not show what it can do']);
    });
    it('keeps the list and adds the incomplete sentence for a partial report', () => {
        const view = one(truncatedPe);
        expect(view).toMatchObject({ state: 'partial', lead: 'This file can:' });
        expect(view.sentence).toBe('Only part of this file could be read (its layout is damaged or unexpected). The list may be incomplete.');
        // A partial report with no capability has no "can" lead at all.
        const bare = one(report(A, { analysis: 'partial', reason: 'bounds', notes: ['members-skipped'] }));
        expect(bare).toMatchObject({ state: 'partial', lead: '', capabilities: [] });
        expect(bare.sentence).toBe('Only part of this file could be read (it is over a nosblox limit). The list may be incomplete.');
    });
    it('never draws a file it could not read as an empty capability list', () => {
        const view = one(elf);
        expect(view).toMatchObject({ state: 'none', lead: '', capabilities: [], notes: [] });
        expect(view.sentence).toBe('nosblox cannot read this kind of file yet (Linux program). No capability list.');
        expect(one(report(A, { format: 'elf', analysis: 'none', reason: 'format-not-analysed' })).sentence).toContain('(Linux program)');
        expect(one(report(A, { format: 'unknown', analysis: 'none', reason: 'empty' })).sentence).toBe('nosblox could not read this file (it is empty). No capability list.');
        expect(one(report(A, { format: 'zip', analysis: 'none', reason: 'bounds' })).sentence).toBe('nosblox could not read this file (it is over a nosblox limit). No capability list.');
        // A stray list on an unread file is not shown either.
        expect(one(report(A, { analysis: 'none', reason: 'malformed', capabilities: [network], notes: ['no-imports'] }))).toMatchObject({ capabilities: [], notes: [], lead: '' });
    });
    it('shows a too-large file on either side of the contract', () => {
        expect(one(report(A, { format: 'unknown', analysis: 'none', reason: 'too-large' })).sentence).toBe('nosblox could not read this file (it is too large). No capability list.');
        expect(reportViews([file(A)], {}, {}, [{ name: 'x', sha256: A, reason: 'too-large' }])[0]!.sentence).toBe('No capability report: the file is too large to read.');
    });
    it.each([
        ['archive-not-cached', 'No capability report: the archive is not downloaded yet.', true],
        ['runtime-not-built', 'No capability report: the port is not built yet.', false],
        ['file-missing', 'No capability report: the file is not there.', false],
        ['hash-mismatch', 'No capability report: the file does not match its recorded hash.', false],
        ['unreadable', 'No capability report: the file could not be read.', false],
        ['some-future-reason', 'No capability report: it is not available.', false],
    ])('gives the no-report sentence for %s', (reason, sentence, needsDownload) => {
        const view = reportViews([file(A)], {}, {}, [{ name: 'other', sha256: A, reason }])[0]!;
        expect(view).toMatchObject({ state: 'missing', sentence, needsDownload, capabilities: [], diff: [] });
    });
    it('finds the reason by name when the entry has no hash, and says "not available" with no entry', () => {
        expect(reportViews([file(A, 'release/t6-client')], {}, {}, [{ name: 'release/t6-client', sha256: null, reason: 'runtime-not-built' }])[0]!.sentence).toContain('the port is not built yet');
        expect(reportViews([file(A)], undefined, undefined, undefined)[0]!.sentence).toBe('No capability report: it is not available.');
        // With neither a report nor a reason, a pending download is the likely cause; a report that was sent but cannot be read is not.
        expect(reportViews([file(A)], {}, {})[0]!.needsDownload).toBe(true);
        expect(one('not a report').needsDownload).toBe(false);
        expect(reportViews([file(A)], 'text', 7, { length: 1 })[0]!.state).toBe('missing');
    });
    it('treats a malformed report as not available, never as a list', () => {
        const bad: unknown[] = [null, 'full', [], report(B), report(A, { analysis: 'ok' }), report(A, { analysis: undefined }), report(A, { capabilities: 'none' }), report(A, { capabilities: [{ id: 'network' }] }),
            report(A, { capabilities: [{ ...network, count: -1 }] }), report(A, { capabilities: [{ ...network, count: 1.5 }] }), report(A, { capabilities: [{ ...network, evidence: Array.from({ length: 9 }, () => 'x') }] }),
            report(A, { capabilities: [{ ...network, evidence: [7] }] }), report(A, { notes: [7] }), report(A, { notes: null }), report(A, { format: 7 }), report(A, { reason: 7 }),
            report(A, { capabilities: Array.from({ length: 65 }, () => network) })];
        for (const value of bad) {
            expect(readReport(value, A), JSON.stringify(value)?.slice(0, 80)).toBeNull();
            expect(one(value)).toMatchObject({ state: 'missing', sentence: 'No capability report: it is not available.', capabilities: [] });
        }
        // Control: the same report without its defect is read.
        expect(one(report(A, { capabilities: [network] })).state).toBe('full');
    });
    it('gives no view to a file whose hash is not 64 lower-case hex, or to a prototype key', () => {
        expect(reportViews([file('abc'), file(A.toUpperCase()), file('__proto__'), file('constructor')], {}, {})).toEqual([]);
        expect(reportViews([file(A)], Object.create({ [A]: report(A, { capabilities: [network] }) }), {})[0]!.state).toBe('missing');
    });
    it('never drops a capability or note this build does not know', () => {
        const view = one(report(A, { capabilities: [{ id: `future-capability${RLO}`, count: 1, evidence: [] }], notes: ['future-note', 'x'.repeat(200)] }));
        expect(view.capabilities.map(c => c.text)).toEqual(['future-capability\\u{202E}']);
        expect(view.notes).toEqual(['future-note', `${'x'.repeat(64)}…`]);
        expect(view.state).toBe('full');
    });
    it('has a test for every fixed capability, note, reason and format text', () => {
        for (const [id, text] of Object.entries(reportTexts.capabilities)) expect(one(report(A, { capabilities: [{ id, count: 1, evidence: [] }] })).capabilities[0]!.text).toBe(text);
        for (const [id, text] of Object.entries(reportTexts.notes)) expect(one(report(A, { notes: [id] })).notes).toEqual([text]);
        for (const [id, text] of Object.entries(reportTexts.reasons)) expect(one(report(A, { analysis: 'partial', reason: id })).sentence).toContain(`(${text})`);
        for (const [id, text] of Object.entries(reportTexts.formats)) expect(one(report(A, { format: id, analysis: 'none', reason: 'format-not-analysed' })).sentence).toContain(`(${text})`);
        expect(Object.keys(reportTexts.capabilities)).toEqual(['network', 'process-start', 'process-injection', 'keychain-read', 'credential-store', 'service-control', 'registry-write', 'dynamic-code', 'native-library']);
        expect(reportTexts.capabilities['keychain-read']).toBe('read saved passwords and keys from the macOS keychain');
        expect(Object.keys(reportTexts.notes)).toHaveLength(15);
        expect(one(report(A, { analysis: 'partial', reason: 'new-reason' })).sentence).toContain('(new-reason)');
        expect(one(report(A, { analysis: 'partial', reason: null })).sentence).toContain('(another reason)');
    });
});

describe('diff against the version approved before', () => {
    const fullReport = report(A, { capabilities: [network] });
    const lines = (value: unknown) => one(fullReport, { [A]: value }).diff;
    it('says what the file can now do', () => {
        expect(lines(diff({ added: ['process-injection'] }))).toEqual(["Compared with the version you approved before, this file can now: read or change another program's memory."]);
        expect(lines(diff({ added: ['network', 'process-start'] }))[0]).toContain('can now: use the network, start other programs.');
    });
    it('says nothing listed was added without calling it a result', () => {
        expect(lines(diff())).toEqual(['No listed capability was added since the version you approved before. This is not a safety result.']);
    });
    it('keeps "added" for a version it could not fully read and says the comparison may be incomplete', () => {
        expect(lines(diff({ reason: 'not-fully-analysed', added: ['network'] }))).toEqual(['Compared with the version you approved before, this file can now: use the network.', 'nosblox could not read all of one version. This comparison may be incomplete.']);
        expect(lines(diff({ reason: 'not-fully-analysed' }))).toEqual(['nosblox could not read all of one version. This comparison may be incomplete.']);
    });
    it.each(['not-analysed', 'analyzer-changed', 'baseline-report-missing', 'lineage-unreadable', 'a-future-reason'])('says it could not compare for %s, whatever the lists hold', reason => {
        expect(lines(diff({ reason, baseline_sha256: null, added: ['network'], notes_added: ['packer-section'] }))).toEqual(['nosblox could not compare this file with the version you approved before.']);
    });
    it('says there is no earlier version on a first approval, not a list of added capabilities', () => {
        expect(lines(diff({ reason: 'no-baseline', baseline_sha256: null }))).toEqual(['No earlier approved version of this file to compare with.']);
    });
    it('shows new notes, so an update that only packs itself is not silent', () => {
        expect(lines(diff({ notes_added: ['packer-section', 'high-entropy-section'] }))).toEqual([
            'No listed capability was added since the version you approved before. This is not a safety result.',
            'New notes since the version you approved before: has a section name that packers use; has code that looks compressed or encrypted.']);
    });
    it('cannot compare when the diff entry is absent or malformed, and shows no diff for a missing report', () => {
        expect(one(fullReport, {}).diff).toEqual(['nosblox could not compare this file with the version you approved before.']);
        for (const bad of [null, 'none', diff({ reason: 7 }), diff({ added: 'network' }), diff({ notes_added: [7] }), { reason: null }]) {
            expect(readDiff(bad)).toBeNull();
            expect(lines(bad)).toEqual(['nosblox could not compare this file with the version you approved before.']);
        }
        expect(reportViews([file(A)], {}, { [A]: diff({ added: ['network'] }) })[0]!.diff).toEqual([]);
        // The Mac's first approval of a Mach-O output: no list, and "no earlier version".
        expect(one(machO, { [A]: diff({ reason: 'no-baseline', baseline_sha256: null }) }).diff).toEqual(['No earlier approved version of this file to compare with.']);
    });
});

describe('report markup', () => {
    const html = (value: unknown, diffs: unknown = {}) => renderToStaticMarkup(React.createElement(ReportBlock, { view: one(value, diffs) }));
    it('draws the list with counts, the evidence behind a disclosure, the notes and the diff', () => {
        const page = html(report(A, { capabilities: [network], notes: ['delay-imports', 'signature-block-present'] }), { [A]: diff({ added: ['network'] }) });
        expect(page).toContain('<div class="report" data-report="full"><p class="report-lead">This file can:</p>');
        expect(page).toContain('<b><bdi>use the network</bdi></b> (9)');
        expect(page).toContain('<summary>Where nosblox found it (2 of 9)</summary>');
        expect(page).toContain('<li><code><bdi>winhttp.dll!WinHttpOpen</bdi></code></li><li><code><bdi>ws2_32.dll!connect</bdi></code></li>');
        expect(page).toContain('<p class="report-notes">Notes: <span><bdi>loads some imports only when first used</bdi></span><span>; <bdi>has a signature block, which nosblox does not check</bdi></span>.</p>');
        expect(page).toContain('<p class="report-diff">Compared with the version you approved before, this file can now: use the network.</p>');
        expect(page).not.toContain('report-state');
    });
    it('puts the sentence first and the notes after it when no listed capability was found', () => {
        const page = html(report(A, { notes: ['packer-section'] }));
        expect(page.indexOf('None of the listed capabilities found')).toBeLessThan(page.indexOf('Notes:'));
        expect(page).not.toContain('report-caps'); expect(page).not.toContain('report-lead');
    });
    it.each([['a synthetic Mach-O header', machO, 'None of the listed capabilities found in what nosblox read. This is not a safety result.'],
        ['an import-free PE', importFreePe, 'None of the listed capabilities found in what nosblox read. This is not a safety result.'],
        ['a truncated PE', truncatedPe, 'Only part of this file could be read (its layout is damaged or unexpected). The list may be incomplete.']])('%s shows its fixed sentence', (_name, value, sentence) => {
        const page = html(value);
        expect(page).toContain(`<p class="report-state">${sentence}</p>`);
        if (value === machO) expect(page).toContain('lists no imports, which does not show what it can do');
    });
    it('bounds and escapes names that come from a file: bidi and control characters in a DLL name', () => {
        const dll = `evil${RLO}lld.23_2sw${ESC}[31m!connect`;
        const page = html(report(A, { capabilities: [{ id: 'network', count: 2, evidence: [dll, 'y'.repeat(5000)] }] }));
        expect(page.includes(RLO) || page.includes(ESC), 'raw control characters reach the report').toBe(false);
        expect(page).toContain('<code><bdi>evil\\u{202E}lld.23_2sw\\u{1B}[31m!connect</bdi></code>');
        expect(page).toContain(`<code><bdi>${'y'.repeat(300)}…</bdi></code>`);
        expect(page).not.toContain('y'.repeat(301));
        const named = renderToStaticMarkup(React.createElement(ReportList, { views: reportViews([file(A, `mods/a${RLO}.jar`)], { [A]: importFreePe }, {}) }));
        expect(named).toContain(`<b><bdi>mods/a\\u{202E}.jar</bdi></b><br/>SHA-256 <code>${A}</code>`);
    });
    it('uses no tick, no ok colour and no inline style', () => {
        const page = html(report(A, { capabilities: [network] }), { [A]: diff() }) + html(importFreePe) + html(machO);
        expect(page).not.toMatch(/✓|ico-ok|b-ok|ok-text|\sstyle=/);
    });
});

describe('consent needs every file state on screen', () => {
    const files = [file(A, 'SkyCraft.dll'), file(B, 'skse64_loader.exe')];
    it('is on once each file shows a full report or one of the fixed sentences', () => {
        for (const state of [report(A, { capabilities: [network] }), importFreePe, truncatedPe, machO, undefined])
            expect(consentShown([file(A)], reportViews([file(A)], state === undefined ? {} : { [A]: state }, {})), JSON.stringify(state)?.slice(0, 60)).toBe(true);
        expect(consentShown(files, reportViews(files, { [A]: importFreePe }, {}))).toBe(true);
    });
    it('stays off with none of them: no file, a file without a view, or a view of another file', () => {
        expect(consentShown([], [])).toBe(false);
        expect(consentShown(files, [])).toBe(false);
        expect(consentShown(files, reportViews([files[0]!], { [A]: importFreePe }, {}))).toBe(false);
        expect(consentShown([file('not-a-hash')], reportViews([file('not-a-hash')], {}, {}))).toBe(false);
        expect(consentShown([file(A, 'a.dll')], reportViews([file(A, 'b.dll')], {}, {}))).toBe(false);
        const blank = { ...reportViews([file(A)], { [A]: importFreePe }, {})[0]!, lead: '', sentence: '' };
        expect(consentShown([file(A)], [blank])).toBe(false);
    });
});

describe('consent screen: per-file reports above native consent', () => {
    const digest = sha('d4');
    const native = [{ name: 'Data/SKSE/Plugins/SkyCraft.dll', size: 4036608, sha256: A, source: 'SkyCraft-0.1.2.zip' }, { name: 'skse64_loader.exe', size: 300000, sha256: B, source: 'SKSE' }];
    const base: InstallPlan = { packageId: 'skycraft', adds: ['Data/SKSE/Plugins/SkyCraft.dll'], overwrites: [], externalState: [], firstLaunch: [], missing: [], trustApprovalRequired: true, digest, approvalsDigest, gameRoot: 'C:\\Fixture',
        downloadApprovalRequired: false, downloads: [], nativeApprovals: native };
    const render = (plan: InstallPlan, extra: Partial<Parameters<typeof ConsentScreen>[0]> = {}) => renderToStaticMarkup(React.createElement(ConsentScreen, { plan, mock: false, facts: [], onHowChecks: () => {}, onAgree: () => {}, onGoBack: () => {}, onNotNow: () => {}, ...extra }));
    // Group 1 holds the disabled attribute: the one consent click is off.
    const agree = (html: string) => /<button class="btn btn-play"( disabled="")?>Agree and set up<\/button>/.exec(html);
    it('shows each file to approve with its state sentence, notes and diff, and turns consent on', () => {
        const plan: InstallPlan = { ...base, capabilityReports: { [A]: report(A, { capabilities: [network], notes: ['loads-libraries-at-runtime'] }), [B]: report(B, { notes: ['no-imports'] }) },
            capabilityDiffs: { [A]: diff({ added: ['network'] }), [B]: diff({ reason: 'no-baseline', baseline_sha256: null }) } };
        const html = render(plan);
        expect(html).toContain('<h4>What this code can do</h4>');
        expect(html).toContain('<b><bdi>Data/SKSE/Plugins/SkyCraft.dll</bdi></b><div class="report" data-report="full">');
        // Details keeps the exact file, size, hash and source.
        expect(html).toContain('<h3>Native code to approve</h3>');
        expect(html).toContain(`<b>Data/SKSE/Plugins/SkyCraft.dll</b> · 4,036,608 bytes<br/>SHA-256 <code>${A}</code><br/>From <code>SkyCraft-0.1.2.zip</code>`);
        expect(html).toContain('<b><bdi>use the network</bdi></b> (9)');
        expect(html).toContain('can now: use the network.');
        expect(html).toContain('None of the listed capabilities found in what nosblox read. This is not a safety result.');
        expect(html).toContain('No earlier approved version of this file to compare with.');
        expect(agree(html)![1]).toBeUndefined();
        expect(html).toContain('Approval is consent, not a safety verdict.');
        expect(html).not.toContain(consentTexts.reportsOff);
    });
    it.each([['a full report', report(A, { capabilities: [network] })], ['the partial sentence', truncatedPe], ['the none sentence', elf], ['the no-report sentence', undefined]])('lets consent be given once %s is shown', (_name, value) => {
        const html = render({ ...base, nativeApprovals: [native[0]!], capabilityReports: value ? { [A]: value } : {} });
        expect(html).toContain('class="report"');
        expect(agree(html)![1]).toBeUndefined();
    });
    it('keeps consent off with none of them on screen', () => {
        const pending = render({ ...base, capabilityReports: { [A]: importFreePe, [B]: report(B) } }, { pending: true });
        expect(agree(pending)![1]).toBe(' disabled=""');
        expect(pending).toContain('<p role="status">Reading the files again…</p>');
        expect(pending).not.toContain('class="report"');
        const unbound = render({ ...base, nativeApprovals: [{ ...native[0]!, sha256: 'not-a-hash' }] });
        expect(agree(unbound)![1]).toBe(' disabled=""');
        expect(unbound).toContain(consentTexts.reportsOff);
        expect(unbound).not.toContain('class="report"');
        expect(consentView(base, { mock: false, pending: true }).gate.kind).toBe('pending');
    });
    it('keeps consent off, with the fixed notice, when the plan’s evidence says blocked', () => {
        const reports = { [A]: report(A, { capabilities: [network] }), [B]: report(B) };
        const listed = render({ ...base, capabilityReports: reports, evidence: { level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] } });
        expect(agree(listed)![1]).toBe(' disabled=""');
        expect(listed).toContain(reportTexts.evidence.blockedNotice);
        expect(listed).not.toContain(consentTexts.reportsOff);
        const open = render({ ...base, capabilityReports: reports, evidence: { level: 'unverified', checks: [{ id: 'blocklist', outcome: 'not-listed' }] } });
        expect(agree(open)![1]).toBeUndefined();
        expect(open).not.toContain(reportTexts.evidence.blockedNotice);
    });
    it('offers the download step first when a report is missing because the archive is not on this PC', () => {
        const download = { filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'official release page', sha256: C };
        const plan: InstallPlan = { ...base, downloadApprovalRequired: true, downloads: [download], capabilityUnavailable: native.map(f => ({ name: f.name, sha256: f.sha256, reason: 'archive-not-cached' })) };
        const start = () => {};
        const off = render(plan, { download: { start, busy: false, error: '' } });
        expect(off).toContain('No capability report: the archive is not downloaded yet.');
        expect(off).toContain(reportTexts.downloadFirst);
        // The Download first click is the download consent; it never installs.
        expect(off).toContain('<button class="btn">Download first</button>');
        // Approval stays possible with the fixed sentence on screen; the download step is an offer.
        expect(agree(off)![1]).toBeUndefined();
        expect(render(plan, { download: { start, busy: true, error: '' } })).toContain('<button class="btn" disabled="">Downloading…</button>');
        expect(render({ ...plan, digest: null }, { download: { start, busy: false, error: '' } })).toContain('<button class="btn" disabled="">Download first</button>');
        expect(render(plan, { download: { start, busy: false, error: 'PLAN_CHANGED: the plan changed' } })).toContain('<p class="error-text" role="alert">PLAN_CHANGED: the plan changed</p>');
        // Without the bridge command the notice still says what is missing.
        expect(render(plan)).toContain(reportTexts.downloadFirst); expect(render(plan)).not.toContain('Download first</button>');
    });
    it('offers a download for incomplete approval consent even with zero missing approvals and stored reports', () => {
        const pending = { filename: 'SkyCraft-fixture.zip', size: 123, source_url: 'official release page', sha256: C };
        const plan: InstallPlan = { ...base, nativeApprovals: [], trustApprovalRequired: false, approvalsDigest: null,
            downloadApprovalRequired: true, downloads: [pending], capabilityReports: { [A]: importFreePe, [B]: report(B) } };
        const view = consentView(plan, { mock: false });
        expect(view.gate.kind).toBe('digest');
        expect(view.needsDownload).toBe(true);
        const html = render(plan, { download: { start: () => {}, busy: false, error: '' } });
        expect(html).toContain('<button class="btn">Download first</button>');
        expect(agree(html)![1]).toBe(' disabled=""');
        // A complete empty-set digest enables consent despite uncached display reports.
        const complete = { ...plan, approvalsDigest };
        expect(consentView(complete, { mock: false }).gate.kind).toBe('ready');
        expect(render(complete)).not.toContain(reportTexts.downloadFirst);
        expect(consentView({ ...plan, downloads: [] }, { mock: false }).needsDownload).toBe(false);
    });
    it('offers the download step when the CLI sends neither a report nor a reason and a download is pending', () => {
        const pending = { filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'official release page', sha256: C };
        const html = render({ ...base, downloadApprovalRequired: true, downloads: [pending] }, { download: { start: () => {}, busy: false, error: '' } });
        expect(html.match(/No capability report: it is not available\./g)).toHaveLength(2);
        expect(html).toContain(reportTexts.downloadFirst);
        expect(html).toContain('<button class="btn">Download first</button>');
        // Control: the same files with no download pending get no download step.
        expect(render(base)).not.toContain(reportTexts.downloadFirst);
        // Control: a report that was sent but cannot be read is not a reason to download.
        expect(render({ ...base, downloadApprovalRequired: true, downloads: [pending], capabilityReports: { [A]: 'unreadable', [B]: 7 } })).not.toContain(reportTexts.downloadFirst);
    });
    it('offers no download step when nothing is waiting to be downloaded', () => {
        expect(render({ ...base, capabilityUnavailable: [{ name: 'x', sha256: A, reason: 'archive-not-cached' }] })).not.toContain(reportTexts.downloadFirst);
        const cached = render({ ...base, downloadApprovalRequired: true, downloads: [{ filename: 'other.zip', size: 1, source_url: 'page', sha256: C }], capabilityReports: { [A]: importFreePe, [B]: report(B) } }, { download: { start: () => {}, busy: false, error: '' } });
        expect(cached).not.toContain(reportTexts.downloadFirst);
    });
    it('lists the other files nosblox read, such as a written archive, with its own diff', () => {
        const plan: InstallPlan = { ...base, capabilityReports: { [A]: importFreePe, [B]: report(B), [C]: report(C, { format: 'zip', capabilities: [{ id: 'dynamic-code', count: 3, evidence: ['mods/a.jar > com/x/Y.class > java/net/URLClassLoader'] }] }) },
            capabilityDiffs: { [C]: diff({ added: ['dynamic-code'] }) }, reportFiles: [...native.map(f => ({ name: f.name, sha256: f.sha256 })), { name: 'Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip', sha256: C }] };
        const html = render(plan);
        expect(html).toContain('<h3>Other files in this plan that nosblox read</h3>');
        expect(html).toContain(`<b><bdi>Data/SKSE/Plugins/SkyCraft/SkyCraft-Minecraft.zip</bdi></b><br/>SHA-256 <code>${C}</code>`);
        expect(html).toContain('can now: load more code while running.');
        expect(html).toContain('<code><bdi>mods/a.jar &gt; com/x/Y.class &gt; java/net/URLClassLoader</bdi></code>');
        expect(planViews(plan).map(view => view.sha256)).toEqual([A, B, C]);
        // Files to approve are not repeated in the second list.
        expect(html.match(new RegExp(A, 'g'))).toHaveLength(1);
    });
    it('shows the plan checks as local records', () => {
        const evidence = { level: 'unverified', checks: [{ id: 'hash-pin', outcome: 'not-checked' }, { id: 'capability-report', outcome: 'not-available' }] };
        const html = render({ ...base, evidence });
        expect(html).toContain('<h3>Checks for this plan</h3>');
        expect(html).toContain('What nosblox checked on this PC. These are local records, not a safety result.');
        expect(html).toContain('<dt><bdi>Pinned hash</bdi></dt><dd><bdi>Not compared on this PC yet</bdi></dd>');
        expect(render(base)).not.toContain('Checks for this plan');
    });
    it('reads the files with no report from the plan, skipping entries without a usable hash', () => {
        expect(unavailableFiles([{ name: 'a', sha256: A, reason: 'file-missing' }, { name: 'b', sha256: null, reason: 'runtime-not-built' }, { name: 7, sha256: B }, 'x'])).toEqual([{ name: 'a', sha256: A }]);
        expect(unavailableFiles({ length: 3 })).toEqual([]);
    });
});

describe('BO2Rust checklist step 3: reports from port-status', () => {
    const outputs = [{ path: 'release/t6-session', size: 1234567, sha256: A }, { path: 'release/t6-client', size: 7654321, sha256: B }];
    const status = (over: Partial<PortStatus['runtime']> = {}, evidence: unknown = null): PortStatus => ({ ...emptyPortStatus(), content: { gameDir: 'D:\\Games\\Black Ops II', missing: [] },
        runtime: { rev: 'f'.repeat(40), built: true, approved: false, outputs, reports: {}, diffs: {}, ...over }, evidence });
    const render = (view: PortView) => renderToStaticMarkup(React.createElement(PortConsent, { view, phase: null, facts: [], onHowChecks: () => {}, approve: () => {} }));
    const folders = { ...examplePortFolders, source: 'C:\\BO2Rust', gameDir: 'D:\\Games\\Black Ops II' };
    // Group 1 holds the disabled attribute of the one Agree click.
    const approve = (html: string) => /<button class="btn btn-play"( disabled="")?>Agree and approve<\/button>/.exec(html);
    it('shows full Mac output reports, with automatic verification', () => {
        const mac = { [A]: { ...machO, sha256: A }, [B]: { ...machO, sha256: B } };
        const html = render({ status: status({ reports: mac, diffs: { [A]: diff({ reason: 'no-baseline', baseline_sha256: null }), [B]: diff({ reason: 'not-analysed' }) } }), folders });
        expect(html.match(/None of the listed capabilities found in what nosblox read\./g)).toHaveLength(2);
        expect(html).toContain('No earlier approved version of this file to compare with.');
        expect(html).toContain('nosblox could not compare this file with the version you approved before.');
        expect(html).not.toContain('report-caps');
        expect(approve(html)).toBeNull();
        // The existing lines stay.
        expect(html).toContain(`<b>release/t6-session</b> · 1,234,567 bytes<br/>SHA-256 <code>${A}</code>`);
        expect(html).toContain('Nosblox verifies the output hashes and checks the blocklist.');
    });
    it('shows capability lists, an import-free file and a partly read file from the status only', () => {
        const html = render({ status: status({ reports: { [A]: report(A, { capabilities: [network] }), [B]: report(B, { analysis: 'partial', reason: 'malformed', notes: ['no-imports'] }) } }), folders });
        expect(html).toContain('<b><bdi>use the network</bdi></b> (9)');
        expect(html).toContain('Only part of this file could be read (its layout is damaged or unexpected). The list may be incomplete.');
        expect(approve(html)).toBeNull();
    });
    it('shows a file the host dropped, or an older host that sends no members, as not available', () => {
        const dropped = render({ status: status({ reports: { [A]: importFreePe } }), folders });
        expect(dropped).toContain('No capability report: it is not available.');
        const old = { ...status(), runtime: { rev: 'f'.repeat(40), built: true, approved: false, outputs } } as unknown as PortStatus;
        const html = render({ status: old, folders });
        expect(html.match(/No capability report: it is not available\./g)).toHaveLength(2);
        expect(approve(html)).toBeNull();
        expect(render({ status: status({ unavailable: [{ name: 'release/t6-client', sha256: B, reason: 'hash-mismatch' }] }), folders })).toContain('No capability report: the file does not match its recorded hash.');
    });
    it('reports blocked and unbound outputs without asking for approval', () => {
        const blocked = render({ status: status({}, { level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] }), folders });
        expect(blocked).toContain(reportTexts.evidence.blockedNotice);
        expect(approve(blocked)).toBeNull();
        const unbound = render({ status: status({ outputs: [{ path: 'release/t6-session', size: 1, sha256: 'short' }] }), folders });
        expect(approve(unbound)).toBeNull();
        // The panel displays checks and reports without an approval button.
        const open = render({ status: status({}, { level: 'unverified', checks: [] }), folders });
        expect(approve(open)).toBeNull();
    });
    it('previews example reports in the mock, and its prepare result carries none', async () => {
        const api = new MockApi(0);
        api.setPortScenario('approval');
        const view = { status: await api.getPortStatus(PORT_ID), folders: await api.getPortFolders(PORT_ID) };
        const html = render(view);
        expect(html).toContain('<b><bdi>use the network</bdi></b> (6)');
        expect(html).toContain('None of the listed capabilities found in what nosblox read. This is not a safety result.');
        expect(readEvidence(view.status.evidence)).toMatchObject({ level: 'unverified' });
        expect(emptyPortStatus()).toMatchObject({ runtime: { reports: {}, diffs: {} }, evidence: null });
        const prepared = await api.preparePort(PORT_ID, { confirmed: true, approve: view.status.runtime.outputs });
        expect(Object.keys(prepared).sort()).toEqual(['approved', 'outputs', 'package', 'rev', 'runtimeDir']);
    });
});

describe('evidence: local records, never a verdict', () => {
    const nine = { level: 'unverified', checks: [{ id: 'hash-pin', outcome: 'matches' }, { id: 'local-approval', outcome: 'present' }, { id: 'blocklist', outcome: 'not-listed' },
        { id: 'capability-report', outcome: 'ran' }, { id: 'built-from-pinned-source', outcome: 'recorded' }, { id: 'antivirus', outcome: 'not-run' },
        { id: 'dependency-scan', outcome: 'not-run' }, { id: 'reproducible-build', outcome: 'not-run' }, { id: 'curator-attestation', outcome: 'none' }] };
    it('lists every check with its plain name and outcome under the fixed title', () => {
        const html = renderToStaticMarkup(React.createElement(EvidenceList, { evidence: nine }));
        expect(html).toContain('<p class="evidence-title">What nosblox checked on this PC. These are local records, not a safety result.</p>');
        for (const [name, outcome] of [['Pinned hash', 'Every file matches its pinned hash'], ['Your approval on this PC', 'You approved these exact file hashes'], ['Your blocklist and revocations', 'Not on your own blocklist'],
            ['Capability report', 'Every file was read'], ['Built on this PC from the pinned commit', 'Recorded by nosblox'], ['Antivirus scan', 'Not run'], ['Dependency scan', 'Not run'], ['Independent rebuild', 'Not run'], ['Reviewer statement', 'None']])
            expect(html).toContain(`<dt><bdi>${name}</bdi></dt><dd><bdi>${outcome}</bdi></dd>`);
        expect(html).not.toMatch(/✓|✔|ico-ok|b-ok|ok-text|\sstyle=/);
    });
    it('has a text for every outcome of every check', () => {
        for (const [id, check] of Object.entries(reportTexts.checks))
            for (const [outcome, text] of Object.entries(check.outcomes))
                expect(readEvidence({ level: 'unverified', checks: [{ id, outcome }] })!.rows[0]).toEqual({ id, name: check.name, outcome: text });
        expect(readEvidence({ level: 'unverified', checks: [{ id: 'blocklist', outcome: 'unreadable' }] })!.rows[0]!.outcome).toBe('Your blocklist or the curator records could not be read');
        expect(readEvidence({ level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] })!.rows[0]!.outcome).toBe('On your own blocklist or revoked');
    });
    it('never reads a level above unverified, whatever a member says', () => {
        for (const level of ['scanned', 'source-matched', 'reviewed', 'Reviewed', 'safe', '']) {
            expect(readEvidence({ level, checks: [] })!.level).toBe('unverified');
            expect(evidenceTrust({ level, checks: [] }, 'Unverified')).toBe('Unverified');
        }
        expect(evidenceTrust({ level: 'blocked', checks: [] }, 'Unverified')).toBe('Blocked');
        // Evidence can only block: it never lifts a level the caller already has.
        expect(evidenceTrust({ level: 'unverified', checks: [] }, 'Blocked')).toBe('Blocked');
        expect(evidenceTrust(undefined, 'Unverified')).toBe('Unverified');
    });
    it('shows an unknown check or outcome as bounded text and refuses a malformed member', () => {
        const view = readEvidence({ level: 'unverified', checks: [{ id: `new-check${RLO}`, outcome: 'fine' }, { id: 'antivirus', outcome: 'ran-and-found-nothing' }] })!;
        expect(view.rows).toEqual([{ id: `new-check${RLO}`, name: 'new-check\\u{202E}', outcome: 'fine' }, { id: 'antivirus', name: 'Antivirus scan', outcome: 'ran-and-found-nothing' }]);
        for (const bad of [null, 'unverified', [], { level: 7, checks: [] }, { level: 'unverified' }, { level: 'unverified', checks: [{ id: 'x' }] }, { level: 'unverified', checks: Array.from({ length: 33 }, () => ({ id: 'a', outcome: 'b' })) }])
            expect(readEvidence(bad)).toBeNull();
        const none = renderToStaticMarkup(React.createElement(EvidenceList, { evidence: null }));
        expect(none).toContain(reportTexts.evidence.none); expect(none).not.toContain('<dl');
    });
});

// What the real CLI prints for a package with nothing of it on this PC yet. The backend tests
// (src-tauri/src/bridge_tests.rs for `plan skycraft --json`, ports_tests.rs for `port-status bo2rust
// --json` through `status_view`) compare the real output with this literal and check that this file
// holds it byte for byte. A change on either side fails one of the two.
const cliEvidence = '{"checks":[{"id":"hash-pin","outcome":"not-checked"},{"id":"local-approval","outcome":"missing"},{"id":"blocklist","outcome":"not-listed"},{"id":"capability-report","outcome":"not-available"},{"id":"built-from-pinned-source","outcome":"not-applicable"},{"id":"antivirus","outcome":"not-run"},{"id":"dependency-scan","outcome":"not-run"},{"id":"reproducible-build","outcome":"not-run"},{"id":"curator-attestation","outcome":"none"}],"level":"unverified"}';
const cliPortEvidence = '{"checks":[{"id":"hash-pin","outcome":"not-checked"},{"id":"local-approval","outcome":"not-needed"},{"id":"blocklist","outcome":"not-listed"},{"id":"capability-report","outcome":"not-available"},{"id":"built-from-pinned-source","outcome":"not-applicable"},{"id":"antivirus","outcome":"not-run"},{"id":"dependency-scan","outcome":"not-run"},{"id":"reproducible-build","outcome":"not-run"},{"id":"curator-attestation","outcome":"none"}],"level":"unverified"}';
describe('the real CLI output, pinned with the backend tests', () => {
    it('has a fixed name and outcome text for every check the CLI sends: none falls back to a raw id', () => {
        const view = readEvidence(JSON.parse(cliEvidence))!;
        expect(readEvidence(JSON.parse(cliPortEvidence))?.rows).toHaveLength(view.rows.length);
        expect(view.level).toBe('unverified');
        expect(view.rows.map(row => row.id)).toEqual(Object.keys(reportTexts.checks));
        for (const row of view.rows) {
            const check = reportTexts.checks[row.id as keyof typeof reportTexts.checks];
            expect(row.name, row.id).toBe(check.name);
            expect(Object.values(check.outcomes), row.id).toContain(row.outcome);
        }
        expect(evidenceTrust(JSON.parse(cliEvidence), 'Unverified')).toBe('Unverified');
    });
    it('shows the reason the CLI gives for a file with no report, with or without a hash', () => {
        // `plan --json` before the download: each file is listed with its pinned hash.
        const planned = [{ name: 'artifact:skycraft', reason: 'archive-not-cached', sha256: A }];
        expect(unavailableFiles(planned)).toEqual([{ name: 'artifact:skycraft', sha256: A }]);
        const view = reportViews([file(A, 'SkyCraft-0.1.2.zip')], {}, {}, planned)[0]!;
        expect(view).toMatchObject({ state: 'missing', sentence: 'No capability report: the archive is not downloaded yet.', needsDownload: true });
        // `port-status --json` before a build: no output has a hash yet, so the host sends `sha256: null`.
        const notBuilt = [{ name: 'release/t6-session.exe', reason: 'runtime-not-built', sha256: null }];
        expect(unavailableFiles(notBuilt)).toEqual([]);
        expect(reportViews([], {}, {}, notBuilt)).toEqual([]);
        // Every reason the host admits has its own text.
        for (const reason of ['archive-not-cached', 'runtime-not-built', 'file-missing', 'hash-mismatch', 'too-large', 'unreadable'])
            expect(reportViews([file(A)], {}, {}, [{ name: 'x', reason, sha256: A }])[0]!.sentence, reason).not.toBe(reportTexts.state.missing(reportTexts.unavailableOther));
    });
});

describe('VA17: fixed desktop strings carry no verdict word', () => {
    const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless'];
    const verdict = (text: string): string | null => banned.find(word => new RegExp(`\\b${word}\\b`, 'i').test(text)) ?? (/no capabilities/i.test(text) ? 'no capabilities' : null);
    it('checks every string of the table by whole word, ignoring case', () => {
        const all = fixedStrings(reportTexts);
        expect(all.length).toBeGreaterThan(90);
        for (const text of all) expect(verdict(text), text).toBeNull();
        // The level name and the fixed "not a safety" sentences are the only near misses, and they are not matches.
        expect(all).toContain('Unverified');
        expect(all.filter(text => /not a safety result/.test(text)).length).toBeGreaterThanOrEqual(3);
    });
    it('fails when a verdict word is added to a table', () => {
        expect(verdict('This file is clean.')).toBe('clean');
        expect(verdict('Scan passed')).toBe('passed');
        expect(verdict('Looks OK')).toBe('ok');
        expect(verdict('No capabilities found')).toBe('no capabilities');
        expect(fixedStrings({ ...reportTexts, extra: { note: 'Verified by nosblox' } }).some(text => verdict(text) !== null)).toBe(true);
        expect(fixedStrings({ a: (value: string) => `Safe (${value})` })).toEqual(['Safe (x)']);
    });
    it('says "not a safety verdict" for consent on the consent screen, and the port says it is not a safety check', () => {
        expect(consentTexts.consentNote).toBe('Approval is consent, not a safety verdict.');
        expect(consentSource).toContain('{t.consentNote}');
        expect(consentTexts.port.note).toBe('Approval is your consent, not a safety check.');
        // The hard-coded SkyCraft capability prose is gone: the page shows report data and the manifest declaration.
        for (const prose of ['Launches its bundled Prism launcher', 'Prism downloads Minecraft, Fabric and Java on first run', 'Writes worlds and account data'])
            expect(screen).not.toContain(prose);
        expect(screen).toContain('<PackageCapabilities api={api} pkg={pkg}/>');
    });
});

// The real adapter (src/api/tauri.ts) against a fake host: command names, arguments, and the
// verification members passed on as the CLI wrote them. Nothing here runs a CLI or downloads.
describe('real adapter: reports, diffs and evidence cross the IPC unchanged', () => {
    function setup(handler: (command: string, args?: Record<string, unknown>) => unknown = () => ({})) {
        const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => handler(command, args));
        vi.stubGlobal('window', { __TAURI__: { core: { invoke, Channel: class {} } } });
        return { api: new TauriApi(), invoke };
    }
    afterEach(() => vi.unstubAllGlobals());
    const digest = sha('d4');
    const D = sha('e5');
    const native = [{ name: 'Data/SKSE/Plugins/SkyCraft.dll', size: 4036608, sha256: A, source: 'SkyCraft-0.1.2.zip' }, { name: 'skse64_loader.exe', size: 300000, sha256: B, source: 'SKSE' }];
    const cliPlan = (over: Record<string, unknown> = {}) => ({ package: 'skycraft', digest, approvals_digest: approvalsDigest, game_root: 'C:/Fixture', adds: ['Data/SKSE/Plugins/SkyCraft.dll'], overwrites: [], created_directories: [], external_state: [], missing_components: [],
        required_approvals: { download: [], native }, ...over });
    const evidence = { level: 'unverified', checks: [{ id: 'hash-pin', outcome: 'matches' }, { id: 'capability-report', outcome: 'partial' }] };

    it('passes the plan members on and names each report file as the plan names it', async () => {
        const reports = { [A]: report(A, { capabilities: [network] }), [C]: report(C, { format: 'zip' }), [D]: report(D) };
        const diffs = { [A]: diff({ added: ['network'] }) };
        const unavailable = [{ name: 'skse64_loader.exe', sha256: B, reason: 'file-missing' }];
        const { api, invoke } = setup(() => cliPlan({ capability_reports: reports, capability_diffs: diffs, capability_unavailable: unavailable, evidence,
            plan: { source_artifacts: [{ id: 'skycraft', filename: 'SkyCraft-0.1.2.zip', sha256: C }, { id: 'skse64', filename: 'skse64.7z', sha256: 'UNRESOLVED' }],
                writes: [{ path: 'Data/SKSE/Plugins/SkyCraft.dll', post_sha256: A }, { path: 'Data/readme.txt', post_sha256: sha('f6') }], verified_present: [{ path: 'skse64_loader.exe', sha256: B }] } }));
        const plan = await api.planInstall('skycraft');
        expect(invoke.mock.calls).toEqual([['install_plan', { package: 'skycraft' }]]);
        expect(plan.capabilityReports).toEqual(reports);
        expect(plan.capabilityDiffs).toEqual(diffs);
        expect(plan.capabilityUnavailable).toEqual(unavailable);
        expect(plan.evidence).toEqual(evidence);
        // Files to approve first, then the archive by its file name; a file with neither a report nor
        // a reason is not listed, and a report the plan does not name is listed under its hash.
        expect(plan.reportFiles).toEqual([{ name: 'Data/SKSE/Plugins/SkyCraft.dll', sha256: A }, { name: 'skse64_loader.exe', sha256: B }, { name: 'SkyCraft-0.1.2.zip', sha256: C }, { name: D, sha256: D }]);
        // The dialog then shows the report, the no-report sentence and the archive.
        const views = planViews(plan);
        expect(views.map(view => view.state)).toEqual(['full', 'missing', 'full-none', 'full-none']);
        expect(views[1]!.sentence).toBe('No capability report: the file is not there.');
    });
    it('reads an older CLI that sends none of the members as "not available", never as an empty list', async () => {
        const { api } = setup(() => cliPlan());
        const plan = await api.planInstall('skycraft');
        expect(plan).toMatchObject({ capabilityReports: {}, capabilityDiffs: {}, reportFiles: [] });
        expect(plan.capabilityUnavailable).toBeUndefined();
        expect(plan.evidence).toBeUndefined();
        const html = renderToStaticMarkup(React.createElement(ConsentScreen, { plan, mock: false, facts: [], onHowChecks: () => {}, onAgree: () => {}, onGoBack: () => {}, onNotNow: () => {} }));
        expect(html.match(/No capability report: it is not available\./g)).toHaveLength(2);
        expect(html).not.toContain('report-caps');
    });
    it('treats members of the wrong type as absent', async () => {
        const { api } = setup(() => cliPlan({ capability_reports: ['x'], capability_diffs: 'none', capability_unavailable: { length: 2 }, plan: 'text' }));
        const plan = await api.planInstall('skycraft');
        expect(plan).toMatchObject({ capabilityReports: {}, capabilityDiffs: {}, reportFiles: [] });
    });

    it('runs the download step as its own command with the digest and the download approval only', async () => {
        const result = { package: 'skycraft', state: 'downloaded', cached: [{ filename: 'SkyCraft-0.1.2.zip', size: 25111237, sha256: C }] };
        const { api, invoke } = setup(() => result);
        expect(await api.downloadFirst('skycraft', { confirmed: true, expectPlan: digest, approveDownload: true })).toEqual(result);
        expect(invoke.mock.calls).toEqual([['fetch', { package: 'skycraft', expectPlan: digest, approveDownload: true }]]);
        // Never the install flags: no confirmation of an install and no native approval.
        const sent = Object.keys(invoke.mock.calls[0]![1]!);
        for (const flag of ['confirmed', 'yes', 'approveNative', 'progress']) expect(sent).not.toContain(flag);
    });
    it('refuses the download step without consent or a complete digest, before the host is called', async () => {
        const { api, invoke } = setup();
        for (const bad of [undefined, { confirmed: false, expectPlan: digest, approveDownload: true }, { confirmed: true, expectPlan: digest, approveDownload: false },
            { confirmed: true, expectPlan: '', approveDownload: true }, { confirmed: true, expectPlan: 'abc', approveDownload: true }, { confirmed: true, expectPlan: digest.toUpperCase(), approveDownload: true },
            { confirmed: true, expectPlan: digest, approveDownload: 'yes' }])
            await expect(api.downloadFirst('skycraft', bad as never), JSON.stringify(bad)).rejects.toThrow('Approve the download');
        expect(invoke).not.toHaveBeenCalled();
    });
    it('keeps the host error of a failed download as it is, and never counts it as done', async () => {
        const { api } = setup(() => { throw 'DOWNLOAD_APPROVAL_REQUIRED: approve the download first (CLI exit 1)'; });
        await expect(api.downloadFirst('skycraft', { confirmed: true, expectPlan: digest, approveDownload: true })).rejects.toThrow('DOWNLOAD_APPROVAL_REQUIRED');
    });

    const manifest = { id: 'skycraft', version: '0.1.2', creator: 'chasmlol', repo: 'repository/chasmlol/SkyCraft', license: 'MIT', runtimeDownloads: true, runtimeDownloadDescription: 'Bundled Prism downloads Minecraft.',
        artifacts: [{ id: 'skycraft', sha256: digest, checked_on: '2026-10-05' }], passthrough: { launch: { exe: 'skse64_loader.exe' } } };
    const deployed = { package: 'skycraft', state: 'deployed', game_root: 'C:/Fixture', native_approved: true, game_drift: false, session_active: false, session_error: null, approval_error: null };
    const host = (status: unknown[], catalog: unknown[] = [manifest]) => (command: string) => ({ package_get: catalog[0], catalog_list: catalog,
        games_detect: { games: [], minecraft_java: { registered: false } }, components_list: { components: [] }, status }[command]);
    it('reads the badge level from the status evidence: blocked only when the CLI says so', async () => {
        const blocked = { level: 'blocked', checks: [{ id: 'blocklist', outcome: 'listed' }] };
        const pkg = await setup(host([{ ...deployed, evidence: blocked }])).api.getPackage('skycraft');
        expect(pkg.trust).toBe('Blocked');
        expect(pkg.evidence).toEqual(blocked);
        const plain = await setup(host([{ ...deployed, evidence }])).api.getPackage('skycraft');
        expect(plain.trust).toBe('Unverified');
        expect(plain.evidence).toEqual(evidence);
        // No member can raise the level, and a package with no ledger has no records yet.
        for (const level of ['reviewed', 'scanned', 'source-matched', 'Reviewed'])
            expect((await setup(host([{ ...deployed, evidence: { level, checks: [] } }])).api.getPackage('skycraft')).trust, level).toBe('Unverified');
        const fresh = await setup(host([])).api.getPackage('skycraft');
        expect(fresh.trust).toBe('Unverified');
        expect('evidence' in fresh).toBe(false);
    });
    it('carries the manifest runtime-download declaration and only the count of its tip recipients', async () => {
        const recipients = [{ pubkey: sha('01'), weight: 80, role: 'author' }, { pubkey: sha('02'), weight: 20, role: 'component' }];
        const port = { ...manifest, id: PORT_ID, runtimeDownloads: false, runtimeDownloadDescription: undefined, tipRecipients: [recipients[0]], passthrough: null };
        const { api } = setup(host([], [{ ...manifest, tipRecipients: recipients }, port]));
        const catalog = await api.listCatalog();
        expect(catalog.map(pkg => [pkg.id, pkg.tipRecipientCount])).toEqual([['skycraft', 2], [PORT_ID, 1]]);
        expect(catalog[0]).toMatchObject({ runtimeDownloads: true, runtimeDownloadDescription: 'Bundled Prism downloads Minecraft.' });
        // Keys, weights and roles stay in the backend: a tip reads them there.
        expect(JSON.stringify(catalog)).not.toContain(sha('01'));
        for (const tipRecipients of [undefined, null, 'two', { length: 2 }])
            expect((await setup(host([], [{ ...manifest, tipRecipients }])).api.getPackage('skycraft')).tipRecipientCount, String(tipRecipients)).toBe(0);
    });
    it('reads port reports, diffs and evidence from port_status only', async () => {
        const outputs = [{ path: 'release/t6-session.exe', size: 1234567, sha256: A }];
        const view: PortStatus = { ...emptyPortStatus(), runtime: { rev: 'f'.repeat(40), built: true, approved: false, outputs, reports: { [A]: report(A, { capabilities: [network] }) }, diffs: { [A]: diff({ reason: 'no-baseline', baseline_sha256: null }) } }, evidence };
        const prepared = { package: PORT_ID, rev: 'f'.repeat(40), runtimeDir: 'C:/data/ports/bo2rust/runtime', outputs, approved: true };
        // A prepare result that carries the members reaches the window without them.
        const { api, invoke } = setup(command => command === 'port_status' ? view : { ...prepared, reports: view.runtime.reports, diffs: view.runtime.diffs, evidence });
        expect(await api.getPortStatus(PORT_ID)).toEqual(view);
        expect(invoke.mock.calls[0]).toEqual(['port_status', { package: PORT_ID }]);
        expect(await api.preparePort(PORT_ID, { confirmed: true, approve: outputs })).toEqual(prepared);
        expect(invoke.mock.calls.at(-1)).toEqual(['port_prepare', { package: PORT_ID, confirmed: true, approveNative: true, approved: [['release/t6-session.exe', 1234567, A]] }]);
    });
});
