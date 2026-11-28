import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { readCatalogRecords } from '../src/api/curator';
import { catalogFixtures } from '../src/api/fixtures';
import { checkStrings, checkTexts, checksBlock, deriveCheckFacts } from '../src/components/checks/checkFacts';
import { CheckPanel } from '../src/components/checks/CheckBadges';
const hash = 'a'.repeat(64);
const known = new Set([hash]);
const base = { curator: 'Fixture <author>\u202e', on: '2026-11-28', event_id: 'b'.repeat(64), source: 'imported', pubkey: 'c'.repeat(64) };
const catalog = (records: unknown, sha256 = hash) => ({ current_pin: { artifacts: [{ sha256, records }] }, records_state: { imported: 'read' } });
const pkg = { ...catalogFixtures[0]!, sha256: hash };
describe('VA44 curator records', () => {
    it('projects at most eight per kind and only known hashes; drops unknown members', () => {
        const review = { ...base, read: ['licence'], unknown: 'do not expose' };
        const read = readCatalogRecords(catalog({ reviews: Array.from({ length: 20 }, (_, i) => ({ ...review, event_id: i.toString(16).padStart(64, '0') })) }), known);
        expect(read.records).toHaveLength(8);
        expect(read.records[0]).not.toHaveProperty('unknown');
        expect((read.records[0] as { curator: string })?.curator).not.toContain('\u202e');
        expect(readCatalogRecords(catalog({ reviews: [review] }, 'd'.repeat(64)), known).records).toEqual([]);
        expect(readCatalogRecords({ value: 'x'.repeat(256 * 1024) }, known)).toMatchObject({ unreadable: true, records: [] });
    });
    it('retains a blocking fact for each unprojectable revocation', () => {
        for (const raw of [[{ reason: 'Withdrawn', on: 'bad date' }], [null], { broken: true }]) {
            const read = readCatalogRecords(catalog({ revocations: raw }), known);
            const facts = deriveCheckFacts({ pkg, records: read.records });
            expect(checksBlock(facts)).toBe(true);
            expect(facts[0]?.label).toBe('Revoked (details could not be shown)');
        }
    });
    it('adds report provenance rebuild and read facts without raising the level', () => {
        const records = readCatalogRecords(catalog({
            reviews: [{ ...base, read: ['licence'] }],
            reports: [{ ...base, type: 'malware', text: '<script>observation</script>' }],
            provenance: [{ ...base, repo: 'https://example.test/repo', commit: 'a'.repeat(40), workflow: '.github/workflows/build.yml' }],
            rebuilds: [{ ...base, repo: 'https://example.test/repo', commit: 'a'.repeat(40) }],
        }), known).records;
        const facts = deriveCheckFacts({ pkg, records });
        expect(facts.filter(f => ['report', 'provenance', 'rebuilt'].includes(f.kind)).map(f => f.kind)).toEqual(['report', 'provenance', 'rebuilt']);
        expect(facts.find(f => f.kind === 'report')?.tone).toBe('notice');
        expect(checksBlock(facts)).toBe(false);
        const html = renderToStaticMarkup(React.createElement(CheckPanel, { facts, onHowChecks: () => {} }));
        expect(html).toContain('<bdi>'); expect(html).not.toContain('<script>');
        expect(html).toContain('Licence');
    });
    it('shows unreadable records and drops positive facts with malformed dates', () => {
        const raw = catalog({ reviews: [{ ...base, on: '2026-99-99' }] }); raw.records_state.imported = 'unreadable';
        const read = readCatalogRecords(raw, known); expect(read.records).toEqual([]); expect(read.unreadable).toBe(true);
        expect(deriveCheckFacts({ pkg, recordsUnreadable: read.unreadable }).some(f => f.label === checkTexts.records.unreadable)).toBe(true);
    });
    it('VA17 fixed new texts contain none of the verdict words', () => {
        const fixed = [checkTexts.records, checkTexts.report, checkTexts.provenance, checkTexts.rebuilt, checkTexts.revoked];
        for (const text of checkStrings(fixed)) expect(text).not.toMatch(/\b(safe|clean|clear|verified|trusted|malware|virus)\b/i);
    });
});

it('fix6 projects revoked port outputs, user files and older installed pins from package-scoped hashes', () => {
    const hashes = ['b'.repeat(64), 'c'.repeat(64), 'd'.repeat(64)];
    const rows = hashes.map(sha256 => ({ sha256, records: { revocations: [{ ...base, reason: 'Withdrawn.' }] } }));
    const input = { current_pin: { artifacts: [] }, known_files: rows, pins: [{ artifacts: [rows[2]] }] };
    const read = readCatalogRecords(input, new Set());
    expect(read.records).toHaveLength(3);
    expect(read.knownHashes).toEqual(hashes);
    const facts = deriveCheckFacts({ pkg: { ...pkg, sha256: null }, records: read.records, recordsKnownHashes: read.knownHashes });
    expect(facts.filter(f => f.kind === 'revoked')).toHaveLength(3);
    expect(checksBlock(facts)).toBe(true);
});
it('fix6 malformed or over-bound data degrades to the unreadable notice during render', () => {
    const circular: { self?: unknown } = {}; circular.self = circular;
    for (const input of [circular, { value: 1n }, { value: 'x'.repeat(256 * 1024) }]) {
        const read = readCatalogRecords(input, known);
        const facts = deriveCheckFacts({ pkg, records: read.records, recordsUnreadable: read.unreadable });
        const html = renderToStaticMarkup(React.createElement(CheckPanel, { facts, onHowChecks: () => {} }));
        expect(html).toContain(checkTexts.records.unreadable);
    }
});
it('fix6 keeps a malformed hash-only revocation blocking without a filename', () => {
    const read = readCatalogRecords({ known_files: [{ sha256: hash, records: { revocations: [null] } }] }, new Set());
    const facts = deriveCheckFacts({ pkg: { ...pkg, sha256: null }, records: read.records, recordsKnownHashes: read.knownHashes });
    expect(facts[0]?.label).toBe(checkTexts.revoked.unprojectable); expect(checksBlock(facts)).toBe(true);
});
