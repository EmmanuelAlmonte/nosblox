// Identity and friends work in both modes. Other social features remain previews.
export const mockMode = typeof window === 'undefined' || !('__TAURI__' in window);
export const features = { social: mockMode, invites: true, tips: mockMode, create: mockMode, settings: true, identity: true, friends: true, exampleCatalog: mockMode } as const;
// The page title becomes the native window title, so only mock mode carries the label.
export const windowTitle = (mock: boolean = mockMode): string => mock ? 'nosblox · Mock data' : 'nosblox';
