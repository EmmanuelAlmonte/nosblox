import type { ReactNode } from 'react';
import { features, mockMode } from '../features';
import { navPages, pageNames, type NavPage, type Page } from '../router';
import { onlineLabel, type SocialSummary } from './railSocial';
import { isBrowsePage } from '../controllerBrowse';
import './shell.css';
// The left rail (hub redesign HX4, direction A). At narrow widths shell.css turns it into a top bar.

const icon = (path: ReactNode) => <svg className="nav-icon" viewBox="0 0 24 24" width="20" height="20" aria-hidden="true" focusable="false" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">{path}</svg>;
const icons: Record<NavPage | 'create', ReactNode> = {
    home: icon(<><path d="M4 11 12 4l8 7"/><path d="M6 10v10h12V10"/></>),
    games: icon(<><rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/></>),
    discover: icon(<><circle cx="12" cy="12" r="8"/><path d="m15 9-2 4-4 2 2-4z"/></>),
    together: icon(<><circle cx="9" cy="9" r="3"/><circle cx="17" cy="10" r="2.5"/><path d="M3 19c.8-3 3.2-5 6-5s5.2 2 6 5"/><path d="M15 15c2.5-.4 5 .9 6 4"/></>),
    profile: icon(<><circle cx="12" cy="8" r="4"/><path d="M4 20c1.2-3.6 4.3-6 8-6s6.8 2.4 8 6"/></>),
    create: icon(<><path d="M12 5v14M5 12h14"/></>),
};

export function railItems(): (NavPage | 'create')[] {
    return [...navPages.slice(0, 4), ...(features.create ? ['create' as const] : []), 'profile'];
}

export function NavRail({ page, section, navigate, summary, openScenarios, mockLabel }: {
    /** The page on screen. */
    page: Page;
    /** The rail page it belongs to (the page itself, or where a game page was opened from). */
    section: NavPage | null;
    navigate: (page: NavPage | 'create') => void;
    summary: SocialSummary;
    openScenarios?: () => void;
    mockLabel: string;
}) {
    const items = railItems();
    return <nav className="nav-rail" aria-label="Main">
        <div className="wordmark rail-wordmark"><span className="mark" aria-hidden="true"/>nosblox</div>
        <ul className="nav-list">{items.map(item => {
            const current = page === item ? 'page' : section === item ? 'true' : undefined;
            const invites = item === 'together' && summary.invites > 0 ? summary.invites : 0;
            const shortcut = item === 'games' ? 'Alt+1' : item === 'together' ? (features.invites ? 'Alt+2 Alt+3' : 'Alt+2') : undefined;
            const shortcutHint = item === 'games' ? 'Play: Alt/Option+1' : item === 'together' ? ('Friends: Alt/Option+2' + (features.invites ? ' · Invites: Alt/Option+3' : '')) : undefined;
            return <li key={item}><button type="button" className="nav-item" data-controller-rail={isBrowsePage(item) ? item : undefined} aria-current={current} aria-keyshortcuts={shortcut} title={shortcutHint} onClick={() => navigate(item)}>
                {icons[item]}<span className="nav-label">{pageNames[item]}</span>
                {invites > 0 && <span className="nav-count"><span aria-hidden="true">{invites}</span><span className="visually-hidden">, {invites} {invites === 1 ? 'invite' : 'invites'} waiting</span></span>}
            </button></li>;
        })}</ul>
        <div className="rail-foot">
            {features.friends && summary.online !== null && <button type="button" className="rail-friends" onClick={() => navigate('together')}>
                <span className="rail-friends-dot" data-online={summary.online > 0} aria-hidden="true"/>{onlineLabel(summary.online)}
            </button>}
            {mockMode && <span className="badge mock-badge" title="Static recon fixtures; catalog, ownership, friends and payments are examples. All actions are simulated.">{mockLabel}</span>}
            {openScenarios && <button type="button" className="small-btn rail-scenarios" onClick={openScenarios}>Mock scenarios… <span className="hint">(Ctrl+Shift+D)</span></button>}
        </div>
    </nav>;
}
