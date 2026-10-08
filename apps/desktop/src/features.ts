// Identity and friends work in both modes. Other social features remain previews.
export const mockMode = typeof window === 'undefined' || !('__TAURI__' in window);
export const features = { social: mockMode, tips: mockMode, create: mockMode, settings: true, identity: true, friends: true, exampleCatalog: mockMode } as const;
