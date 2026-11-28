// HX13: the badge set and the "How checks work" page (docs/design/hub-redesign.md 4.4).
// Fixtures are synthetic: hashes, URLs and records are made up here; nothing is read or fetched.
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { catalogFixtures, exampleReportFiles, exampleReports, exampleDiffs } from '../src/api/fixtures';
import { emptyPortStatus, exampleOutputs, examplePortDiffs, examplePortEvidence, examplePortReports } from '../src/api/ports';
import type { InstallPlan, LauncherPackage, PortStatus } from '../src/api/types';
import { HONESTY_LINE, checkStrings, checkTexts, checksBlock, chipFacts, deriveCheckFacts, evidenceOutcomes, type CheckFact, type CheckInput } from '../src/components/checks/checkFacts';
import { CheckChips, CheckPanel } from '../src/components/checks/CheckBadges';
import { HowChecksScreen } from '../src/screens/HowChecksScreen';
import badgesSource from '../src/components/checks/CheckBadges.tsx?raw';
import howSource from '../src/screens/HowChecksScreen.tsx?raw';
import cssSource from '../src/components/checks/checks.css?raw';

const sha = (pair: string) => pair.repeat(32);
const skycraft = catalogFixtures.find(p => p.id === 'skycraft')!;
const bo2 = catalogFixtures.find(p => p.id === 'bo2rust')!;
const byKind = (facts: CheckFact[], kind: CheckFact['kind']) => facts.filter(f => f.kind === kind);
const one = (facts: CheckFact[], kind: CheckFact['kind']) => { const found = byKind(facts, kind); expect(found).toHaveLength(1); return found[0]!; };
const bare = (over: Partial<LauncherPackage> = {}): CheckInput['pkg'] => ({
    kind: 'passthrough', sha256: null, licence: 'Not provided', repo: null, runtimeDownloads: false, evidence: undefined,
    trust: 'Unverified', trustApprovalPending: true, components: [], ...over,
});
const plan = (over: Partial<InstallPlan> = {}): InstallPlan => ({
    packageId: 'skycraft', adds: [], overwrites: [], externalState: [], firstLaunch: [], missing: [], trustApprovalRequired: true,
    downloads: [{ filename: 'SkyCraft-0.1.2.zip', size: 25111237, source_url: 'release-page.example.invalid/SkyCraft-0.1.2.zip', sha256: skycraft.sha256! }],
    reportFiles: exampleReportFiles, capabilityReports: exampleReports, capabilityDiffs: exampleDiffs, ...over,
});
const builtPort = (approved: boolean): PortStatus => ({
    ...emptyPortStatus(),
    runtime: { rev: emptyPortStatus().runtime.rev, built: true, approved, outputs: exampleOutputs, reports: examplePortReports(), diffs: examplePortDiffs() },
    evidence: examplePortEvidence(approved),
});

describe('fact derivation: SkyCraft-like package', () => {
    it('lists the checks in 4.4 order from the package and its plan', () => {
        const facts = deriveCheckFacts({ pkg: skycraft, plan: plan() });
        expect(facts.map(f => f.kind)).toEqual(['hash', 'licence', 'capabilities', 'approval', 'blocklist', 'review']);
        const hash = one(facts, 'hash');
        expect(hash).toMatchObject({ label: 'Hash pinned', tone: 'recorded', blocks: false });
        expect(hash.details).toContainEqual({ label: 'SHA-256', value: skycraft.sha256, code: true });
        expect(hash.details).toContainEqual({ label: 'Recorded from', value: 'release-page.example.invalid/SkyCraft-0.1.2.zip', code: true });
        // The pin date does not reach the window: it says so instead of borrowing another date.
        expect(hash.details).toContainEqual({ label: 'Recorded on', value: 'Not recorded', code: false });
        expect(hash.details.map(d => d.value)).toEqual(expect.arrayContaining(['SKSE: no file matching its pin on this PC yet', 'Address Library: no file matching its pin on this PC yet']));
        expect(one(facts, 'licence')).toMatchObject({ label: 'Licence: MIT', tone: 'recorded' });
        expect(one(facts, 'licence').details).toContainEqual({ label: 'Notices', value: 'Not recorded', code: false });
        // The example reports list network, process-start, dynamic-code and native-library; one archive was read only in part.
        const caps = one(facts, 'capabilities');
        expect(caps.label).toBe('Capabilities: network · runs programs · loads code while running · loads native libraries · downloads at run time');
        expect(caps.description).toContain('may be incomplete');
        expect(one(facts, 'approval')).toMatchObject({ label: 'Needs your approval', tone: 'notice' });
        expect(one(facts, 'blocklist')).toMatchObject({ label: 'Not on your blocklist', blocks: false });
        expect(one(facts, 'review')).toMatchObject({ label: 'Not reviewed' });
        expect(checksBlock(facts)).toBe(false);
    });
    it('on a tile without a plan, shows the declared runtime download but not as the whole list', () => {
        const caps = one(deriveCheckFacts({ pkg: skycraft }), 'capabilities');
        expect(caps.label).toBe('Capabilities: downloads at run time');
        expect(caps.description).toContain('only what the package says about itself');
    });
    it('claims a hash match only when the evidence says "matches"', () => {
        for (const [outcome, label, tone] of [['matches', 'Hash pinned', 'recorded'], ['not-checked', 'Hash pinned · not compared yet', 'missing'], ['mismatch', 'Hash does not match', 'danger']] as const) {
            const fact = one(deriveCheckFacts({ pkg: { ...skycraft, evidence: { level: 'unverified', checks: [{ id: 'hash-pin', outcome }] } } }), 'hash');
            expect(fact, outcome).toMatchObject({ label, tone });
        }
        expect(one(deriveCheckFacts({ pkg: { ...skycraft, evidence: undefined } }), 'hash').label).toBe('Hash pinned · not compared yet');
    });
    it('reads the component state as fact, never as more than its pin', () => {
        const components = skycraft.components.map((c, i) => ({ ...c, verified: i === 0 }));
        const details = one(deriveCheckFacts({ pkg: { ...skycraft, components } }), 'hash').details.map(d => d.value);
        expect(details).toContain('SKSE: matches its pinned hash on this PC');
        expect(details).toContain('Address Library: no file matching its pin on this PC yet');
    });
});

describe('fact derivation: BO2Rust-like port', () => {
    it('takes approval and reports from port-status, and the build fact from evidence', () => {
        const facts = deriveCheckFacts({ pkg: bo2, port: builtPort(false) });
        expect(facts.map(f => f.kind)).toEqual(['hash', 'licence', 'build', 'capabilities', 'approval', 'blocklist', 'review']);
        expect(one(facts, 'build').details).toEqual([{ label: 'Commit', value: '5211c776e89616b8694ce2e3301f390d29bb899d', code: true }]);
        // Built from the pinned commit is not "Rebuilt and matched" and is never labelled as such.
        expect(facts.some(f => /rebuilt|matched/i.test(f.label))).toBe(false);
        const caps = one(facts, 'capabilities');
        expect(caps.label).toBe('Capabilities: network');
        expect(caps.description).not.toContain('incomplete');
        expect(one(facts, 'approval').label).toBe('Needs your approval');
        expect(one(deriveCheckFacts({ pkg: bo2, port: builtPort(true) }), 'approval').label).toBe('You approved this version');
    });
    it('never claims an approval from the package flag alone', () => {
        expect(byKind(deriveCheckFacts({ pkg: bare({ trustApprovalPending: false }) }), 'approval')).toEqual([]);
        expect(one(deriveCheckFacts({ pkg: bare({ evidence: { level: 'unverified', checks: [{ id: 'local-approval', outcome: 'present' }] } }) }), 'approval').label).toBe('You approved this version');
    });
    it('ignores the port card\'s fixed approval flag: no built files, no approval fact', () => {
        const facts = deriveCheckFacts({ pkg: bo2, port: emptyPortStatus() });
        expect(byKind(facts, 'approval')).toEqual([]);
        expect(byKind(facts, 'build')).toEqual([]);
        expect(one(facts, 'capabilities').label).toBe('Capabilities: not read yet');
        expect(one(facts, 'blocklist').label).toBe('Blocklist not checked yet');
    });
});

describe('missing data produces no invented badge', () => {
    const facts = deriveCheckFacts({ pkg: bare() });
    it('shows "not recorded" states and omits badges that need data', () => {
        expect(facts.map(f => [f.kind, f.label])).toEqual([
            ['hash', 'Hash pin not recorded'], ['licence', 'Licence not recorded'], ['capabilities', 'Capabilities: not read yet'],
            ['approval', 'Needs your approval'], ['blocklist', 'Blocklist not checked yet'], ['review', 'Not reviewed'],
        ]);
        expect(byKind(facts, 'source')).toEqual([]);
        expect(byKind(facts, 'build')).toEqual([]);
        expect(byKind(facts, 'revoked')).toEqual([]);
        expect(facts.every(f => f.tone !== 'recorded' || f.kind === 'approval')).toBe(true);
    });
    it('keeps the compact row to facts with data, plus the review state', () => {
        expect(chipFacts(facts).map(f => f.label)).toEqual(['Needs your approval', 'Not reviewed']);
    });
    it('needs a record for "Official source" and "Reviewed by", and only for a hash it knows', () => {
        const pkg = bare({ sha256: sha('ab') });
        expect(byKind(deriveCheckFacts({ pkg, officialSource: { url: 'release-page.example.invalid', checkedOn: null } }), 'source')[0]!.details)
            .toContainEqual({ label: 'Recorded on', value: 'Not recorded', code: false });
        const review = { kind: 'review' as const, sha256: sha('ab'), curator: 'Example curator', date: '2026-11-01' };
        expect(one(deriveCheckFacts({ pkg, records: [review] }), 'review').label).toBe('Reviewed by Example curator, 2026-11-01');
        // A record for another file's hash is not this file's review.
        expect(one(deriveCheckFacts({ pkg, records: [{ ...review, sha256: sha('cd') }] }), 'review').label).toBe('Not reviewed');
        expect(one(deriveCheckFacts({ pkg: bare(), records: [review] }), 'review').label).toBe('Not reviewed');
    });
    it('ignores mock trust labels: none of them is a review', () => {
        for (const trust of ['Scanned', 'Source-matched', 'Reviewed'] as const)
            expect(one(deriveCheckFacts({ pkg: bare({ trust }) }), 'review').label).toBe('Not reviewed');
    });
    it('treats malformed evidence as none', () => {
        expect(evidenceOutcomes({ level: 'unverified', checks: [{ id: 1 }] })).toBeNull();
        expect(evidenceOutcomes('blocked')).toBeNull();
        expect(evidenceOutcomes({ level: 'unverified', checks: Array.from({ length: 33 }, () => ({ id: 'x', outcome: 'y' })) })).toBeNull();
    });
});

describe('blocklisted and revoked', () => {
    const listed = { level: 'blocked', checks: [{ id: 'hash-pin', outcome: 'matches' }, { id: 'blocklist', outcome: 'listed' }] };
    it('puts the block first and says uninstall still works', () => {
        const facts = deriveCheckFacts({ pkg: { ...skycraft, evidence: listed } });
        expect(facts[0]).toMatchObject({ kind: 'blocklist', label: 'On your own blocklist or revoked', tone: 'danger', blocks: true });
        expect(facts[0]!.description).toBe('A file of this package is on your own blocklist or revoked. It blocks install and launch; uninstall still works.');
        expect(checksBlock(facts)).toBe(true);
    });
    it('fails closed: a blocked level or a Blocked package shows the block', () => {
        expect(checksBlock(deriveCheckFacts({ pkg: bare({ evidence: { level: 'blocked', checks: [] } }) }))).toBe(true);
        expect(checksBlock(deriveCheckFacts({ pkg: bare({ trust: 'Blocked' }) }))).toBe(true);
        expect(one(deriveCheckFacts({ pkg: bare({ evidence: { level: 'unverified', checks: [{ id: 'blocklist', outcome: 'unreadable' }] } }) }), 'blocklist').label).toBe('Blocklist could not be read');
    });
    it('shows a revocation with its own reason only', () => {
        const facts = deriveCheckFacts({ pkg: bare({ sha256: sha('ab') }), records: [{ kind: 'revocation', sha256: sha('ab'), reason: 'Example reason', date: '2026-11-02' }] });
        expect(facts[0]).toMatchObject({ kind: 'revoked', label: 'Revoked: Example reason', description: 'Blocks install and launch; uninstall still works.', blocks: true });
    });
    it('escapes and bounds remote text', () => {
        const facts = deriveCheckFacts({ pkg: bare({ licence: 'MIT‮', sha256: sha('ab') }), records: [{ kind: 'revocation', sha256: sha('ab'), reason: 'x'.repeat(500), date: 'd' }] });
        expect(one(facts, 'licence').label).toBe('Licence: MIT\\u{202E}');
        expect(one(facts, 'revoked').label.length).toBeLessThan(100);
    });
});

// The word list of the VA17 test in capability-reports.test.ts, applied to this table.
describe('VA17: check strings carry no verdict word', () => {
    const banned = ['safe', 'clean', 'clear', 'verified', 'trusted', 'malware', 'virus', 'ok', 'pass', 'passed', 'secure', 'harmless'];
    const verdict = (text: string): string | null => banned.find(word => new RegExp(`\\b${word}\\b`, 'i').test(text)) ?? (/no capabilities/i.test(text) ? 'no capabilities' : null);
    it('checks every string of the table; only the named honesty and provenance denial texts are excluded', () => {
        const all = checkStrings(checkTexts);
        expect(all.length).toBeGreaterThan(100);
        const hits = all.filter(text => verdict(text) !== null);
        expect(hits).toEqual([HONESTY_LINE, checkTexts.provenance.description('x', 'x', 'x', 'x')]);
        expect(HONESTY_LINE).toBe('These checks show where a file came from and what it can do. They are not a promise that it is safe.');
        // The How-checks page text (arrays of strings and objects) is reached too.
        expect(all).toContain(checkTexts.how.verdict[0]);
        expect(all).toContain(checkTexts.how.checks[0]!.not);
    });
    it('control: a verdict word added to the table is caught', () => {
        expect(checkStrings({ ...checkTexts, extra: 'Verified by nosblox' }).filter(text => verdict(text) !== null)).toHaveLength(3);
        expect(checkTexts.provenance.description()).not.toContain('undefined');
        expect(checkTexts.provenance.description('x', 'x')).not.toContain('undefined');
        expect(verdict('This file is clean.')).toBe('clean');
        expect(verdict('Looks OK')).toBe('ok');
        expect(checkStrings({ a: (v: string) => `Safe (${v})` }).map(verdict)).toEqual(['safe']);
    });
    it('keeps copy out of the component sources, comments included', () => {
        for (const [name, source] of [['CheckBadges.tsx', badgesSource], ['HowChecksScreen.tsx', howSource], ['checks.css', cssSource]] as const)
            expect(verdict(source), name).toBeNull();
    });
    it('keeps the components to drawing: no link, storage, inline style or colour literal', () => {
        for (const source of [badgesSource, howSource]) expect(source).not.toMatch(/href=|style=|dangerouslySetInnerHTML|localStorage|https?:\/\//);
        expect(cssSource).not.toMatch(/#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i);
    });
});

describe('CheckPanel and CheckChips', () => {
    const facts = deriveCheckFacts({ pkg: skycraft, plan: plan() });
    const panel = renderToStaticMarkup(React.createElement(CheckPanel, { facts, onHowChecks: () => {} }));
    it('shows the honesty line exactly once, with a "How checks work" button', () => {
        expect(panel.split(HONESTY_LINE).length - 1).toBe(1);
        expect(panel).toContain('<button type="button" class="checks-how">How checks work</button>');
    });
    it('shows every description visibly, not only on hover', () => {
        for (const fact of facts) expect(panel).toContain(fact.description.replace(/'/g, '&#x27;'));
        expect(panel).toMatch(/<section class="checks-panel" aria-labelledby="([^"]+)-title"><h2 id="\1-title" class="checks-title">What nosblox checked<\/h2>/);
        expect(panel).toContain('<summary>Details</summary>');
    });
    it('marks every icon as decorative', () => {
        const icons = panel.match(/<svg[^>]*>/g) ?? [];
        expect(icons.length).toBe(facts.length);
        for (const icon of icons) expect(icon).toContain('aria-hidden="true"');
        expect(panel).not.toContain('<path d="M5 12l5 5L20 7"/>'); // no tick
    });
    it('renders the review badge only from a record', () => {
        expect(panel).toContain('Not reviewed');
        expect(panel).not.toContain('Reviewed by');
        expect(renderToStaticMarkup(React.createElement(CheckPanel, { facts, onHowChecks: () => {}, headingLevel: 3 }))).toContain('<h3 ');
    });
    it('chips carry a readable description and a label for the row', () => {
        const chips = renderToStaticMarkup(React.createElement(CheckChips, { facts }));
        expect(chips).toContain('<ul class="checks-chips" aria-label="Checks for this package">');
        expect(chips).toContain('<span class="checks-sr">. Every file nosblox compared');
        expect(chips).not.toContain(HONESTY_LINE);
        expect(renderToStaticMarkup(React.createElement(CheckChips, { facts, limit: 2 })).match(/<li /g)).toHaveLength(2);
        expect(renderToStaticMarkup(React.createElement(CheckChips, { facts: [] }))).toBe('');
    });
});

describe('How checks work page', () => {
    const html = renderToStaticMarkup(React.createElement(HowChecksScreen, { onBack: () => {} }));
    const decode = (text: string) => text.replace(/'/g, '&#x27;');
    it('renders every section and every check with what it shows and does not show', () => {
        const how = checkTexts.how;
        for (const title of [how.title, how.checksTitle, how.verdictTitle, how.versionTitle, how.blocklistTitle, how.notRunTitle]) expect(html).toContain(decode(title));
        for (const check of how.checks) for (const text of [check.name, check.shows, check.not]) expect(html).toContain(decode(text));
        for (const text of [...how.verdict, how.version, ...how.blocklist, how.notRun, how.intro]) expect(html).toContain(decode(text));
        expect(html.match(/<dt>What it shows<\/dt>/g)).toHaveLength(how.checks.length);
    });
    it('has one h1, labelled sections and a real Back button', () => {
        expect(html.match(/<h1 /g)).toHaveLength(1);
        expect(html).toContain('<button type="button" class="checks-how how-back">Back</button>');
        const sections = html.match(/<section class="how-section" aria-labelledby="([^"]+)">/g) ?? [];
        expect(sections).toHaveLength(5);
        for (const section of sections) expect(html).toContain(`<h2 id="${/aria-labelledby="([^"]+)"/.exec(section)![1]}">`);
    });
    it('does not repeat the honesty line: it lives once, in the panel', () => {
        expect(html).not.toContain(HONESTY_LINE);
    });
});
