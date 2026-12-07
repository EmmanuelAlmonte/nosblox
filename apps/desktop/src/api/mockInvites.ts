import type { Compat, HostedInvite, InviteApi, InviteLists, InviteSyncReport, Join, JoinAddressCheck, LauncherPackage, ReceivedInvite, SentInvite, SessionDescriptor, SocialApi } from './types';
import { inviteFixtures } from './fixtures';

const copy = <T,>(value: T): T => structuredClone(value);
const fail = (code: string, message: string): never => { throw new Error(`${code}: ${message}`); };
const controlChars = (value: string) => [...value].some(char => char.charCodeAt(0) < 32 || char.charCodeAt(0) >= 127 && char.charCodeAt(0) <= 159);
/** A deterministic preview. No sockets, relay messages, keys or launch calls. */
export class MockInvites implements InviteApi {
    private book: InviteLists;
    private sequence = 16;
    private generation = 0;
    private pending: Promise<unknown> = Promise.resolve();
    constructor(private social: SocialApi, private packageInfo: (id: string) => LauncherPackage,
        private now = () => Math.floor(Date.now() / 1000), private initial?: InviteLists, private portCompat?: () => Compat) {
        this.book = copy(initial ?? inviteFixtures(now()));
    }
    /** Mock only (S7.2b F3): the saved signaling time is far ahead of the PC clock until a confirmed reset. */
    private clockBehind = false;
    setClockBehind(behind: boolean) { this.clockBehind = behind; }
    reset() { this.generation++; this.clockBehind = false; this.book = copy(this.initial ?? inviteFixtures(this.now())); }
    clear() { this.generation++; this.book = { hosted: [], received: [] }; }
    /** Mock only: adds preview invites (the BO2Rust lobby examples) once; ids already present are kept. */
    addPreview(lists: InviteLists) {
        const has = (id: string) => this.book.hosted.some(i => i.inviteId === id) || this.book.received.some(i => i.inviteId === id);
        this.book.hosted.push(...copy(lists.hosted).filter(i => !has(i.inviteId)));
        this.book.received.push(...copy(lists.received).filter(i => !has(i.inviteId)));
    }
    private serial<T>(operation: (guard: () => void) => Promise<T>): Promise<T> {
        const generation = this.generation;
        const guard = () => { if (generation !== this.generation) fail('SIGNAL_FLOW', 'The identity or preview changed. Start this action again.'); };
        const result = this.pending.then(() => { guard(); return operation(guard); });
        this.pending = result.catch(() => undefined);
        return result;
    }
    private id() { return (++this.sequence).toString(16).padStart(32, '0'); }
    private async identity(action: 'list' | 'mutate' | 'sync' = 'list') {
        const identity = await this.social.getIdentity();
        if (!identity) return fail('IDENTITY_MISSING', 'Add an identity first.');
        if (action !== 'list' && identity.kind === 'remote') return fail('IDENTITY_REMOTE', 'Invites need a key on this PC for now. Your signer app cannot encrypt them yet.');
        if (action === 'mutate' && identity.kind === 'read-only') return fail('IDENTITY_READ_ONLY', 'This identity is watch-only.');
        if (action !== 'list' && this.clockBehind) {
            // EXAMPLE DATA: the backend's wording with made-up times ten minutes apart.
            const wall = this.now(); const floor = wall + 600;
            return fail('SIGNAL_CLOCK_BEHIND', `Your PC clock (${wall} seconds since Unix epoch) is more than 5 minutes behind the saved signaling time (${floor} seconds since Unix epoch). Check the clock, then confirm a signaling clock reset, or wait for the clock to catch up. Nothing was sent or synced.`);
        }
        return identity;
    }
    private expire() {
        for (const invite of this.book.hosted) if (!['declined', 'revoked', 'expired'].includes(invite.state) && this.now() >= invite.expiresAt) invite.state = 'expired';
        for (const invite of this.book.received) {
            const deadline = invite.state.state === 'joinable' ? invite.state.sessionExpiresAt : invite.expiresAt;
            if (!['joined', 'declined', 'revoked', 'expired'].includes(invite.state.state) && this.now() >= deadline) {
                invite.state = { state: 'expired' }; invite.compat = null;
            }
        }
    }
    private compatibility(descriptor: SessionDescriptor): Compat {
        if (descriptor.join.kind === 'port-lobby') return this.portCompat?.() ?? { status: 'installRequired' };
        let pkg: LauncherPackage;
        try { pkg = this.packageInfo(descriptor.packageId); } catch { return { status: 'installRequired' }; }
        if (!['installed', 'playing', 'recovered', 'drift-blocked'].includes(pkg.state)) return { status: 'installRequired' };
        if (pkg.version !== descriptor.packageVersion) return { status: 'updateRequired', installed: pkg.version, wanted: descriptor.packageVersion };
        if (descriptor.packageSha256 && pkg.sha256 !== descriptor.packageSha256) return { status: 'hashMismatch' };
        return { status: 'ready' };
    }
    private hosted(id: string) {
        this.expire();
        return this.book.hosted.find(entry => entry.inviteId === id) ?? fail('SIGNAL_FLOW', 'This hosted invite does not exist.');
    }
    private received(id: string) {
        this.expire();
        return this.book.received.find(entry => entry.inviteId === id) ?? fail('SIGNAL_FLOW', 'This received invite does not exist.');
    }
    private async contact(pubkey: string) {
        const contact = (await this.social.getSocial())?.contacts.find(contact => contact.pubkey === pubkey);
        return contact ?? fail('SIGNAL_NOT_CONTACT', 'Choose someone on your current friends list.');
    }
    private async sent<T extends HostedInvite | ReceivedInvite>(invite: T, recipient: string): Promise<SentInvite<T>> {
        const contact = await this.contact(recipient);
        const snapshot = (await this.social.getSocial())!;
        const acceptedBy = snapshot.relays.filter(relay => relay.write).map(relay => relay.url);
        if (!acceptedBy.length) return fail('PUBLISH_FAILED', 'No relay accepted the message.');
        return { invite: copy(invite), delivery: { messageId: this.id(), recipientNpub: contact.npub, acceptedBy, rejectedBy: [], inboxSource: snapshot.privateOnly ? 'private' : 'fallback' } };
    }
    async getInvites(): Promise<InviteLists> {
        await this.identity(); this.expire();
        for (const entry of this.book.received) entry.compat = 'descriptor' in entry.state ? this.compatibility(entry.state.descriptor) : null;
        return copy(this.book);
    }
    async syncInvites(): Promise<InviteSyncReport> {
        const identity = await this.identity('sync');
        const answered = identity.kind === 'read-only' ? [] : (await this.social.getSocial())!.relays.filter(relay => relay.read).map(relay => relay.url);
        return { ...await this.getInvites(), summary: { accepted: 0, rejected: {}, flowApplied: 0, flowRefused: {}, answered, failed: [],
            relays: answered.map(url => ({ url, answered: true, complete: true, eose: true, pages: 1, events: 0, bytes: 0, stoppedBy: null, error: null })), truncated: false } };
    }
    async sendInvite(friend: string, packageId: string, note?: string): Promise<SentInvite<HostedInvite>> {
        return this.serial(async guard => {
            await this.identity('mutate');
            if (!/^[a-f0-9]{64}$/.test(friend)) return fail('INVALID_KEY', 'Choose a contact’s hexadecimal public key.');
            const contact = await this.contact(friend);
            if (note !== undefined && ([...note].length > 140 || controlChars(note))) return fail('SIGNAL_INVALID', 'Use at most 140 characters without control characters.');
            const pkg = this.packageInfo(packageId);
            this.expire();
            let reclaim = -1;
            if (this.book.hosted.length >= 200) {
                reclaim = this.book.hosted.findIndex(entry => ['declined', 'revoked', 'expired'].includes(entry.state));
                if (reclaim < 0) return fail('SIGNAL_FLOW', 'Your hosted invite list is full.');
            }
            const invite: HostedInvite = { inviteId: this.id(), invitee: friend, inviteeNpub: contact.npub,
                packageId: pkg.id, packageVersion: pkg.version, packageSha256: pkg.sha256,
                createdAt: this.now(), expiresAt: this.now() + 86400, state: 'invited' };
            const result = await this.sent(invite, friend);
            guard();
            if (reclaim >= 0) this.book.hosted.splice(reclaim, 1);
            this.book.hosted.push(invite); return result;
        });
    }
    async respondInvite(id: string, accept: boolean): Promise<SentInvite<ReceivedInvite>> {
        return this.serial(async guard => {
            await this.identity('mutate'); const invite = this.received(id);
            if (invite.state.state !== 'pending') return fail('SIGNAL_FLOW', 'This invite has already been answered or ended.');
            const next = { ...invite, state: { state: accept ? 'accepted' as const : 'declined' as const } };
            const result = await this.sent(next, invite.host); guard(); Object.assign(invite, next); return result;
        });
    }
    async sendJoinDetails(id: string, join: Join): Promise<SentInvite<HostedInvite>> {
        return this.serial(async guard => {
            await this.identity('mutate'); const invite = this.hosted(id);
            if (invite.state !== 'accepted') return fail('SIGNAL_FLOW', 'Wait until this person accepts the invite.');
            if (join.kind === 'port-lobby') return fail('SIGNAL_INVALID', 'BO2Rust join details are sent automatically while you host.');
            if (join.kind === 'address') validateAddress(join.host, join.port);
            else if (join.kind !== 'game-link' || [...join.value].length > 512 || controlChars(join.value)) return fail('SIGNAL_INVALID', 'Check the game link.');
            const next: HostedInvite = { ...invite, state: 'sessionSent' };
            const result = await this.sent(next, invite.invitee); guard(); Object.assign(invite, next); return result;
        });
    }
    async revokeInvite(id: string): Promise<SentInvite<HostedInvite>> {
        return this.serial(async guard => {
            await this.identity('mutate'); const invite = this.hosted(id);
            if (!['invited', 'accepted', 'sessionSent'].includes(invite.state)) return fail('SIGNAL_FLOW', 'This invite has already ended.');
            const next: HostedInvite = { ...invite, state: 'revoked' };
            const result = await this.sent(next, invite.invitee); guard(); Object.assign(invite, next); return result;
        });
    }
    async markJoined(id: string): Promise<ReceivedInvite> {
        return this.serial(async guard => {
            await this.identity('mutate'); const invite = this.received(id);
            const now = this.now();
            // SL2 rule 2: marking a live joined invite again changes nothing.
            if (invite.state.state === 'joined' && now < invite.state.sessionExpiresAt && now < invite.expiresAt) return copy(invite);
            if (invite.state.state !== 'joinable') return fail('SIGNAL_FLOW', 'This invite is not joinable.');
            guard();
            invite.state = { state: 'joined', descriptor: invite.state.descriptor, sessionExpiresAt: invite.state.sessionExpiresAt };
            invite.compat = this.compatibility(invite.state.descriptor); return copy(invite);
        });
    }
    async resetSignalClockFloor(confirmed: true): Promise<void> {
        if (confirmed !== true) return fail('SIGNAL_FLOW', 'Confirm the signaling clock reset first.');
        await this.identity();
        // Only the saved time moves; the invite book and the messages already received stay.
        this.clockBehind = false;
    }
    async joinCandidates(port: number): Promise<Extract<Join, { kind: 'address' }>[]> {
        validateAddress('192.168.1.10', port);
        return [{ kind: 'address', host: '192.168.1.10', port }];
    }
    async checkJoinAddress(host: string, port: number): Promise<JoinAddressCheck> {
        await this.identity(); const ip = validateAddress(host, port);
        this.expire();
        if (!this.book.received.some(entry => entry.state.state === 'joinable'
            && entry.state.descriptor.join.kind === 'address' && entry.state.descriptor.join.port === port
            && sameAddress(entry.state.descriptor.join.host, ip, port))) return fail('SIGNAL_FLOW', 'Only a current joinable invite address can be checked.');
        return { status: 'reachable', elapsedMs: 0 };
    }
}

/** Parse literal IP syntax locally. No DNS lookup or connection in the preview. */
function validateAddress(host: string, port: number) {
    if (!Number.isInteger(port) || port < 1 || port > 65535 || host.length > 253 || host.includes('%') || host.includes('[') || host.includes(']') || /\s/.test(host)) return fail('INVALID_ADDRESS', 'Enter an IP address and valid port.');
    let ip: string;
    try {
        const url = new URL(`http://${host.includes(':') ? `[${host}]` : host}:${port}`);
        ip = url.hostname.replace(/^\[|\]$/g, '');
    } catch { return fail('INVALID_ADDRESS', 'Enter an IP address.'); }
    if (host.includes(':')) {
        if (!/^[a-fA-F0-9:.]+$/.test(host)) return fail('INVALID_ADDRESS', 'Enter an IP address.');
        if (ip === '::' || ip.startsWith('ff') || ip.startsWith('2001:db8:')) return fail('UNUSABLE_ADDRESS', 'This address cannot be used.');
        if (ip.startsWith('::ffff:')) {
            const parts = ip.slice(7).split(':').map(value => parseInt(value, 16));
            if (parts.length === 2) validateAddress(`${parts[0]! >> 8}.${parts[0]! & 255}.${parts[1]! >> 8}.${parts[1]! & 255}`, port);
        }
    } else {
        const bytes = host.split('.');
        if (bytes.length !== 4 || bytes.some(value => !/^(0|[1-9][0-9]{0,2})$/.test(value) || Number(value) > 255)) return fail('INVALID_ADDRESS', 'Enter an IP address.');
        const [a, b, c] = bytes.map(Number);
        if (ip === '0.0.0.0' || ip === '255.255.255.255' || a! >= 224 && a! <= 239
            || a === 192 && b === 0 && c === 2 || a === 198 && b === 51 && c === 100
            || a === 203 && b === 0 && c === 113) return fail('UNUSABLE_ADDRESS', 'This address cannot be used.');
    }
    return ip;
}

function sameAddress(host: string, ip: string, port: number) {
    try { return validateAddress(host, port) === ip; } catch { return false; }
}
