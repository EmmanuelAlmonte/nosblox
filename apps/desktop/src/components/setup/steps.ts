import type { LauncherPackage } from '../../api/types';
import { installedStates } from './consent';
import { stepTexts } from './setupTexts';
import type { SetupStep } from './SetupStepper';
// The setup steps of each package kind, as data (hub redesign HX5). A package with an install
// plan (SkyCraft and the mock mods) runs: your game, its manual files, one consent screen,
// install, play. BO2Rust's steps come from port-status (`portSetupSteps` in PortSetup.tsx).
// Every "done" comes from data the backend sent; the window never marks a step done on its own.

export type InstallStepId = 'game' | 'files' | 'review' | 'install' | 'play';

export function installSteps(pkg: Pick<LauncherPackage, 'gamePresent' | 'components' | 'state' | 'trustApprovalPending'>): SetupStep<InstallStepId>[] {
    const installed = installedStates.includes(pkg.state);
    const steps: SetupStep<InstallStepId>[] = [{ id: 'game', title: stepTexts.titles.game, done: pkg.gamePresent }];
    if (pkg.components.length > 0) steps.push({ id: 'files', title: stepTexts.titles.files, done: pkg.components.every(component => component.verified) });
    steps.push(
        // A changed or new hash is pending approval again, even when installed: back to consent.
        { id: 'review', title: stepTexts.titles.review, done: installed && !pkg.trustApprovalPending },
        { id: 'install', title: stepTexts.titles.install, done: installed && !pkg.trustApprovalPending },
        { id: 'play', title: stepTexts.titles.play, done: false },
    );
    return steps;
}
