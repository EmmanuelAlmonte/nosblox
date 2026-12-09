import { SocialFriends } from '../components/SocialFriends';
import { features, mockMode } from '../features';
import type { LauncherApi } from '../api/types';
import type { Notify } from '../components/shared';
import { Friends } from '../components/Friends';
import { Invites } from '../components/Invites';
import { contactName } from '../api/socialMapping';
import type { ZapRequest } from '../components/ZapDialog';
// Play together (hub-redesign.md 6.1): friends with their presence, invites and sessions.
// This is the content of the old friends rail, moved to its own page (HX4).

export function PlayTogether({ api, revision, inviteRevision = revision, open, notify, settings = () => {}, changed = () => {}, tip }: {
    api: LauncherApi; revision: number; inviteRevision?: number; open: (id: string) => void;
    notify: Notify; settings?: () => void; changed?: () => void;
    /** Opens the tip dialog; the friend rows show Tip only when it is given and tips are on. */
    tip?: (request: ZapRequest) => void;
}) {
    const tipFriend = tip && features.zapTips ? tip : undefined;
    const friends = mockMode
        ? <Friends api={api} revision={revision} open={open} tip={tipFriend && (friend => tipFriend({ target: { kind: 'contact', pubkey: friend.id }, label: friend.name }))}/>
        : <SocialFriends api={api} revision={revision} settings={settings} changed={changed} tip={tipFriend && (contact => tipFriend({ target: { kind: 'contact', pubkey: contact.pubkey }, label: contactName(contact) }))}/>;
    return <section className="play-together" aria-label="Play together">
        <div className="page-head"><h1 className="display">Play together</h1><span className="hint">Invites go privately to your friends. Games connect to each other; nosblox never carries game traffic.</span></div>
        <div className="together-grid"><div className="together-friends" id="shortcut-friends" role="region" aria-label="Friends" tabIndex={-1}>{friends}</div>
            {features.invites && <div className="together-invites" id="shortcut-invites" role="region" aria-label="Invites" tabIndex={-1}><Invites api={api} revision={inviteRevision} open={open} notify={notify}/></div>}</div>
    </section>;
}
