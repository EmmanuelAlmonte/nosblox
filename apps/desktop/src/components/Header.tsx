import { features, mockMode } from '../features';
import { useEffect, useId, useRef, useState } from 'react';
import type { Page } from '../App';
import type { Profile, Settings, SocialSnapshot } from '../api/types';
import { methodNames } from '../api/policy';
import type { LoadState } from './shared';
import './header.css';

export function connectionLabel(snapshot: LoadState<Pick<SocialSnapshot, 'relays'> | null>): string {
    if (snapshot.status === 'loading') return 'Loading relays…';
    if (snapshot.status === 'error') return 'Relays unavailable';
    const count = snapshot.data?.relays.length ?? 0;
    return count ? `${count} ${count === 1 ? 'relay' : 'relays'}` : 'No relays';
}

export function tipPaymentsLabel(settings: LoadState<Settings>): string {
    return `Tip payments · ${settings.status === 'ready' ? methodNames[settings.data.defaultMethod] : settings.status === 'loading' ? 'Loading…' : 'Unavailable'}`;
}

export function menuFocusIndex(key: string, current: number, count: number): number | null {
    if (key === 'Home') return 0;
    if (key === 'End') return count - 1;
    if (key === 'ArrowDown') return (current + 1) % count;
    if (key === 'ArrowUp') return (current - 1 + count) % count;
    return null;
}

export function Header({ page, navigate, profile, settings, social = { status: 'ready', data: null }, openScenarios, mockLabel }: {
    page: Page;
    navigate: (page: Page) => void;
    profile: LoadState<Profile>;
    settings: LoadState<Settings>;
    social?: LoadState<SocialSnapshot | null>;
    openScenarios?: () => void;
    mockLabel: string;
}) {
    const [menuOpen, setMenuOpen] = useState(false);
    const [dismissedTooltip, setDismissedTooltip] = useState<string | null>(null);
    const root = useRef<HTMLDivElement>(null);
    const button = useRef<HTMLButtonElement>(null);
    const menu = useRef<HTMLDivElement>(null);
    const menuId = useId();
    const connectionId = useId();
    const mockId = useId();
    const name = profile.status === 'ready' ? profile.data.displayName : profile.status === 'loading' ? 'Loading profile…' : 'Profile unavailable';
    const connection = connectionLabel(social);
    const close = (restoreFocus = true) => { setMenuOpen(false); if (restoreFocus) button.current?.focus(); };
    useEffect(() => {
        if (!menuOpen) return;
        menu.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
        const outside = (event: MouseEvent) => {
            if (event.target instanceof Node && !root.current?.contains(event.target)) {
                setMenuOpen(false);
                button.current?.focus();
            }
        };
        document.addEventListener('click', outside);
        return () => document.removeEventListener('click', outside);
    }, [menuOpen]);
    const select = (action: () => void) => { close(); action(); };
    return <header className="topbar">
      <div className="wordmark"><span className="mark" aria-hidden="true"/>nosblox</div>
      <nav className="nav" aria-label="Main">{(['discover' as const, 'library' as const, ...(features.create ? ['create' as const] : [])]).map(tab => <button key={tab} aria-current={page === tab ? 'page' : undefined} onClick={() => navigate(tab)}>{tab.charAt(0).toUpperCase() + tab.slice(1)}</button>)}</nav>
      <div className="top-right">
        <span className="header-tooltip-anchor connection-indicator" role="img" tabIndex={0} aria-label={connection} aria-describedby={connectionId} data-state={social.status === 'ready' && social.data?.relays.length ? 'configured' : social.status} data-dismissed={dismissedTooltip === connectionId} onFocus={() => setDismissedTooltip(null)} onMouseEnter={() => setDismissedTooltip(null)} onKeyDown={event => { if (event.key === 'Escape') setDismissedTooltip(connectionId); }}>
          <span className="connection-dot" aria-hidden="true"/><span>{connection}</span>
          <span id={connectionId} className="header-tooltip" role="tooltip">{connection}</span>
        </span>
        <div className="profile-control" ref={root} onKeyDown={event => {
            if (event.key === 'Escape' && menuOpen) { event.preventDefault(); event.stopPropagation(); close(); }
            if (event.ctrlKey && event.shiftKey && ['KeyD', 'KeyT'].includes(event.code)) close();
        }}>
          <button ref={button} className="profile-button" aria-label={`${name} · Account menu`} aria-haspopup="menu" aria-expanded={menuOpen} aria-controls={menuId} aria-current={page === 'settings' ? 'page' : undefined} onClick={() => setMenuOpen(current => !current)} onKeyDown={event => {
              if (['ArrowDown', 'Enter', ' '].includes(event.key)) { event.preventDefault(); setMenuOpen(true); }
          }}><span className="profile-avatar" aria-hidden="true">{profile.status === 'ready' ? profile.data.avatarInitial : '?'}</span><span>{name}</span><span className="profile-chevron" aria-hidden="true">⌄</span></button>
          {menuOpen && <div id={menuId} className="profile-menu" role="menu" aria-label="Account" ref={menu} onKeyDown={event => {
              if (event.key === 'Tab') close();
              const items = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'));
              const index = menuFocusIndex(event.key, items.indexOf(document.activeElement as HTMLButtonElement), items.length);
              if (index !== null) { event.preventDefault(); items[index]?.focus(); }
          }}>
            <div className="profile-summary" role="presentation"><strong>{name}</strong>{profile.status === 'ready' && <span className="mono">{profile.data.npub}</span>}</div>
            <button role="menuitem" tabIndex={-1} aria-current={page === 'settings' ? 'page' : undefined} onClick={() => select(() => navigate('settings'))}>Settings</button>
            {features.tips && <button role="menuitem" tabIndex={-1} onClick={() => select(() => navigate('settings'))}>{tipPaymentsLabel(settings)}</button>}
            {openScenarios && <button role="menuitem" tabIndex={-1} onClick={() => select(openScenarios)}>Mock scenarios… <span className="profile-shortcut">(Ctrl+Shift+D)</span></button>}
          </div>}
        </div>
        {mockMode && <span className="header-tooltip-anchor" tabIndex={0} aria-describedby={mockId} data-dismissed={dismissedTooltip === mockId} onFocus={() => setDismissedTooltip(null)} onMouseEnter={() => setDismissedTooltip(null)} onKeyDown={event => { if (event.key === 'Escape') setDismissedTooltip(mockId); }}>
          <span className="badge mock-badge">{mockLabel}</span>
          <span id={mockId} className="header-tooltip" role="tooltip">Static recon fixtures; catalog, ownership, trust, friends and payments are examples. All actions are simulated.</span>
        </span>}
      </div>
    </header>;
}
