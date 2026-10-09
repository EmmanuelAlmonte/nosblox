import { defaultSettings, friendFixtures } from './fixtures';
import { relayUrlPolicy } from './relayUrls';
import type { Identity, IdentityKind, ProfileEdit, PublishReport, RelayEntry, SignerApi, SignerAuthRequest, SocialApi, SocialSnapshot, SyncReport } from './types';

// Fixed preview strings only. No keys are generated or saved.
const exampleIdentity: Identity = { kind: 'local', pubkey: 'example-owner', npub: 'npub1exampleidentityonlynotarealkey' };
const exampleSignerAuthUrl = 'https://signer.example.test/approve';
const emptyProfile = { name: null, displayName: null, about: null, nip05: null };
const clone = <T,>(value: T): T => structuredClone(value);
const fail = (code: string, message: string): never => { throw new Error(`${code}: ${message}`); };
const publicKeyValid = (key: string): boolean => /^(npub1|nprofile1).+/.test(key) || /^[a-fA-F0-9]{64}$/.test(key);
const passwordValid = (password: string) => { if ([...password].length < 8) fail('INVALID_PASSWORD', 'Use at least 8 characters.'); };
function freshSnapshot(owner: string): SocialSnapshot {
    return { owner, ownProfile: null, contacts: [], relays: defaultSettings.relays.map(host => ({ url: `wss://${host}`, read: true, write: true })), syncedAt: null, relayListPublished: false, privateOnly: false };
}
export class MockSocialApi implements SocialApi, SignerApi {
    private signerHandlers = new Set<(request: SignerAuthRequest) => void>();
    private signerAuthUrl: string | null = null;
    private identity: Identity | null = clone(exampleIdentity);
    private publishedRelays: RelayEntry[] | null = null;
    private snapshot: SocialSnapshot = {
        ...freshSnapshot(exampleIdentity.pubkey), ownProfile: { ...emptyProfile, displayName: 'Emma' },
        contacts: friendFixtures.map(friend => ({ pubkey: friend.id, npub: friend.npub, petname: null, relayHint: null, profile: { ...emptyProfile, displayName: friend.name } })),
    };
    private requireIdentity(signing = false): Identity {
        if (!this.identity) return fail('IDENTITY_MISSING', 'Add an identity first.');
        if (signing && this.identity.kind === 'read-only') return fail('IDENTITY_READ_ONLY', 'This identity is watch-only.');
        return this.identity;
    }
    private addIdentity(kind: IdentityKind, publicKey?: string): Identity {
        if (this.identity) return fail('IDENTITY_EXISTS', 'An identity is already present.');
        this.identity = { ...exampleIdentity, kind, ...(publicKey ? { pubkey: publicKey, npub: publicKey.startsWith('npub1') ? publicKey : exampleIdentity.npub } : {}) };
        this.snapshot = freshSnapshot(this.identity.pubkey);
        this.publishedRelays = null;
        return clone(this.identity);
    }
    private report(): PublishReport {
        return { snapshot: clone(this.snapshot), acceptedBy: this.snapshot.relays.filter(r => r.write).map(r => r.url), rejectedBy: [] };
    }
    async getIdentity(): Promise<Identity | null> { return clone(this.identity); }
    async createIdentity(): Promise<Identity> { return this.addIdentity('local'); }
    async importIdentity(secret: string): Promise<Identity> {
        if (!/^nsec1.+/.test(secret) && !/^[a-fA-F0-9]{64}$/.test(secret)) return fail('INVALID_KEY', 'That key is invalid.');
        return this.addIdentity('local');
    }
    async importEncryptedIdentity(ncryptsec: string, password: string): Promise<Identity> {
        passwordValid(password);
        if (!/^ncryptsec1.+/.test(ncryptsec)) return fail('INVALID_KEY', 'That backup is invalid.');
        return this.addIdentity('local');
    }
    async watchIdentity(publicKey: string): Promise<Identity> {
        if (!publicKeyValid(publicKey)) return fail('INVALID_KEY', 'That public key is invalid.');
        return this.addIdentity('read-only', publicKey);
    }
    async connectRemoteSigner(uri: string): Promise<Identity> {
        if (!uri.startsWith('bunker://')) return fail('INVALID_SIGNER_URI', 'Use a bunker connection string.');
        const identity = this.addIdentity('remote');
        const request = { host: 'signer.example.test', url: exampleSignerAuthUrl };
        this.signerAuthUrl = request.url;
        for (const handler of this.signerHandlers) handler({ ...request });
        return identity;
    }
    async onSignerAuthUrl(handler: (request: SignerAuthRequest) => void): Promise<() => void> {
        this.signerHandlers.add(handler);
        return () => { this.signerHandlers.delete(handler); };
    }
    async openSignerAuthUrl(url: string): Promise<void> {
        if (url !== this.signerAuthUrl) return fail('INTERNAL', 'That approval request is no longer current.');
    }
    async exportIdentityBackup(password: string): Promise<string> {
        if (this.requireIdentity().kind === 'remote') return fail('IDENTITY_REMOTE', 'Back up your key in your signer app.');
        this.requireIdentity(true); passwordValid(password);
        return 'ncryptsec1examplebackuponlynotarealkey';
    }
    async removeIdentity(confirmed: boolean): Promise<void> {
        if (!confirmed) return fail('INTERNAL', 'Confirm removal first.');
        this.identity = null; this.snapshot = freshSnapshot(''); this.signerAuthUrl = null;
        this.publishedRelays = null;
    }
    async getSocial(): Promise<SocialSnapshot | null> { return this.identity ? clone(this.snapshot) : null; }
    async syncSocial(): Promise<SyncReport> {
        this.requireIdentity(); this.snapshot.syncedAt = Math.floor(Date.now() / 1000);
        return { snapshot: clone(this.snapshot), answered: this.snapshot.relays.filter(r => r.read).map(r => r.url), failed: [] };
    }
    async follow(target: string, petname?: string): Promise<PublishReport> {
        const identity = this.requireIdentity(true);
        if (!publicKeyValid(target)) return fail('INVALID_KEY', 'That public key is invalid.');
        if (target === identity.npub || target === identity.pubkey) return fail('SELF_FOLLOW', 'That is your own key.');
        const existing = this.snapshot.contacts.find(c => c.npub === target || c.pubkey === target);
        if (existing) return { ...this.report(), acceptedBy: [] };
        this.snapshot.contacts.push({ pubkey: target, npub: target.startsWith('npub1') ? target : 'npub1examplecontactonly', petname: petname || null, relayHint: null, profile: null });
        return this.report();
    }
    async unfollow(pubkey: string): Promise<PublishReport> {
        this.requireIdentity(true);
        const before = this.snapshot.contacts.length;
        this.snapshot.contacts = this.snapshot.contacts.filter(c => c.pubkey !== pubkey);
        return { ...this.report(), ...(before === this.snapshot.contacts.length ? { acceptedBy: [] } : {}) };
    }
    async updateProfile(edit: ProfileEdit): Promise<PublishReport> {
        this.requireIdentity(true);
        for (const field of ['name', 'displayName', 'about'] as const) {
            const value = edit[field];
            if (value !== undefined && ([...value].length > (field === 'about' ? 500 : 64) || [...value].some(c => (c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127) && !(field === 'about' && c === '\n')))) return fail('PROFILE_INVALID', 'Check the profile text.');
        }
        const profile = { ...emptyProfile, ...this.snapshot.ownProfile };
        for (const field of ['name', 'displayName', 'about'] as const) if (edit[field] !== undefined) profile[field] = edit[field] || null;
        this.snapshot.ownProfile = profile;
        return this.report();
    }
    async setRelays(relays: RelayEntry[]): Promise<PublishReport> {
        this.requireIdentity();
        const merged: RelayEntry[] = [];
        for (const relay of relays) {
            const policy = relayUrlPolicy(relay.url);
            if (policy === 'invalid' || policy === 'lan-plaintext' && (!relay.private || !relay.plaintextConfirmed)) return fail('INVALID_RELAY_URL', 'Use a secure relay address.');
            if (!relay.read && !relay.write) continue;
            const parsed = new URL(relay.url.trim());
            const url = parsed.pathname === '/' ? parsed.href.slice(0, -1) : parsed.href;
            const existing = merged.find(r => r.url === url);
            if (existing) {
                existing.read ||= relay.read; existing.write ||= relay.write;
                existing.private ||= relay.private ?? false; existing.plaintextConfirmed ||= relay.plaintextConfirmed ?? false;
            }
            else merged.push({ ...relay, url });
        }
        const publicRelays = merged.filter(r => !r.private);
        if (!merged.length || merged.length > 16 || !merged.some(r => r.read) || !merged.some(r => r.write) || publicRelays.length > 0 && (!publicRelays.some(r => r.read) || !publicRelays.some(r => r.write))) return fail('INVALID_RELAY_LIST', 'Check the relay list.');
        const publishes = this.identity?.kind !== 'read-only' && publicRelays.length > 0;
        if (publishes) this.publishedRelays = clone(publicRelays);
        this.snapshot.privateOnly = publicRelays.length === 0;
        const base = this.snapshot.privateOnly ? [] : this.publishedRelays ?? publicRelays;
        const privateRelays = merged.filter(r => r.private);
        this.snapshot.relays = clone([...base.filter(r => !privateRelays.some(p => p.url === r.url)), ...privateRelays]);
        this.snapshot.relayListPublished ||= publishes;
        return { snapshot: clone(this.snapshot), acceptedBy: publishes ? this.snapshot.relays.filter(r => r.write).map(r => r.url) : [], rejectedBy: [] };
    }
}
