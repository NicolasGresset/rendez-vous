// The page with the stored computation (scripts/location-fixture.js): the API's answers replayed, no third-party
// call at all (map tiles included), and every page error or CSP violation fails the test.
import fs from 'node:fs';
import { createRequire } from 'node:module';
import { test as base, expect } from '@playwright/test';

const require = createRequire(import.meta.url);
const fixtureTools = require('../../scripts/location-fixture.js');

const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M/wHwAEBgIApD5fRAAAAABJRU5ErkJggg==', 'base64');

// After the fixture's own: Géoplateforme answered here, the API's calls slowed by window.__delay, counted, kept, or
// made to fail with window.__fail (per path: { status, body }, or 'network')
function instrument() {
    const replayed = window.fetch;
    window.__calls = { started: 0, proposals: 0, place: 0, health: 0, feedback: 0, aborted: 0, bodies: [] };
    window.__fail = {};
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', e => window.__violations.push(`${e.violatedDirective} ${e.blockedURI}`));
    const json = (data, status = 200) => new Response(JSON.stringify(data), { status, headers: { 'Content-Type': 'application/json' } });
    window.fetch = (input, init = {}) => {
        const url = new URL(typeof input === 'string' ? input : input.url, location.href);
        if (url.hostname === 'data.geopf.fr') {
            if (url.pathname.includes('reverse')) return Promise.resolve(json({ features: [{ properties: { label: '1 Rue du Test 31000 Toulouse' } }] }));
            const text = url.searchParams.get('q');
            return Promise.resolve(json({ features: text.includes('zzservice') ? [{ geometry: { coordinates: [1.45, 43.6] },
                properties: { _type: 'address', label: `<img src=x>${text} 31000 Toulouse`, type: 'housenumber' } }] : [] }));
        }
        if (url.origin !== location.origin || !url.pathname.startsWith('/v1/')) return replayed(input, init);
        const name = url.pathname.split('/').pop();
        if (name === 'cities' || name === 'places') return replayed(input, init);
        window.__calls[name]++;
        if (name === 'health') {
            if (window.__fail.health === 'network') return Promise.reject(new TypeError('network'));
            return replayed(input, init);
        }
        if (name === 'feedback') {
            window.__calls.feedbacks = [...(window.__calls.feedbacks || []), JSON.parse(init.body)];
            const fail = window.__fail.feedback;
            if (fail === 'network') return Promise.reject(new TypeError('network'));
            return Promise.resolve(fail ? json(fail.body, fail.status) : json({ status: 'ok' }));
        }
        window.__calls.started++;
        window.__calls.bodies.push(JSON.parse(init.body));
        return new Promise((resolve, reject) => {
            let settled = false;
            const end = (done, value) => { settled = true; done(value); };
            const answer = () => {
                const fail = window.__fail[name];
                if (fail === 'network') return end(reject, new TypeError('network'));
                if (fail) return end(resolve, json(fail.body, fail.status));
                return replayed(input, init).then(v => end(resolve, v), e => end(reject, e));
            };
            const timer = setTimeout(answer, window.__delay || 0);
            init.signal?.addEventListener('abort', () => {
                if (settled) return;
                clearTimeout(timer);
                window.__calls.aborted++;
                end(reject, init.signal.reason);
            });
        });
    };
}

export const test = base.extend({
    // The page, loaded; fails at the end on any page error or Content-Security-Policy violation
    app: async ({ page }, use) => {
        const errors = [];
        page.on('pageerror', e => errors.push(`pageerror: ${e.message}`));
        page.on('console', m => { if (m.type() === 'error') errors.push(`console: ${m.text()}`); });
        await page.route('https://tile.openstreetmap.org/**', route => route.fulfill({ contentType: 'image/png', body: PNG }));
        const fixture = JSON.parse(fs.readFileSync(fixtureTools.FIXTURE_FILE, 'utf8'));
        await page.addInitScript(fixtureTools.preload, { baseUrl: fixtureTools.BASE_URL, now: fixture.now, answers: fixture.answers });
        await page.addInitScript(instrument);
        await page.goto('/');
        // Three cards on computers, two on phones
        await expect(page.locator('#participants .participant')).toHaveCount(
            await page.evaluate(() => matchMedia('(max-width: 768px)').matches) ? 2 : 3);
        // Phones: past the welcome, on the form's first screen (the welcome's own tests go back to it)
        if (await page.locator('#start').isVisible()) await page.locator('#start').click();
        const driver = { evaluate: expression => page.evaluate(expression) };
        const scenario = fixture.scenario;
        await use({
            page,
            row: i => page.locator('#participants .participant').nth(i),
            fill: () => fixtureTools.fillForm(driver, scenario),
            start: () => fixtureTools.startComputation(driver, scenario),
            run: () => fixtureTools.runComputation(driver, scenario),
            delay: ms => page.evaluate(value => { window.__delay = value; }, ms),
            calls: () => page.evaluate(() => window.__calls),
            resetCalls: () => page.evaluate(() => { window.__calls = { started: 0, proposals: 0, place: 0, health: 0, feedback: 0, aborted: 0, bodies: [] }; }),
            fail: (name, how) => page.evaluate(([n, h]) => { window.__fail[n] = h; }, [name, how]),
            scenario,
        });
        expect(errors).toEqual([]);
        expect(await page.evaluate(() => window.__violations)).toEqual([]);
    },
});

export { expect };
