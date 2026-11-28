// HX16 in the desktop: the CLI's sentences about the pinned source's signature appear as
// "Signature" details of the build fact. They are facts read from the checkout; nosblox
// checks no signature, and no word here says it did. Synthetic fixtures only.
import { describe, expect, it } from 'vitest';
import { catalogFixtures } from '../src/api/fixtures';
import { emptyPortStatus, exampleOutputs, examplePortDiffs, examplePortEvidence, examplePortReports } from '../src/api/ports';
import type { PortStatus } from '../src/api/types';
import { checkTexts, deriveCheckFacts, sourceSignatureLines } from '../src/components/checks/checkFacts';

const bo2 = catalogFixtures.find(p => p.id === 'bo2rust')!;
const commit = 'The pinned commit carries a signature (OpenPGP). nosblox did not check it: no key is pinned to check it against.';
const tag = 'The manifest names no tag, so no tag signature was looked for.';
const port = (sourceSignature?: unknown): PortStatus => ({
    ...emptyPortStatus(),
    runtime: { rev: emptyPortStatus().runtime.rev, built: true, approved: false, outputs: exampleOutputs, reports: examplePortReports(), diffs: examplePortDiffs(), ...(sourceSignature === undefined ? {} : { sourceSignature }) },
    evidence: examplePortEvidence(false),
});
const signatures = (status: PortStatus) => {
    const build = deriveCheckFacts({ pkg: bo2, port: status }).filter(f => f.kind === 'build');
    expect(build).toHaveLength(1);
    return build[0]!.details.filter(d => d.label === checkTexts.detail.signature);
};

describe('HX16: source signature facts on the port page', () => {
    it('keeps at most two non-empty strings and drops everything else', () => {
        expect(sourceSignatureLines(port([commit, tag]))).toEqual([commit, tag]);
        expect(sourceSignatureLines(port([commit, tag, 'a third line']))).toEqual([]);
        expect(sourceSignatureLines(port([commit, 7]))).toEqual([commit]);
        expect(sourceSignatureLines(port(['', commit]))).toEqual([commit]);
        expect(sourceSignatureLines(port([commit, 7, '', null]))).toEqual([]);
        expect(sourceSignatureLines(port('not a list'))).toEqual([]);
        expect(sourceSignatureLines(port())).toEqual([]);
        expect(sourceSignatureLines(null)).toEqual([]);
    });
    it('shows them as Signature details of the build fact, in the CLI\'s words', () => {
        expect(signatures(port([commit, tag]))).toEqual([
            { label: 'Signature', value: commit, code: false },
            { label: 'Signature', value: tag, code: false },
        ]);
        expect(signatures(port())).toEqual([]);
    });
    it('passes the lines through the untrusted-text bound', () => {
        const long = 'x'.repeat(1000);
        const [shown] = signatures(port([long]));
        expect(shown!.value.length).toBeLessThanOrEqual(301);
    });
});
