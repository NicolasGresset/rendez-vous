// The city of the page: its address, its choice when several are served, and what is then asked to the service.
import fs from 'node:fs';
import { createRequire } from 'node:module';
import { expect, test } from './support.mjs';

const fixtureTools = createRequire(import.meta.url)('../../scripts/location-fixture.js');
const fixture = JSON.parse(fs.readFileSync(fixtureTools.FIXTURE_FILE, 'utf8'));
const [toulouse] = JSON.parse(fixture.answers['/v1/cities'].text).cities;
const lyon = { ...toulouse, id: 'lyon', name: 'Lyon', center: { lat: 45.76, lon: 4.84 }, credits: ['TCL'] };
const rennes = { ...toulouse, id: 'rennes', name: 'Rennes', available: false };

// The shown one of the two places (header on computers, welcome on phones) that say the city
const cityOf = page => page.locator('[data-city]:visible');

// The service serving these cities, at the fixture's time; the paths asked are kept in window.__paths. cities: null, the
// list fails until window.__citiesBack
async function serve(page, cities) {
    const answers = { ...fixture.answers, '/v1/cities': { status: 200, text: JSON.stringify({ cities: cities ?? [toulouse] }) } };
    for (const route of ['proposals', 'place']) answers[`/v1/lyon/${route}`] = answers[`/v1/toulouse/${route}`];
    await page.route('https://tile.openstreetmap.org/**', route => route.fulfill({ status: 204 }));
    await page.addInitScript(fixtureTools.preload, { baseUrl: fixtureTools.BASE_URL, now: fixture.now, answers });
    await page.addInitScript(failing => {
        const replayed = window.fetch;
        window.__paths = [];
        window.fetch = (input, init) => {
            const { pathname } = new URL(input, location.href);
            window.__paths.push(pathname);
            if (failing && pathname === '/v1/cities' && !window.__citiesBack) return Promise.reject(new TypeError('network'));
            return replayed(input, init);
        };
    }, !cities);
}

test('one city served: its name, nothing to choose', async ({ app }) => {
    await app.page.goto('/');
    await expect(cityOf(app.page)).toHaveText('Toulouse');
    await expect(app.page.locator('.city-select')).toHaveCount(0);
    await expect(app.page).toHaveTitle(/, à Toulouse$/);
});

test('another city: its own address, remembered, and its own engine asked', async ({ page }) => {
    await serve(page, [toulouse, lyon, rennes]);
    await page.goto('/');
    const select = cityOf(page).locator('select');
    await expect(select).toHaveValue('toulouse');
    expect(await select.locator('option').allTextContents()).toEqual(['Toulouse', 'Lyon', 'Rennes (indisponible)']);
    await expect(select.locator('option[value="rennes"]')).toBeDisabled();

    await select.selectOption('lyon');
    await expect(page).toHaveURL(/\/lyon$/);
    await expect(cityOf(page).locator('select')).toHaveValue('lyon');
    await expect(page).toHaveTitle(/, à Lyon$/);
    await expect(page.locator('[data-credits]')).toHaveText('TCL');

    if (await page.locator('#start').isVisible()) await page.locator('#start').click();
    await fixtureTools.runComputation({ evaluate: expression => page.evaluate(expression) }, fixture.scenario);
    const paths = await page.evaluate(() => window.__paths);
    expect(paths).toContain('/v1/lyon/places');
    expect(paths).toContain('/v1/lyon/proposals');
    expect(paths.filter(path => path.includes('toulouse'))).toEqual([]);

    // Back at the site's address, from a page of the site: the city chosen last
    await page.goto('/legal');
    await page.locator('.nav-logo').click();
    await expect(page).toHaveURL(/\/lyon$/);
});

test('a city\'s address opens it, without changing the one remembered', async ({ page }) => {
    await serve(page, [toulouse, lyon]);
    await page.goto('/lyon');
    await expect(cityOf(page).locator('select')).toHaveValue('lyon');
    expect(await page.evaluate(() => localStorage.length)).toBe(0);
    await page.goto('/');
    await expect(cityOf(page).locator('select')).toHaveValue('toulouse');
});

test('an address that is no city: the first one, at the site\'s address', async ({ page }) => {
    await serve(page, [toulouse, lyon]);
    await page.goto('/atlantis?x=1');
    await expect(cityOf(page).locator('select')).toHaveValue('toulouse');
    expect(new URL(page.url()).pathname).toBe('/');
});

test('the service down as the page opens: the city is asked again at the first use', async ({ page }) => {
    await serve(page, null);
    await page.goto('/');
    if (await page.locator('#start').isVisible()) await page.locator('#start').click();
    const address = page.locator('#participants .participant').nth(0).locator('[name="address"]');
    await address.dispatchEvent('pointerdown');
    await expect(page.locator('.status-message:visible')).toContainText('indisponible');
    await page.evaluate(() => { window.__citiesBack = true; });
    await address.dispatchEvent('pointerdown');
    await expect(page.locator('.status-message:visible')).toHaveCount(0);
    await fixtureTools.runComputation({ evaluate: expression => page.evaluate(expression) }, fixture.scenario);
});
