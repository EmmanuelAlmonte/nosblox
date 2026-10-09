import { describe, expect, it } from 'vitest';
import { relayUrlPolicy } from '../src/api/relayUrls';
import sharedCases from '../../../crates/nosblox-social/tests/data/relay_url_cases.json?raw';

interface RelayUrlCase {
    url: string;
    private: boolean;
    plaintextConfirmed: boolean;
    accepted: boolean;
}

const cases: RelayUrlCase[] = JSON.parse(sharedCases);

describe('shared Rust and TypeScript D5 URL expectations', () => {
    it.each(cases)('$url private=$private confirmed=$plaintextConfirmed accepted=$accepted', testCase => {
        const policy = relayUrlPolicy(testCase.url);
        const accepted = policy === 'secure' || policy === 'lan-plaintext' && testCase.private && testCase.plaintextConfirmed;
        expect(accepted).toBe(testCase.accepted);
    });
});
