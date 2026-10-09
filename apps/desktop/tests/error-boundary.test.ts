import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { ErrorBoundary, crashDetails } from '../src/components/ErrorBoundary';

// Static rendering cannot catch; drive the boundary's own state transitions instead.
function crashed(scope: 'screen' | 'window', error: unknown) {
    const boundary = new ErrorBoundary({ scope, children: React.createElement('p', null, 'child') });
    boundary.state = ErrorBoundary.getDerivedStateFromError(error);
    return renderToStaticMarkup(boundary.render() as React.ReactElement);
}
describe('error boundary', () => {
    it('renders children until something throws', () => {
        const boundary = new ErrorBoundary({ scope: 'screen', children: React.createElement('p', null, 'child') });
        expect(renderToStaticMarkup(boundary.render() as React.ReactElement)).toBe('<p>child</p>');
    });
    it('keeps the header usable: a screen crash offers retry, reload and collapsed details', () => {
        const html = crashed('screen', new Error('boom'));
        expect(html).toContain('role="alert"');
        expect(html).toContain('This screen stopped working');
        for (const label of ['Try again', 'Reload window']) expect(html).toContain(`>${label}</button>`);
        expect(html).toMatch(/<details class="crash-details"><summary>Technical details<\/summary><pre>Error: boom/);
        expect(html).not.toContain('<details open');
    });
    it('replaces a blank window with recovery steps', () => {
        const html = crashed('window', new Error('boom'));
        expect(html).toContain('nosblox ran into a problem');
        expect(html).toContain('Repair finishes any that were interrupted');
        expect(html).not.toContain('Try again');
    });
    it.each([[''], [0], [null], [undefined]])('treats a falsy thrown value %j as a crash', value => {
        expect(crashed('screen', value)).toContain('This screen stopped working');
    });
    it('reports the message, stack and component stack once each', () => {
        const error = new Error('boom');
        const details = crashDetails(error, '\n    at PackageScreen');
        expect(details.startsWith('Error: boom')).toBe(true);
        expect(details.match(/Error: boom/g)).toHaveLength(1);
        expect(details).toContain('Component stack:\n    at PackageScreen');
        expect(crashDetails('plain text')).toBe('plain text');
    });
});
