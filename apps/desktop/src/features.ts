// Identity and friends work in both modes. Other social features remain previews.
export const mockMode = typeof window === 'undefined' || !('__TAURI__' in window);
// `tips` is the mock-only preview of NWC, phone, caps and routing (the old tip dialog, Ctrl+Shift+T
// and the Header payment entry) and is never true in the desktop app. `zapTips` gates the tip paid
// from the player's own wallet: its dialog and both Tip actions (verification-and-tips.md 3.10).
export const features = { social: mockMode, invites: true, tips: mockMode, zapTips: true, create: mockMode, settings: true, identity: true, friends: true, exampleCatalog: mockMode } as const;
// The page title becomes the native window title, so only mock mode carries the label.
export const windowTitle = (mock: boolean = mockMode): string => mock ? 'nosblox · Mock data' : 'nosblox';
