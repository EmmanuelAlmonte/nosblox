import { describe, expect, it } from 'vitest';
import { canJoinLobby, supersededLobbies } from '../src/components/inviteTimes';
import type { ReceivedInvite, ReceivedInviteState, SessionDescriptor } from '../src/api/types';
import source from './replaced-invites.cases.mjs?raw';

// SL4 rule 4 (session-lifecycle.md): one table of "replaced by a newer invite from the same host"
// and "Join allowed" cases, run against inviteTimes.ts here and against signal.rs in
// signal_tests.rs (`the_shared_replaced_invite_table_holds_for_the_backend`). Both read the same
// JSON array, as text, from replaced-invites.cases.mjs.
interface Case {
    name: string; now: number; replaced: string[]; joinable: string[];
    invites: { id: string; host: string; package: string; expiresAt: number; state: string; sessionExpiresAt?: number }[];
}
const cases = JSON.parse(source.slice(source.indexOf('['), source.lastIndexOf(']') + 1)) as Case[];

const descriptor: SessionDescriptor = {
    sessionId: 'f'.repeat(32), packageId: 'bo2rust', packageVersion: '0.2.0',
    join: { kind: 'port-lobby', host: '10.0.0.197', port: 4567 },
};
const id = (short: string) => short.repeat(32);
function invite(entry: Case['invites'][number]): ReceivedInvite {
    const end = entry.sessionExpiresAt ?? 0;
    const state: ReceivedInviteState = entry.state === 'joinable' ? { state: 'joinable', descriptor, sessionExpiresAt: end }
        : entry.state === 'joined' ? { state: 'joined', descriptor, sessionExpiresAt: end }
            : { state: entry.state as 'pending' | 'accepted' | 'declined' | 'revoked' | 'expired' };
    return {
        inviteId: id(entry.id), host: entry.host, hostNpub: `npub1${entry.host}`, packageId: entry.package, packageVersion: '0.2.0',
        packageSha256: null, note: null, expiresAt: entry.expiresAt, state, compat: null,
    };
}

describe('SL4 rule 4: the shared replaced-invite table', () => {
    it('has its cases', () => { expect(cases.length).toBeGreaterThanOrEqual(10); });
    it.each(cases.map(entry => [entry.name, entry] as const))('%s', (_name, entry) => {
        const received = entry.invites.map(invite);
        expect([...supersededLobbies(received)].sort()).toEqual(entry.replaced.map(id));
        expect(received.filter(one => canJoinLobby(received, one.inviteId, entry.now)).map(one => one.inviteId)).toEqual(entry.joinable.map(id));
    });
});
