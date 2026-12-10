import React, { isValidElement, useState, type ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { IdentityPanel, ProfilePanel, RelaysPanel, SocialSettings } from '../src/components/SocialSettings';
import { SocialFriends, lastSynced } from '../src/components/SocialFriends';
import { SignerApprovalBanner, SignerApprovalProvider } from '../src/components/SignerApprovalBanner';
import { FriendsContent, FriendAvatar } from '../src/components/Friends';
import { MockApi } from '../src/api/mock';
import { App } from '../src/App';
import { SettingsScreen } from '../src/screens/SettingsScreen';
import { PlayTogether } from '../src/screens/PlayTogetherScreen';
import { NavRail } from '../src/components/NavRail';
import type { Identity, PublishReport, SignerAuthRequest, SocialSnapshot } from '../src/api/types';

// Existing tests use server rendering. This small hook harness also exercises the
// actual form handlers and their state changes, without adding a DOM dependency.
const hooks = vi.hoisted(() => ({ states: [] as unknown[], cursor: 0, effects: [] as (() => void)[], enabled: false,
    effectCursor: 0, dependencies: [] as (readonly unknown[] | undefined)[], cleanups: [] as (void | (() => void))[], context: null as unknown }));
vi.mock('react', async importOriginal => {
    const actual = await importOriginal<typeof import('react')>();
    return { ...actual,
        useState: <T,>(initial: T | (() => T)) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = typeof initial === 'function' ? (initial as () => T)() : initial;
            return [hooks.states[index], (value: T | ((old: T) => T)) => { hooks.states[index] = typeof value === 'function' ? (value as (old: T) => T)(hooks.states[index] as T) : value; }];
        },
        useEffect: (effect: () => void | (() => void), dependencies?: readonly unknown[]) => {
            if (!hooks.enabled) return;
            const index = hooks.effectCursor++;
            const previous = hooks.dependencies[index];
            if (previous && dependencies && previous.length === dependencies.length && dependencies.every((value, i) => Object.is(value, previous[i]))) return;
            hooks.dependencies[index] = dependencies;
            hooks.effects.push(() => { hooks.cleanups[index]?.(); hooks.cleanups[index] = effect(); });
        },
        useRef: <T,>(value: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = { current: value };
            return hooks.states[index];
        }, useId: () => 'test-id',
        useContext: () => hooks.context,
        useCallback: <T,>(callback: T) => {
            const index = hooks.cursor++;
            if (!(index in hooks.states)) hooks.states[index] = callback;
            return hooks.states[index];
        },
    };
});
type Element = ReactElement<Record<string, unknown>>;
function elements(node: unknown): Element[] {
    if (Array.isArray(node)) return node.flatMap(elements);
    if (!isValidElement<Record<string, unknown>>(node)) return [];
    return [node, ...elements(node.props.children)];
}
function text(node: unknown): string {
    if (Array.isArray(node)) return node.map(text).join('');
    if (isValidElement<Record<string, unknown>>(node)) return text(node.props.children);
    return typeof node === 'string' || typeof node === 'number' ? String(node) : '';
}
const event = { preventDefault: () => {} };
const settle = async () => { for (let i = 0; i < 12; i++) await Promise.resolve(); };
function mount(component: () => React.ReactElement) {
    const render = () => {
        hooks.cursor = 0; hooks.effectCursor = 0; hooks.enabled = true;
        const root = component();
        const tree = (root.type as (props: unknown) => React.ReactElement)(root.props);
        hooks.enabled = false; hooks.effects.splice(0).forEach(effect => effect()); return tree;
    };
    let tree = render();
    // Labelled fields first, then unlabelled inputs named by aria-label.
    const field = (name: string) => {
        const label = elements(tree).find(el => el.type === 'label' && text(el) === name);
        return label ? elements(label).find(el => el.type === 'input' || el.type === 'textarea')
            : elements(tree).find(el => (el.type === 'input' || el.type === 'textarea') && el.props['aria-label'] === name);
    };
    return {
        render: () => { tree = render(); return tree; },
        html: () => renderToStaticMarkup(tree),
        // Exact text first; choice buttons are named by their title followed by a hint.
        click: (name: string) => {
            const buttons = elements(tree).filter(el => el.type === 'button');
            const button = buttons.find(el => text(el) === name) ?? buttons.find(el => text(el).startsWith(name));
            expect(button, name).toBeDefined(); (button!.props.onClick as () => void)();
        },
        change: (name: string, value: string) => {
            const input = field(name);
            expect(input, name).toBeDefined(); (input!.props.onChange as (e: unknown) => void)({ target: { value } });
        },
        input: (name: string) => field(name)!,
        check: (name: string, checked: boolean) => {
            const label = elements(tree).find(el => el.type === 'label' && text(el) === name);
            const input = elements(label).find(el => el.type === 'input')!;
            (input.props.onChange as (e: unknown) => void)({ target: { checked } });
        },
        button: (name: string) => elements(tree).find(el => el.type === 'button' && text(el) === name)!,
        submit: () => { const form = elements(tree).find(el => el.type === 'form')!; (form.props.onSubmit as (e: typeof event) => void)(event); },
        close: () => { const dialog = elements(tree).find(el => typeof el.type === 'function' && 'onClose' in el.props)!; (dialog.props.onClose as () => void)(); },
        unmount: () => hooks.cleanups.forEach(cleanup => cleanup?.()),
    };
}
let mounted: ReturnType<typeof mount> | undefined;
type ReportProps = { report: PublishReport | null; setReport: (report: PublishReport | null) => void };
// Profile and relay reports are owned by SocialSettings; this stands in for it.
function withReport<P extends ReportProps>(Panel: (props: P) => React.ReactElement, props: Omit<P, keyof ReportProps>) {
    return mount(() => React.createElement(function Reported() {
        const [report, setReport] = useState<PublishReport | null>(null);
        return Panel({ ...props, report, setReport } as P);
    }));
}
beforeEach(() => { hooks.states = []; hooks.cursor = 0; hooks.effects = []; hooks.enabled = false; hooks.effectCursor = 0; hooks.dependencies = []; hooks.cleanups = []; hooks.context = null; });
afterEach(() => { mounted?.unmount(); mounted = undefined; vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const local: Identity = { kind: 'local', pubkey: 'owner', npub: 'npub1exampleowner' };
const remote: Identity = { ...local, kind: 'remote' };
const snapshot: SocialSnapshot = { owner: 'owner', ownProfile: null, relays: [], contacts: [{ pubkey: 'friend', npub: 'npub1examplefriend', petname: 'Nickname', relayHint: null, profile: { name: 'Name', displayName: 'Display', about: null, nip05: 'friend@example.test' }, followsMe: true }], followers: [], syncedAt: null, relayListPublished: false, privateOnly: false };
const privateRelayMessage = 'This would publish text that mentions one of your private relays, so nothing was sent. Remove that text with another Nostr app, or mark the relay public.';
describe('identity forms', () => {
    it.each(['success', 'failure'] as const)('connects a signer, waits for approval and clears the field on %s', async outcome => {
        const api = new MockApi(0); await api.removeIdentity(true);
        let resolve: (identity: Identity) => void = () => {};
        let reject: (error: unknown) => void = () => {};
        const connect = vi.spyOn(api, 'connectRemoteSigner').mockImplementation(() => new Promise((done, fail) => { resolve = done; reject = fail; }));
        const changed = vi.fn();
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed }));
        mounted.click('Use a signer app'); mounted.render();
        const label = 'Connection string (bunker://...)';
        expect(mounted.input(label).props).toMatchObject({ type: 'password', autoComplete: 'off', spellCheck: false });
        expect(mounted.html()).toContain('Copy it from nsec.app, Amber or your bunker.');
        expect(mounted.html()).toContain('>Connect</button>');
        mounted.change(label, 'bunker://example'); mounted.render(); mounted.submit(); mounted.render();
        expect(connect).toHaveBeenCalledExactlyOnceWith('bunker://example');
        expect(mounted.html()).toContain('Waiting for approval in your signer app...');
        expect(mounted.input(label).props.value).toBe('');
        expect(hooks.states).not.toContain('bunker://example');
        if (outcome === 'success') resolve(remote); else reject('REMOTE_SIGNER_REJECTED: detail');
        await settle(); mounted.render();
        expect(hooks.states).not.toContain('bunker://example');
        if (outcome === 'success') {
            expect(changed).toHaveBeenCalledOnce(); mounted.click('Use a signer app'); mounted.render();
        }
        else {
            expect(changed).not.toHaveBeenCalled();
            expect(mounted.html()).toContain('Your signer app refused the request, so nothing was changed.');
        }
        expect(mounted.input(label).props.value).toBe('');
    });
    it('labels a remote identity, hides backup and explains signer revocation', () => {
        const api = new MockApi(0);
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: remote, changed: () => {} }));
        expect(mounted.html()).toContain('Signer app');
        expect(mounted.html()).not.toContain('>Back up</button>');
        mounted.click('Remove'); mounted.render();
        expect(mounted.html()).toContain('Also revoke nosblox in your signer app.');
    });
    it('creates an identity and prompts for backup', async () => {
        const api = new MockApi(0); await api.removeIdentity(true);
        const create = vi.spyOn(api, 'createIdentity'); const changed = vi.fn();
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed }));
        for (const action of ['Create new', 'Import key', 'Restore backup', 'Watch an npub']) expect(mounted.html()).toContain(action);
        mounted.click('Create new'); await settle(); mounted.render();
        expect(create).toHaveBeenCalledOnce(); expect(changed).toHaveBeenCalledOnce();
        expect(mounted.html()).toContain('Back up your new identity now.');
    });
    it.each(['import', 'restore', 'watch'] as const)('%s calls its API and clears submitted secrets', async mode => {
        const api = new MockApi(0); await api.removeIdentity(true);
        const method = mode === 'import' ? 'importIdentity' : mode === 'restore' ? 'importEncryptedIdentity' : 'watchIdentity';
        const call = vi.spyOn(api, method);
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed: () => {} }));
        mounted.click(mode === 'import' ? 'Import key' : mode === 'restore' ? 'Restore backup' : 'Watch an npub'); mounted.render();
        const label = mode === 'import' ? 'Secret key (nsec or hex)' : mode === 'restore' ? 'Backup (ncryptsec)' : 'Public key (npub)';
        const value = mode === 'import' ? 'nsec1example' : mode === 'restore' ? 'ncryptsec1example' : 'npub1example';
        mounted.change(label, value);
        if (mode === 'restore') mounted.change('Password', 'example-password');
        mounted.render(); expect(mounted.input(label).props).toMatchObject({ autoComplete: 'off', spellCheck: false });
        if (mode !== 'watch') expect(mounted.input(label).props.type).toBe('password');
        mounted.submit(); await settle(); mounted.render();
        expect(call).toHaveBeenCalledWith(...(mode === 'restore' ? [value, 'example-password'] : [value]));
        expect(hooks.states).not.toContain(value); expect(hooks.states).not.toContain('example-password');
    });
    it('clears secret and password after a failed restore', async () => {
        const api = new MockApi(0); await api.removeIdentity(true);
        vi.spyOn(api, 'importEncryptedIdentity').mockRejectedValue(new Error('INVALID_PASSWORD: detail'));
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: null, changed: () => {} }));
        mounted.click('Restore backup'); mounted.render(); mounted.change('Backup (ncryptsec)', 'ncryptsec1example'); mounted.change('Password', 'example-password'); mounted.render();
        mounted.submit(); await settle(); mounted.render();
        expect(mounted.input('Backup (ncryptsec)').props.value).toBe(''); expect(mounted.input('Password').props.value).toBe('');
        expect(mounted.html()).toContain('Wrong password, or the password is too short (8 characters minimum).');
    });
    it('blocks mismatched and short backup passwords and clears them', async () => {
        const api = new MockApi(0); const backup = vi.spyOn(api, 'exportIdentityBackup');
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: local, changed: () => {} }));
        mounted.click('Back up'); mounted.render(); mounted.change('Password', 'example-password'); mounted.change('Repeat password', 'different-password'); mounted.render();
        mounted.submit(); await settle(); mounted.render();
        expect(backup).not.toHaveBeenCalled(); expect(mounted.html()).toContain('Passwords must match.');
        expect(mounted.input('Password').props.value).toBe('');
        mounted.change('Password', 'short'); mounted.change('Repeat password', 'short'); mounted.render(); mounted.submit(); await settle(); mounted.render();
        expect(backup).not.toHaveBeenCalled(); expect(mounted.html()).toContain('Use at least 8 characters.');
    });
    it('exports once, clears passwords and clears the exported backup on close', async () => {
        const api = new MockApi(0); const backup = vi.spyOn(api, 'exportIdentityBackup');
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: local, changed: () => {} }));
        mounted.click('Back up'); mounted.render(); mounted.change('Password', 'example-password'); mounted.change('Repeat password', 'example-password'); mounted.render();
        mounted.submit(); await settle(); mounted.render();
        expect(backup).toHaveBeenCalledExactlyOnceWith('example-password');
        expect(hooks.states).not.toContain('example-password');
        expect(mounted.html()).toContain('Anyone with this backup and its password controls your identity. Store it offline.');
        mounted.close(); mounted.render(); expect(hooks.states).not.toContain('ncryptsec1examplebackuponlynotarealkey');
        mounted.click('Back up'); mounted.render(); expect(mounted.html()).not.toContain('ncryptsec1examplebackuponlynotarealkey');
    });
    it('discards a backup that finishes after its dialog closes', async () => {
        const api = new MockApi(0);
        let resolve: (backup: string) => void = () => {};
        vi.spyOn(api, 'exportIdentityBackup').mockImplementation(() => new Promise(done => { resolve = done; }));
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: local, changed: () => {} }));
        mounted.click('Back up'); mounted.render(); mounted.change('Password', 'example-password'); mounted.change('Repeat password', 'example-password'); mounted.render();
        mounted.submit(); mounted.render(); mounted.close(); mounted.render();
        resolve('ncryptsec1example'); await settle(); mounted.render();
        expect(hooks.states).not.toContain('ncryptsec1example'); expect(hooks.states).not.toContain('example-password');
        mounted.click('Back up'); mounted.render(); expect(mounted.html()).not.toContain('ncryptsec1example');
    });
    it('removes only after confirmation and labels watch-only identities', async () => {
        const api = new MockApi(0); const remove = vi.spyOn(api, 'removeIdentity');
        mounted = mount(() => React.createElement(IdentityPanel, { api, identity: { ...local, kind: 'read-only' }, changed: () => {} }));
        expect(mounted.html()).toContain('Watch-only'); expect(mounted.html()).not.toContain('>Back up</button>');
        mounted.click('Remove'); mounted.render(); expect(remove).not.toHaveBeenCalled();
        expect(mounted.html()).toContain('Removing deletes the key from this PC. Without a backup it is lost forever.');
        mounted.submit(); await settle(); expect(remove).toHaveBeenCalledExactlyOnceWith(true);
    });
    it('loads identity settings without an identity', async () => {
        const api = new MockApi(0); await api.removeIdentity(true); const saved = vi.fn();
        mounted = mount(() => React.createElement(SocialSettings, { api, revision: 0, saved })); await settle(); mounted.render();
        expect(mounted.html()).toContain('Create new');
    });
});
describe('friends panel', () => {
    it.each(['follow', 'unfollow'] as const)('shows remote controls and approval text while %s waits', async action => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue(remote);
        vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        vi.spyOn(api, 'syncSocial').mockResolvedValue({ snapshot, answered: [], failed: [] });
        let resolve: (report: PublishReport & { offlineUndelivered: [] }) => void = () => {};
        const call = vi.spyOn(api, action).mockImplementation(() => new Promise<PublishReport & { offlineUndelivered: [] }>(done => { resolve = done; }));
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed: () => {} }));
        await settle(); mounted.render();
        expect(mounted.html()).toContain('Add friend'); expect(mounted.html()).toContain('Unfollow');
        expect(mounted.html()).not.toContain('Watch-only');
        if (action === 'follow') {
            mounted.click('Add friend'); mounted.render();
            mounted.change('Add friend (npub/nprofile)', 'npub1example'); mounted.render(); mounted.submit();
        }
        else { mounted.click('Unfollow'); mounted.render(); mounted.click('Confirm unfollow'); }
        mounted.render();
        expect(mounted.html()).toContain('Approve in your signer app...'); expect(call).toHaveBeenCalledOnce();
        resolve({ snapshot, acceptedBy: [], rejectedBy: [], offlineUndelivered: [] }); await settle(); mounted.render();
        expect(mounted.html()).not.toContain('Approve in your signer app...');
    });
    async function friends() {
        const api = new MockApi(0);
        const get = vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        const sync = vi.spyOn(api, 'syncSocial').mockResolvedValue({ snapshot, answered: [], failed: [] });
        const changed = vi.fn();
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed }));
        await settle(); mounted.render(); return { api, get, sync, changed };
    }
    it('loads cached contacts then syncs once and renders unverified claims, offline until a status arrives', async () => {
        const { get, sync } = await friends();
        expect(get).toHaveBeenCalledOnce(); expect(sync).toHaveBeenCalledOnce();
        expect(get.mock.invocationCallOrder[0]).toBeLessThan(sync.mock.invocationCallOrder[0]!);
        expect(mounted!.html()).toContain('Display'); expect(mounted!.html()).toContain('claims friend@example.test');
        expect(mounted!.html()).not.toMatch(/verified|unknown/i); expect(mounted!.html()).toContain('presence-dot presence-offline');
        expect(mounted!.html()).toContain('Not synced yet');
    });
    it('adds with an optional nickname and confirms unfollow', async () => {
        const { api } = await friends();
        const follow = vi.spyOn(api, 'follow').mockResolvedValue({ snapshot, acceptedBy: [], rejectedBy: [] });
        const unfollow = vi.spyOn(api, 'unfollow').mockResolvedValue({ snapshot, acceptedBy: [], rejectedBy: [], offlineUndelivered: [] });
        mounted!.click('Add friend'); mounted!.render();
        mounted!.change('Add friend (npub/nprofile)', 'npub1example'); mounted!.change('Nickname (optional)', 'Buddy'); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(follow).toHaveBeenCalledExactlyOnceWith('npub1example', 'Buddy');
        mounted!.click('Unfollow'); mounted!.render(); expect(unfollow).not.toHaveBeenCalled();
        mounted!.click('Confirm unfollow'); await settle(); expect(unfollow).toHaveBeenCalledExactlyOnceWith('friend');
    });
    it('loads watch-only identity with the snapshot and hides follow controls', async () => {
        const api = new MockApi(0);
        const identity = vi.spyOn(api, 'getIdentity').mockResolvedValue({ ...local, kind: 'read-only' });
        vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        const sync = vi.spyOn(api, 'syncSocial').mockResolvedValue({ snapshot, answered: [], failed: [] });
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings: () => {}, changed: () => {} }));
        await settle(); mounted.render();
        expect(identity).toHaveBeenCalledOnce(); expect(sync).toHaveBeenCalledOnce();
        expect(mounted.html()).toContain('Display');
        expect(mounted.html()).toContain('Watch-only: you can&#x27;t change this list from nosblox.');
        expect(mounted.html()).not.toContain('Add friend'); expect(mounted.html()).not.toContain('Unfollow');
        mounted.click('Sync'); await settle(); expect(sync).toHaveBeenCalledTimes(2);
    });
    it('clears a previous form error when opening the unfollow dialog', async () => {
        const { api } = await friends();
        vi.spyOn(api, 'follow').mockRejectedValue('SELF_FOLLOW: detail');
        mounted!.click('Add friend'); mounted!.render();
        mounted!.change('Add friend (npub/nprofile)', local.npub); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('That&#x27;s your own key.');
        mounted!.click('Unfollow'); mounted!.render();
        expect(mounted!.html()).toContain('Unfollow friend'); expect(mounted!.html()).not.toContain('That&#x27;s your own key.');
        expect(mounted!.html()).not.toContain('role="alert"');
    });
    it('shows plain errors and retains cached friends when sync fails', async () => {
        const { api, sync } = await friends();
        vi.spyOn(api, 'follow').mockRejectedValue('FOLLOWS_UNKNOWN: detail');
        mounted!.click('Add friend'); mounted!.render();
        mounted!.change('Add friend (npub/nprofile)', 'npub1example'); mounted!.render(); mounted!.submit(); await settle(); mounted!.render();
        expect(mounted!.html()).toContain("Couldn&#x27;t confirm your current friends list with any relay, so nothing was changed. Try again.");
        sync.mockRejectedValue('RELAY_UNREACHABLE: detail'); mounted!.click('Sync'); await settle(); mounted!.render();
        expect(mounted!.html()).toContain("Couldn&#x27;t reach any relay."); expect(mounted!.html()).toContain('Display');
    });
    it.each(['follow', 'unfollow'] as const)('shows the private relay refusal for %s without changing friends', async action => {
        const { api, changed } = await friends();
        changed.mockClear(); // The initial successful sync already refreshed the header.
        const call = vi.spyOn(api, action).mockRejectedValue('PRIVATE_RELAY_MENTIONED: backend detail');
        if (action === 'follow') {
            mounted!.click('Add friend'); mounted!.render();
            mounted!.change('Add friend (npub/nprofile)', 'npub1example'); mounted!.render(); mounted!.submit();
        } else {
            mounted!.click('Unfollow'); mounted!.render(); mounted!.click('Confirm unfollow');
        }
        await settle(); mounted!.render();
        expect(call).toHaveBeenCalledOnce(); expect(changed).not.toHaveBeenCalled();
        expect(mounted!.html()).toContain(privateRelayMessage);
        expect(mounted!.html()).toContain('role="alert"'); expect(mounted!.html()).toContain('Display');
        expect(mounted!.html()).not.toContain('backend detail');
    });
    it('links to Settings and skips sync without an identity', async () => {
        const api = new MockApi(0); await api.removeIdentity(true); const sync = vi.spyOn(api, 'syncSocial'); const settings = vi.fn();
        mounted = mount(() => React.createElement(SocialFriends, { api, revision: 0, settings, changed: () => {} })); await settle(); mounted.render();
        expect(sync).not.toHaveBeenCalled(); expect(mounted.html()).toContain('Add a Nostr identity to see your friends.');
        mounted.click('Open Settings'); expect(settings).toHaveBeenCalledOnce();
    });
    it('formats relative sync times', () => {
        expect(lastSynced(null)).toBe('Not synced yet'); expect(lastSynced(100, 100_000)).toBe('Last synced just now');
        expect(lastSynced(100, 160_000)).toBe('Last synced 1 minute ago');
        expect(lastSynced(100, 3_700_000)).toBe('Last synced 1 hour ago');
    });
    it('renders unknown friends without a presence label or ring class', () => {
        const friend = { id: 'f', name: 'Friend', npub: 'npub1example', presence: 'unknown', activity: '' } as const;
        const html = renderToStaticMarkup(React.createElement(FriendsContent, { friends: [friend], open: () => {} }));
        expect(html).not.toContain('unknown'); expect(html).not.toContain('class="what"');
        expect(renderToStaticMarkup(React.createElement(FriendAvatar, { friend }))).not.toContain('presence-');
    });
});
describe('profile and relay forms', () => {
    it.each(['local', 'remote', 'read-only'] as const)('explains private-only signer routing for %s', kind => {
        mounted = withReport(RelaysPanel, { api: new MockApi(0), initial: [{ url: 'wss://private.test', read: true, write: true, private: true }], privateOnly: true, remote: kind === 'remote', changed: () => {} });
        expect(mounted.html()).toContain('Private only: nosblox contacts only your private relays.');
        expect(mounted.html().includes("Your signer app&#x27;s relay is still used for signing.")).toBe(kind === 'remote');
    });
    it.each(['profile', 'relays'] as const)('shows the private relay refusal in the %s panel and keeps edits', async panel => {
        const api = new MockApi(0); const changed = vi.fn();
        const call = vi.spyOn(api, panel === 'profile' ? 'updateProfile' : 'setRelays').mockRejectedValue(new Error('PRIVATE_RELAY_MENTIONED: backend detail'));
        const label = panel === 'profile' ? 'Name' : 'Relay 1 URL';
        const edited = panel === 'profile' ? 'New name' : 'wss://changed.test';
        mounted = panel === 'profile'
            ? withReport(ProfilePanel, { api, profile: { name: 'Old name', displayName: null, about: null, nip05: null }, changed })
            : withReport(RelaysPanel, { api, initial: [{ url: 'wss://public.test', read: true, write: true }], changed });
        mounted.change(label, edited); mounted.render(); mounted.submit(); await settle(); mounted.render();
        expect(call).toHaveBeenCalledOnce(); expect(changed).not.toHaveBeenCalled();
        expect(mounted.input(label).props.value).toBe(edited);
        expect(mounted.html()).toContain(privateRelayMessage); expect(mounted.html()).toContain('role="alert"');
        expect(mounted.html()).not.toContain('backend detail');
    });
    it('shows private-only mode from the saved snapshot and clears it after a public save', async () => {
        const api = new MockApi(0);
        const privateRelay = { url: 'wss://private.test', read: true, write: true, private: true, plaintextConfirmed: false };
        const saved = await api.setRelays([privateRelay]);
        mounted = mount(() => React.createElement(SocialSettings, { api, revision: 0, saved: () => {} }));
        await settle(); mounted.render();
        const notice = 'Private only: nosblox contacts only your private relays.';
        expect(mounted.html()).toContain(notice);
        mounted.unmount(); hooks.states = []; hooks.effects = [];
        mounted = withReport(RelaysPanel, { api, initial: saved.snapshot.relays, privateOnly: saved.snapshot.privateOnly, changed: () => {} });
        mounted.check("Private — don't publish", false); mounted.render();
        expect(mounted.html()).toContain(notice);
        vi.spyOn(api, 'setRelays').mockRejectedValueOnce(new Error('PUBLISH_FAILED:'));
        mounted.submit(); mounted.render(); expect(mounted.html()).toContain(notice);
        await settle(); mounted.render(); expect(mounted.html()).toContain(notice);
        mounted.submit(); await settle(); mounted.render();
        expect(mounted.html()).not.toContain(notice);
        expect((await api.getSocial())?.privateOnly).toBe(false);
        mounted.check("Private — don't publish", true); mounted.render();
        expect(mounted.html()).not.toContain(notice);
        mounted.submit(); await settle(); mounted.render();
        expect(mounted.html()).toContain(notice);
        expect((await api.getSocial())?.relays).toEqual([privateRelay]);
    });
    it('requires LAN warning consent, marks private, and resets consent on URL changes', async () => {
        const api = new MockApi(0); const set = vi.spyOn(api, 'setRelays');
        mounted = withReport(RelaysPanel, { api, initial: [{ url: 'ws://192.168.1.10', read: true, write: true }], changed: () => {} });
        expect(mounted.html()).toContain('This relay is unencrypted. Anyone on your network can read what passes through it. Use it only on a network you trust.');
        expect(mounted.input('I understand').props.required).toBe(true);
        expect(mounted.button('Save relays').props.disabled).toBe(true);
        mounted.submit(); await settle(); expect(set).not.toHaveBeenCalled();
        mounted.check("Private — don't publish", true); mounted.render();
        expect(mounted.button('Save relays').props.disabled).toBe(true);
        mounted.check("Private — don't publish", false); mounted.render();
        mounted.check('I understand', true); mounted.render();
        expect(mounted.input("Private — don't publish").props.checked).toBe(true);
        expect(mounted.html()).toContain('>Private</span>');
        expect(mounted.button('Save relays').props.disabled).toBe(false);
        mounted.submit(); await settle(); mounted.render();
        expect(set).toHaveBeenCalledExactlyOnceWith([{ url: 'ws://192.168.1.10', read: true, write: true, private: true, plaintextConfirmed: true }]);
        mounted.change('Relay 1 URL', 'ws://10.0.0.2'); mounted.render();
        expect(mounted.input('I understand').props.checked).toBe(false);
        expect(mounted.button('Save relays').props.disabled).toBe(true);
        mounted.check('I understand', true); mounted.render();
        mounted.check("Private — don't publish", false); mounted.render();
        expect(mounted.input('I understand').props.checked).toBe(false);
        expect(mounted.button('Save relays').props.disabled).toBe(true);
    });
    it.each(['ws://relay.lan', 'ws://100.64.0.1', 'ws://[fc00::1]', 'ws://8.8.8.8', 'ws://127.0.0.1'])('rejects non-D5 plaintext %s without offering confirmation', async url => {
        const api = new MockApi(0); const set = vi.spyOn(api, 'setRelays');
        mounted = withReport(RelaysPanel, { api, initial: [{ url, read: true, write: true, private: true, plaintextConfirmed: true }], changed: () => {} });
        expect(mounted.html()).toContain('Use a valid secure relay address starting with wss://.');
        expect(mounted.html()).not.toContain('I understand');
        expect(mounted.button('Save relays').props.disabled).toBe(true);
        mounted.submit(); await settle(); expect(set).not.toHaveBeenCalled();
    });
    it('marks secure relays private and saves them without a plaintext warning', async () => {
        const api = new MockApi(0); const set = vi.spyOn(api, 'setRelays');
        mounted = withReport(RelaysPanel, { api, initial: [{ url: 'wss://private.test', read: true, write: true }], changed: () => {} });
        mounted.check("Private — don't publish", true); mounted.render();
        expect(mounted.html()).toContain('>Private</span>');
        expect(mounted.html()).not.toContain('I understand');
        mounted.submit(); await settle(); expect(set).toHaveBeenCalledOnce();
    });
    it('loads confirmed private LAN relays and keeps consent for flag edits', () => {
        const api = new MockApi(0);
        mounted = withReport(RelaysPanel, { api, initial: [{ url: 'ws://[fe80::1]', read: true, write: true, private: true, plaintextConfirmed: true }], changed: () => {} });
        expect(mounted.input('I understand').props.checked).toBe(true);
        expect(mounted.html()).toContain('>Private</span>');
        expect(mounted.button('Save relays').props.disabled).toBe(true);
        mounted.check('Write', false); mounted.render();
        expect(mounted.input('I understand').props.checked).toBe(true);
        expect(mounted.button('Save relays').props.disabled).toBe(false);
    });
    it.each(['remote', 'read-only'] as const)('shows profile for signing identities and relays for %s', async kind => {
        const api = new MockApi(0);
        vi.spyOn(api, 'getIdentity').mockResolvedValue({ ...local, kind });
        vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        mounted = mount(() => React.createElement(SocialSettings, { api, revision: 0, saved: () => {} }));
        await settle();
        const tree = mounted.render();
        const profile = elements(tree).find(el => el.type === ProfilePanel);
        expect(Boolean(profile)).toBe(kind === 'remote');
        if (profile) expect(profile.props.remote).toBe(true);
        expect(elements(tree).find(el => el.type === RelaysPanel)!.props.remote).toBe(kind === 'remote');
    });
    it.each(['profile', 'relays'] as const)('asks for signer approval during remote %s save', async panel => {
        const api = new MockApi(0);
        let resolve: (report: PublishReport) => void = () => {};
        vi.spyOn(api, panel === 'profile' ? 'updateProfile' : 'setRelays').mockImplementation(() => new Promise<PublishReport>(done => { resolve = done; }));
        mounted = panel === 'profile'
            ? withReport(ProfilePanel, { api, profile: null, changed: () => {}, remote: true })
            : withReport(RelaysPanel, { api, initial: [], changed: () => {}, remote: true });
        mounted.submit(); mounted.render();
        expect(mounted.html()).toContain('Approve in your signer app...');
        resolve({ snapshot, acceptedBy: [], rejectedBy: [] }); await settle(); mounted.render();
        expect(mounted.html()).not.toContain('Approve in your signer app...');
    });
    it('replaces saved relay rows with the normalized and deduplicated snapshot', async () => {
        const api = new MockApi(0); const relays = [{ url: ' WSS://EXAMPLE.TEST/ ', read: true, write: false }, { url: 'wss://example.test', read: false, write: true }];
        const normalized = [{ url: 'wss://example.test', read: true, write: true }];
        const set = vi.spyOn(api, 'setRelays').mockResolvedValue({ snapshot: { ...snapshot, relays: normalized }, acceptedBy: [], rejectedBy: [] });
        mounted = withReport(RelaysPanel, { api, initial: relays, changed: () => {} });
        mounted.submit(); await settle(); mounted.render();
        expect(set).toHaveBeenCalledExactlyOnceWith(relays);
        expect(mounted.input('Relay 1 URL').props.value).toBe('wss://example.test');
        expect(mounted.html()).not.toContain('Relay 2 URL');
        expect(elements(mounted.render()).filter(el => el.type === 'input' && el.props.type === 'checkbox').map(el => el.props.checked)).toEqual([true, true, false]);
    });
    it('reloads cached settings on revision changes and keys the relay panel by its latest relays', async () => {
        const api = new MockApi(0); const identity = vi.spyOn(api, 'getIdentity');
        const cached = vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot); const sync = vi.spyOn(api, 'syncSocial');
        let revision = 0;
        mounted = mount(() => React.createElement(SocialSettings, { api, revision, saved: () => {} })); await settle();
        const first = elements(mounted.render()).find(el => el.type === RelaysPanel)!;
        expect(first.key).toBe(JSON.stringify(snapshot.relays));
        const relays = [{ url: 'wss://synced.example.test', read: true, write: true }];
        cached.mockResolvedValue({ ...snapshot, relays }); revision++;
        mounted.render(); await settle();
        const next = elements(mounted.render()).find(el => el.type === RelaysPanel)!;
        expect(next.props.initial).toEqual(relays); expect(next.key).toBe(JSON.stringify(relays)); expect(next.key).not.toBe(first.key);
        expect(identity).toHaveBeenCalledTimes(2); expect(cached).toHaveBeenCalledTimes(2); expect(sync).not.toHaveBeenCalled();
    });
    it('only reads the social snapshot for the current Profile load', async () => {
        const api = new MockApi(0);
        const currentIdentity = await api.getIdentity();
        let resolveOld!: (value: typeof currentIdentity) => void;
        const oldIdentity = new Promise<typeof currentIdentity>(resolve => { resolveOld = resolve; });
        vi.spyOn(api, 'getIdentity').mockReturnValueOnce(oldIdentity).mockResolvedValue(currentIdentity);
        const cached = vi.spyOn(api, 'getSocial').mockResolvedValue(snapshot);
        let revision = 0;
        mounted = mount(() => React.createElement(SocialSettings, { api, revision, saved: () => {} }));
        revision++;
        mounted.render();
        await settle();
        expect(cached).toHaveBeenCalledTimes(1);
        resolveOld(currentIdentity);
        await settle();
        expect(cached).toHaveBeenCalledTimes(1);
    });
    it('passes friend sync revisions from Play together through App and the Profile screen to SocialSettings', async () => {
        vi.stubGlobal('window', { addEventListener: () => {}, removeEventListener: () => {} });
        const api = new MockApi(0);
        mounted = mount(() => React.createElement(App, { api, scenarios: api, initial: { page: 'together', packageId: 'skycraft', scenario: 'fresh', review: 'normal', modal: null } }));
        await settle();
        const tree = mounted.render();
        const together = elements(tree).find(el => el.type === PlayTogether)!;
        (together.props.changed as () => void)();
        const rail = elements(mounted.render()).find(el => el.type === NavRail)!;
        (rail.props.navigate as (page: string) => void)('profile');
        const screen = elements(mounted.render()).find(el => el.type === SettingsScreen)!;
        expect(screen.props.revision).toBe(1);
        const settings = SettingsScreen(screen.props as Parameters<typeof SettingsScreen>[0]);
        expect(elements(settings).find(el => el.type === SocialSettings)!.props.revision).toBe(1);
    });
    it('sends only changed fields, including empty text to clear', async () => {
        const api = new MockApi(0); const update = vi.spyOn(api, 'updateProfile');
        mounted = withReport(ProfilePanel, { api, profile: { name: 'Name', displayName: 'Display', about: 'About', nip05: null }, changed: () => {} });
        mounted.change('Display name', ''); mounted.render(); mounted.submit(); await settle(); mounted.render();
        expect(update).toHaveBeenCalledExactlyOnceWith({ displayName: '' });
        mounted.change('About', 'New about'); mounted.render(); mounted.submit(); await settle();
        expect(update).toHaveBeenLastCalledWith({ about: 'New about' });
    });
    it('edits relays and shows accepted and rejected results', async () => {
        const api = new MockApi(0); const relays = [{ url: 'wss://example.test', read: true, write: true }];
        const set = vi.spyOn(api, 'setRelays').mockResolvedValue({ snapshot: { ...snapshot, relays: [{ ...relays[0]!, url: 'wss://changed.test' }] }, acceptedBy: ['wss://accepted.test'], rejectedBy: [{ url: 'wss://rejected.test', error: 'PUBLISH_FAILED: detail' }] });
        mounted = withReport(RelaysPanel, { api, initial: relays, changed: () => {} });
        mounted.change('Relay 1 URL', 'wss://changed.test'); mounted.render(); mounted.submit(); await settle(); mounted.render();
        expect(set).toHaveBeenCalledWith([{ ...relays[0], url: 'wss://changed.test' }]);
        expect(mounted.html()).toContain('Saved to 1 of 2 relays.'); expect(mounted.html()).toContain('rejected.test: ');
        mounted.click('Add relay'); mounted.render(); expect(mounted.html()).toContain('Relay 2 URL');
    });
});

describe('signer approval banner', () => {
    function ApprovalPreview({ api }: { api: MockApi }) {
        const provider = SignerApprovalProvider({ api, children: null });
        hooks.context = provider.props.value;
        return SignerApprovalBanner({});
    }
    async function banner() {
        const api = new MockApi(0);
        let receive: (request: SignerAuthRequest) => void = () => {};
        const stop = vi.fn();
        const subscribe = vi.spyOn(api, 'onSignerAuthUrl').mockImplementation(async handler => { receive = handler; return stop; });
        const open = vi.spyOn(api, 'openSignerAuthUrl').mockResolvedValue(undefined);
        mounted = mount(() => React.createElement(ApprovalPreview, { api })); await settle();
        const request = { host: 'signer.example.test', url: 'https://signer.example.test/approve' };
        receive(request); mounted.render();
        return { api, receive, stop, subscribe, open, request };
    }
    it('renders the host, opens only on click, dismisses and unsubscribes', async () => {
        const { stop, subscribe, open, request } = await banner();
        expect(subscribe).toHaveBeenCalledOnce(); expect(open).not.toHaveBeenCalled();
        expect(mounted!.html()).toContain('Your signer app asks you to approve in your browser (signer.example.test).');
        mounted!.click('Open'); await settle(); mounted!.render();
        expect(open).toHaveBeenCalledExactlyOnceWith(request.url);
        mounted!.click('Dismiss'); mounted!.render(); expect(mounted!.html()).toBe('');
        mounted!.unmount(); expect(stop).toHaveBeenCalledOnce(); mounted = undefined;
    });
    it('replaces an older request and opens the newest URL', async () => {
        const { receive, open } = await banner();
        receive({ host: 'new.example.test', url: 'https://new.example.test/approve' }); mounted!.render();
        expect(mounted!.html()).toContain('new.example.test'); expect(mounted!.html()).not.toContain('signer.example.test');
        mounted!.click('Open'); await settle(); expect(open).toHaveBeenCalledExactlyOnceWith('https://new.example.test/approve');
    });
    it('shows plain open errors and clears them for a newer request', async () => {
        const { receive, open } = await banner();
        open.mockRejectedValue('REMOTE_SIGNER_REJECTED: detail');
        mounted!.click('Open'); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('Your signer app refused the request, so nothing was changed.');
        receive({ host: 'new.example.test', url: 'https://new.example.test/approve' }); mounted!.render();
        expect(mounted!.html()).not.toContain('role="alert"');
    });
    it('ignores the result of an old open after a newer request arrives', async () => {
        const { receive, open } = await banner();
        let reject: (error: unknown) => void = () => {};
        open.mockImplementationOnce(() => new Promise((_, fail) => { reject = fail; }));
        mounted!.click('Open'); mounted!.render();
        receive({ host: 'new.example.test', url: 'https://new.example.test/approve' }); mounted!.render();
        reject('REMOTE_SIGNER_REJECTED: detail'); await settle(); mounted!.render();
        expect(mounted!.html()).toContain('new.example.test'); expect(mounted!.html()).not.toContain('role="alert"');
    });
    it('unsubscribes if listener registration finishes after unmount', async () => {
        const api = new MockApi(0); const stop = vi.fn();
        let resolve: (stop: () => void) => void = () => {};
        vi.spyOn(api, 'onSignerAuthUrl').mockImplementation(() => new Promise(done => { resolve = done; }));
        mounted = mount(() => React.createElement(ApprovalPreview, { api }));
        mounted.unmount(); resolve(stop); await settle();
        expect(stop).toHaveBeenCalledOnce(); mounted = undefined;
    });
    it('mounts once in App without a feature gate', () => {
        vi.stubGlobal('window', { addEventListener: () => {}, removeEventListener: () => {} });
        const api = new MockApi(0);
        mounted = mount(() => React.createElement(App, { api, scenarios: api }));
        expect(elements(mounted.render()).filter(el => el.type === SignerApprovalBanner)).toHaveLength(1);
        expect(elements(mounted.render()).filter(el => el.type === SignerApprovalProvider)).toHaveLength(1);
    });
});
