import { readFileSync } from 'node:fs';
import { URL } from 'node:url';
import { describe, expect, it } from 'vitest';

const source = name => readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8');
describe('invite UI boundaries', () => {
    it('uses typed invite commands and offers no clipboard, navigation API or new launch path', () => {
        for (const name of ['components/Invites.tsx', 'components/Friends.tsx']) {
            const code = source(name);
            expect(code).not.toMatch(/navigator\.clipboard|window\.open|location\.|\bfetch\s*\(|new (WebSocket|XMLHttpRequest)|console\.|localStorage|sessionStorage/);
            expect(code).not.toMatch(/api\.(launch|install|uninstall|repair)\s*\(|autoPlay|href=/);
        }
        const invites = source('components/Invites.tsx');
        expect(invites).toContain('open(invite.packageId)');
        expect(invites).toContain('api.markJoined(invite.inviteId)');
        expect(invites).toContain('aria-label="Join details"');
    });
    it('uses the invites feature gate in the app, package and Play together', () => {
        expect(source('features.ts')).toContain('invites: true');
        for (const name of ['App.tsx', 'screens/PackageScreen.tsx', 'screens/PlayTogetherScreen.tsx']) {
            expect(source(name)).toContain('features.invites');
            expect(source(name)).not.toMatch(/features\.social\s*&&\s*<(InviteDialog|button)/);
        }
    });
    it('wraps long join details and actions within the Play together invites column', () => {
        const css = source('components/invites.css');
        expect(css).toContain('overflow-wrap: anywhere'); expect(css).toContain('white-space: pre-wrap');
        expect(css).toContain('user-select: text'); expect(css).toContain('flex-wrap: wrap'); expect(css).toContain('min-width: 0');
        expect(css).not.toMatch(/min-width:\s*\d+px|width:\s*\d+px/);
        const shell = source('components/shell.css');
        expect(shell).toMatch(/\.together-grid \{[^}]*grid-template-columns: minmax\(0, 1fr\) minmax\(0, 1fr\)/);
        expect(shell).toMatch(/\.together-grid > \* \{[^}]*min-width: 0/);
    });
});
