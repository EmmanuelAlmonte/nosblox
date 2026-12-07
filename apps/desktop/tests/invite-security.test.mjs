import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';

describe('invite API security boundary', () => {
    it('invite types have no secret, token or signing field', () => {
        const types = readFileSync(new URL('../src/api/types.ts', import.meta.url), 'utf8').split('// Typed desktop invite contract.')[1];
        expect(types).toContain('interface HostedInvite');
        expect(types).toContain('interface ReceivedInvite');
        expect(types).not.toMatch(/\b(secret|nsec|ncryptsec|password|protectedSecret|signer|keys|token)\s*[?:]/i);
    });
    it('registers all nine typed commands and keeps package facts out of sending inputs', () => {
        const main = readFileSync(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8');
        for (const name of ['invites_get', 'invites_sync', 'invite_send', 'invite_respond', 'invite_send_session', 'invite_revoke', 'invite_mark_joined', 'connect_candidates', 'connect_probe']) expect(main).toContain(`signal::${name}`);
        const types = readFileSync(new URL('../src/api/types.ts', import.meta.url), 'utf8');
        expect(types).toContain('sendInvite(friend: string, packageId: string, note?: string, diagOp?: string)');
        expect(types).toContain('sendJoinDetails(id: string, join: Join)');
        expect(types).not.toMatch(/signEvent|wrapEvent|sendRawEvent/);
    });
});
