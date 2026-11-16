import { useId, type ReactNode } from 'react';
import { stepTexts } from './setupTexts';
import './stepper.css';
// The setup stepper (hub redesign direction C, docs/design/hub-redesign-C-setup.dc.html): numbered
// steps on the left, the current step on the right. Steps are data; each package kind supplies
// its own list (src/components/setup/steps.ts), the stepper only draws them.

export interface SetupStep<Id extends string = string> {
    id: Id;
    title: string;
    done: boolean;
}

/** The step to show: the one asked for, else the first that is not done, else the last. */
export function currentStep<Id extends string>(steps: readonly SetupStep<Id>[], selected: Id | null = null): SetupStep<Id> | undefined {
    return (selected ? steps.find(step => step.id === selected) : undefined) ?? steps.find(step => !step.done) ?? steps.at(-1);
}

export function SetupStepper({ title, steps, current, children }: {
    /** The package name shown above the step. */
    title: string;
    steps: readonly SetupStep[];
    current: string;
    children: ReactNode;
}) {
    const id = useId();
    const index = Math.max(0, steps.findIndex(step => step.id === current));
    const step = steps[index];
    return <div className="stepper">
        <ol className="stepper-steps" aria-label={stepTexts.label}>
            {steps.map((item, at) => {
                const state = item.id === current ? 'current' : item.done ? 'done' : 'todo';
                return <li key={item.id} className="stepper-step" data-state={state} aria-current={state === 'current' ? 'step' : undefined}>
                    <span className="stepper-mark" aria-hidden="true">{state === 'done' ? '✓' : at + 1}</span>
                    <span className="stepper-name">{item.title}</span>
                </li>;
            })}
        </ol>
        <section className="stepper-body" aria-labelledby={`${id}-step`}>
            <p className="stepper-eyebrow"><span>{title}</span> · <span>{stepTexts.current(index + 1, steps.length)}</span></p>
            <h2 id={`${id}-step`} className="stepper-title">{step?.title}</h2>
            {children}
        </section>
    </div>;
}
