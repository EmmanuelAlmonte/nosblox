import { defaultSettings, friendFixtures } from './fixtures';
import { relayUrlPolicy } from './relayUrls';
import { MAX_PRESENCE_RECIPIENTS, type ContactPresence, type PresenceSetResult, type PresenceState, type PresenceView } from './types';
import type { Identity, IdentityKind, ProfileEdit, PublishReport, RelayEntry, SignerApi, SignerAuthRequest, SocialApi, SocialSnapshot, SyncReport, UnfollowReport } from './types';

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
    private presenceEnabled = false;
    private presenceShared: string[] = [];
    private receivedPresence = new Map<string, ContactPresence>();
    /** Public-only fixture delivery records, for checking consent transitions. */
    readonly presenceMessages: { recipient: string; state: PresenceState; packageId: string | null; packageTitle: string | null }[] = [];
    protected presenceNow = () => Math.floor(Date.now() / 1000);
    /** Mock only (S7.2a rule 4): per read relay URL, why it does not carry friends' status. */
    private presenceRelayErrors = new Map<string, string>();
    setPresenceRelayErrors(errors: Record<string, string>): void { this.presenceRelayErrors = new Map(Object.entries(errors)); }
    protected presencePlaying(): { id: string; title: string } | null { return null; }
    private sendPresenceTo(recipients: string[], offline = false) {
        const playing = offline ? null : this.presencePlaying();
        for (const recipient of recipients) this.presenceMessages.push({ recipient, state: offline ? 'offline' : playing ? 'playing' : 'online', packageId: playing?.id ?? null, packageTitle: playing?.title ?? null });
    }
    private prunePresence() {
        this.presenceShared = this.presenceShared.filter(key => this.snapshot.contacts.some(contact => contact.pubkey === key));
    }
    /** Synthetic incoming status, never saved or sourced from real accounts. */
    simulatePresence(contact: ContactPresence): void {
        if (!this.presenceEnabled || this.identity?.kind !== 'local' || !this.snapshot.contacts.some(friend => friend.npub === contact.npub)) return;
        const old = this.receivedPresence.get(contact.npub);
        if (old && (old.sentAt > contact.sentAt || old.sentAt === contact.sentAt && old.state === 'offline')) return;
        this.receivedPresence.set(contact.npub, { npub: contact.npub, state: contact.state, packageId: contact.packageId, packageTitle: contact.packageTitle, sentAt: contact.sentAt, expiresAt: contact.expiresAt });
    }
    /** Simulates the hub's four-minute refresh without a background browser timer. */
    refreshPresence(): void {
        this.prunePresence();
        if (!this.presenceEnabled) return;
        this.sendPresenceTo(this.presenceShared);
        const now = this.presenceNow();
        for (const friend of friendFixtures) {
            // Fixture traffic supplies the initial preview only. Toggling the
            // subscription does not invent a newer message over retained status.
            if (this.receivedPresence.has(friend.npub)) continue;
            this.simulatePresence({ npub: friend.npub, state: friend.presence,
            packageId: friend.packageId ?? null, packageTitle: friend.presence === 'playing' ? friend.activity.replace(/^Playing /, '') : null, sentAt: now, expiresAt: now + 300 });
        }
    }
    async getPresence(): Promise<PresenceView> {
        this.prunePresence();
        const enabled = this.presenceEnabled && this.identity?.kind === 'local';
        const now = this.presenceNow();
        const relays = enabled ? this.snapshot.relays.filter(relay => relay.read).map(relay => {
            const error = this.presenceRelayErrors.get(relay.url) ?? null;
            return { url: relay.url, live: error === null, error };
        }) : [];
        return { enabled, live: enabled, relays, settingsError: null, shared: this.presenceShared.map(pubkey => ({ pubkey, npub: this.snapshot.contacts.find(contact => contact.pubkey === pubkey)!.npub })),
            contacts: enabled ? this.snapshot.contacts.map(contact => {
                const status = this.receivedPresence.get(contact.npub);
                return status && status.expiresAt > now ? clone(status) : { npub: contact.npub, state: 'unknown', packageId: null, packageTitle: null, sentAt: 0, expiresAt: 0 };
            }) : [] };
    }
    async setPresence(enabled: boolean, shared: string[]): Promise<PresenceSetResult> {
        this.prunePresence();
        const identity = this.requireIdentity();
        if (enabled && identity.kind === 'remote') return fail('IDENTITY_REMOTE', 'Online status needs a local key.');
        if (enabled && identity.kind === 'read-only') return fail('IDENTITY_READ_ONLY', 'This identity is watch-only.');
        if (shared.length > MAX_PRESENCE_RECIPIENTS) return fail('SIGNAL_INVALID', 'Choose at most 64 friends.');
        if (shared.some(key => !/^[a-f0-9]{64}$/.test(key))) return fail('INVALID_KEY', 'Choose a hex public key.');
        if (shared.some(key => !this.snapshot.contacts.some(contact => contact.pubkey === key))) return fail('SIGNAL_NOT_CONTACT', 'Choose current friends.');
        const unique = [...new Set(shared)].sort();
        if (this.presenceEnabled) this.sendPresenceTo(this.presenceShared.filter(key => !enabled || !unique.includes(key)), true);
        this.presenceShared = unique; this.presenceEnabled = enabled;
        if (enabled) this.refreshPresence();
        return { presence: await this.getPresence(), offlineUndelivered: [], statusError: null };
    }
    private clearPresence() {
        if (this.presenceEnabled) this.sendPresenceTo(this.presenceShared, true);
        this.presenceEnabled = false; this.presenceShared = []; this.receivedPresence.clear();
    }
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
        this.clearPresence();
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
    async unfollow(pubkey: string): Promise<UnfollowReport> {
        this.requireIdentity(true);
        if (this.presenceShared.includes(pubkey)) {
            if (this.presenceEnabled) this.sendPresenceTo([pubkey], true);
            this.presenceShared = this.presenceShared.filter(key => key !== pubkey);
        }
        const npub = this.snapshot.contacts.find(contact => contact.pubkey === pubkey)?.npub;
        if (npub) this.receivedPresence.delete(npub);
        const before = this.snapshot.contacts.length;
        this.snapshot.contacts = this.snapshot.contacts.filter(c => c.pubkey !== pubkey);
        return { ...this.report(), offlineUndelivered: [], ...(before === this.snapshot.contacts.length ? { acceptedBy: [] } : {}) };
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
