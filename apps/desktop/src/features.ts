// Features without a real backend are shown only with mock data (Emma, 2026-10-06).
// The Tauri window uses the real API and hides them; the browser dev server keeps them.
export const mockMode = typeof window === 'undefined' || !('__TAURI__' in window);
export const features = { social: mockMode, tips: mockMode, create: mockMode, settings: mockMode, exampleCatalog: mockMode } as const;
