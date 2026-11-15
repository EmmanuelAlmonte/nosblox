import { SocialFriends } from './SocialFriends';
import { features, mockMode } from '../features';
import type { LauncherApi, LauncherPackage } from '../api/types';
import { gameLookup } from '../api/fixtures';
import { sortPackages } from '../screens/CatalogScreens';
import { useLoad, type Notify } from './shared';
import { Friends } from './Friends';
import { Invites } from './Invites';
import { contactName } from '../api/socialMapping';
import type { ZapRequest } from './ZapDialog';

export function sidebarSelection(catalog: LauncherPackage[], mode: 'played' | 'added'): LauncherPackage[] {
    const featured = catalog.find(pkg => pkg.featured);
    return sortPackages(catalog.filter(pkg => mode === 'played' ? Boolean(pkg.lastPlayedAt) : pkg.id !== featured?.id), mode).slice(0, 3);
}
export function SidebarPackages({ catalog, open }: { catalog: LauncherPackage[]; open: (id: string) => void }) {
    if (!features.exampleCatalog) return null;
    return <>{(['played', 'added'] as const).map(mode => {
        const packages = sidebarSelection(catalog, mode);
        return packages.length > 0 && <section className="panel sidebar-packages" key={mode} aria-label={mode === 'played' ? 'Continue playing' : 'Recently added'}>
            <h2>{mode === 'played' ? 'Continue playing' : 'Recently added'}</h2>
            {packages.map(pkg => <button className="sidebar-package" key={pkg.id} onClick={() => open(pkg.id)}>
                <span className="sidebar-game-badge" aria-hidden="true">{gameLookup[pkg.games[0]!].badge}</span>
                <span className="sidebar-package-copy"><strong>{pkg.displayTitle}</strong><span>{mode === 'played' ? 'Last played' : 'Added'} {new Date((mode === 'played' ? pkg.lastPlayedAt : pkg.addedAt)!).toLocaleDateString('en-US', { month: 'short', day: 'numeric', timeZone: 'UTC' })} · {pkg.author}</span></span>
            </button>)}
        </section>;
    })}</>;
}
export function Sidebar({ api, revision, inviteRevision = revision, open, notify, showPackages, settings = () => {}, changed = () => {}, tip }: {
    api: LauncherApi; revision: number; inviteRevision?: number; open: (id: string) => void;
    notify: Notify; showPackages: boolean; settings?: () => void; changed?: () => void;
    /** Opens the tip dialog; the friend rows show Tip only when it is given and tips are on. */
    tip?: (request: ZapRequest) => void;
}) {
    const tipFriend = tip && features.zapTips ? tip : undefined;
    return mockMode ? <MockSidebar api={api} revision={revision} inviteRevision={inviteRevision} open={open} notify={notify} showPackages={showPackages} tip={tipFriend}/> : <aside className="rail" aria-label="Game sidebar"><SocialFriends api={api} revision={revision} settings={settings} changed={changed} tip={tipFriend && (contact => tipFriend({ target: { kind: 'contact', pubkey: contact.pubkey }, label: contactName(contact) }))}/>{features.invites && <Invites api={api} revision={inviteRevision} open={open} notify={notify}/>}</aside>;
}
function MockSidebar({ api, revision, inviteRevision = revision, open, notify, showPackages, tip }: Parameters<typeof Sidebar>[0]) {
    const [load] = useLoad(() => api.listCatalog(), revision, { api, memo: 'catalog' });
    return <aside className="rail" aria-label="Game sidebar"><Friends api={api} revision={revision} open={open} tip={tip && (friend => tip({ target: { kind: 'contact', pubkey: friend.id }, label: friend.name }))}/>
        {features.invites && <Invites api={api} revision={inviteRevision} open={open} notify={notify}/>}
        {showPackages && load.status === 'ready' && <SidebarPackages catalog={load.data} open={open}/>}
    </aside>;
}
