import type { Component, Friend, Game, InstallPlan, Invite, LauncherApi, LauncherPackage, PaymentMethod, PaymentResult, PreparedTip, ProgressStep, Profile, Settings, TipInput, TipRecipient } from './types';
// Never constructed in the mock shell. No invoke import or core dependency.
export class TauriApi implements LauncherApi {
    getProfile(): Promise<Profile> { throw new Error('not wired yet'); }
    listCatalog(): Promise<LauncherPackage[]> { throw new Error('not wired yet'); }
    getPackage(_id: string): Promise<LauncherPackage> { throw new Error('not wired yet'); }
    detectGames(): Promise<Game[]> { throw new Error('not wired yet'); }
    planInstall(_id: string): Promise<InstallPlan> { throw new Error('not wired yet'); }
    importManualFile(_componentId: string): Promise<Component> { throw new Error('not wired yet'); }
    install(_id: string): AsyncIterable<ProgressStep> { throw new Error('not wired yet'); }
    launch(_id: string): AsyncIterable<ProgressStep> { throw new Error('not wired yet'); }
    uninstall(_id: string, _options?: {
        removeExternalState: boolean;
    }): AsyncIterable<ProgressStep> { throw new Error('not wired yet'); }
    listFriends(): Promise<Friend[]> { throw new Error('not wired yet'); }
    listInvites(): Promise<Invite[]> { throw new Error('not wired yet'); }
    sendInvite(_friend: string, _id: string): Promise<string> { throw new Error('not wired yet'); }
    respondInvite(_id: string, _accept: boolean): Promise<string | null> { throw new Error('not wired yet'); }
    resolveTipRecipients(_id: string): Promise<TipRecipient[]> { throw new Error('not wired yet'); }
    prepareTip(_input: TipInput): Promise<PreparedTip> { throw new Error('not wired yet'); }
    payTip(_method: PaymentMethod): Promise<PaymentResult> { throw new Error('not wired yet'); }
    getSettings(): Promise<Settings> { throw new Error('not wired yet'); }
    saveSettings(_settings: Settings): Promise<Settings> { throw new Error('not wired yet'); }
}
