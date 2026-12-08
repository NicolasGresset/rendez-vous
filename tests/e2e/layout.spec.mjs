import { expect, test } from './support.mjs';

const phone = page => page.evaluate(() => matchMedia('(max-width: 768px)').matches);

test('the page\'s own font is loaded and used', async ({ app }) => {
    const { page } = app;
    await page.evaluate(() => document.fonts.ready);
    const loaded = await page.evaluate(() => [...document.fonts]
        .some(face => face.family.replace(/"/g, '') === 'Atkinson Hyperlegible Next' && face.status === 'loaded'));
    expect(loaded).toBe(true);
    await expect(page.locator('#add-participant')).toHaveCSS('font-family', /Atkinson Hyperlegible Next/);
});

test('phones: the form starts in the first 15 % of the screen', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    const top = await page.locator('.location-card').first().evaluate(card => card.getBoundingClientRect().top);
    expect(top).toBeLessThan(0.15 * page.viewportSize().height);
});

test('phones: the modes are icons, on one line with the people chip, their names kept for screen readers', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    const chips = app.row(0).locator('.participant-options .chip:visible');
    await expect(chips).toHaveCount(5);
    const tops = await chips.evaluateAll(list => list.map(chip => Math.round(chip.getBoundingClientRect().top)));
    expect(new Set(tops).size).toBe(1);
    await expect(app.row(0).locator('.chip--mode .chip-icon').first()).toBeVisible();
    await expect(app.row(0).getByRole('checkbox', { name: 'vélo' })).toHaveCount(1);
});
