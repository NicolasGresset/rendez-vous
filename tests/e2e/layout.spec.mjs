import { expect, test } from './support.mjs';

const phone = page => page.evaluate(() => matchMedia('(max-width: 768px)').matches);

test('the page\'s own font is loaded and used', async ({ app }) => {
    const { page } = app;
    await page.evaluate(() => document.fonts.ready);
    const loaded = await page.evaluate(() => [...document.fonts]
        .some(face => face.family.replace(/"/g, '') === 'Atkinson Hyperlegible Next' && face.status === 'loaded'));
    expect(loaded).toBe(true);
    expect(await page.evaluate(() => getComputedStyle(document.querySelector('#add-participant')).fontFamily))
        .toContain('Atkinson Hyperlegible Next');
});

test('phones: the form starts in the first 15 % of the screen', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    const top = await page.locator('.location-card').first().evaluate(card => card.getBoundingClientRect().top);
    expect(top).toBeLessThan(0.15 * page.viewportSize().height);
});
