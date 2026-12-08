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

// The navigation, the one-line header and the step count have a fixed height, whatever the screen's: 135 px on a Galaxy
// A33 (15 % of its 915, 2026-12-08; 245 px before). In pixels: emulated phones have different heights (iPhone 15: 659)
test('phones: the form starts within 140 px of the top', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    const top = await page.locator('.location-card').first().evaluate(card => card.getBoundingClientRect().top);
    expect(top).toBeLessThan(140);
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

// Phones: one screen at a time (js/steps.js)
const participantsCard = app => app.page.locator('.location-participants');
const meetingCard = app => app.page.locator('.location-meeting');
const mapCard = app => app.page.locator('.location-map-card');
const results = app => app.page.locator('#location-results');

test('phones: a welcome first, saying what the tool does, then the form by its button', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    await page.goBack(); // the fixture went past the welcome
    await expect(page.locator('.location-welcome')).toBeVisible();
    await expect(participantsCard(app)).toBeHidden();
    await expect(page.locator('.location-step-bar')).toBeHidden();
    await page.locator('#start').click();
    await expect(page.locator('.location-welcome')).toBeHidden();
    await expect(page.locator('.page-header-intro')).toBeHidden(); // said by the welcome
    await expect(participantsCard(app)).toBeVisible();
    await expect(meetingCard(app)).toBeHidden();
    await expect(mapCard(app)).toBeHidden();
    await expect(app.page.locator('#step-count')).toHaveText('Étape 1 sur 3');
    await expect(app.page.locator('#step-back')).toBeHidden();
});

test('phones: place and time once two participants are placed; back by the button or the phone\'s', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    await page.locator('#to-meeting').click({ force: true }); // blocked, it says why
    await expect(page.locator('#participants-status')).toContainText('au moins deux');
    await expect(meetingCard(app)).toBeHidden();
    await app.fill();
    await expect(page.locator('#participants-status')).toBeHidden();
    await page.locator('#to-meeting').click();
    await expect(meetingCard(app)).toBeVisible();
    await expect(participantsCard(app)).toBeHidden();
    await expect(page.locator('#step-count')).toHaveText('Étape 2 sur 3');
    await expect(page.locator('#step-back')).toHaveText('← Participants');
    await page.locator('#step-back').click();
    await expect(participantsCard(app)).toBeVisible();
    await page.locator('#to-meeting').click();
    await page.goBack();
    await expect(participantsCard(app)).toBeVisible();
    await expect(meetingCard(app)).toBeHidden();
    await page.goForward();
    await expect(meetingCard(app)).toBeVisible();
});

test('phones: the proposals, then the map; back to the question as it was', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    const backTop = () => page.locator('#step-back').evaluate(button => Math.round(button.getBoundingClientRect().top));
    await app.fill();
    await page.locator('#to-meeting').click();
    const onMeeting = await backTop();
    await app.start();
    await expect(results(app)).toBeVisible();
    await expect(meetingCard(app)).toBeHidden();
    // The back button at the same place as on place and time, above the screen
    expect(await backTop()).toBe(onMeeting);
    // The result is a place to share: the proposals first, the map after them
    const map = await page.locator('#location-map').boundingBox();
    expect(map.width).toBeGreaterThan(200);
    expect(map.y).toBeGreaterThan((await results(app).boundingBox()).y);
    await expect(page.locator('#step-back')).toHaveText('← Lieu et horaire');
    await expect(page.locator('#step-count')).toHaveText('Étape 3 sur 3');
    await page.locator('#step-back').click();
    await expect(meetingCard(app)).toBeVisible();
    await expect(results(app)).toBeHidden();
    await expect(page.locator('[name="place-type"]:checked')).toHaveValue(app.scenario.placeType);
    await page.goForward();
    await expect(results(app)).toBeVisible();
});

test('phones: results made stale are not shown again by the forward button', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    await app.fill();
    await page.locator('#to-meeting').click();
    await app.start();
    await expect(results(app)).toBeVisible();
    await page.goBack();
    await page.locator('.location-meeting .chip', { hasText: 'cafés' }).click();
    await page.goForward();
    await expect(meetingCard(app)).toBeVisible();
    await expect(mapCard(app)).toBeHidden();
});

test('computers: everything at once, no screens and no history entry', async ({ app }) => {
    const { page } = app;
    test.skip(await phone(page), 'computers only');
    await expect(participantsCard(app)).toBeVisible();
    await expect(meetingCard(app)).toBeVisible();
    await expect(mapCard(app)).toBeVisible();
    await expect(page.locator('#to-meeting')).toBeHidden();
    const before = await page.evaluate(() => window.history.length);
    await app.run();
    await expect(participantsCard(app)).toBeVisible();
    expect(await page.evaluate(() => window.history.length)).toBe(before);
});

test('phones: the text of the results is 16 px, their titles a clear step above', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    await app.run();
    const size = selector => page.locator(selector).first().evaluate(el => parseFloat(window.getComputedStyle(el).fontSize));
    expect(await size('.trip-card')).toBeGreaterThanOrEqual(16);
    expect(await size('#location-results .chart-title') / await size('.trip-card-title')).toBeGreaterThanOrEqual(1.25);
});

// A Galaxy A33 with the system's larger font (Firefox follows it): 360 px wide, text at 125 %
test('narrow phones with a large font: modes and people on one line, the disc and the remove button level with the field', async ({ app }) => {
    const { page } = app;
    test.skip(!await phone(page), 'phones only');
    await page.setViewportSize({ width: 360, height: 800 });
    await page.evaluate(() => { document.documentElement.style.fontSize = '125%'; });
    const middle = locator => locator.evaluate(el => {
        const box = el.getBoundingClientRect();
        return box.top + box.height / 2;
    });
    const row = app.row(0);
    const chips = await row.locator('.participant-options .chip:visible').all();
    const lines = await Promise.all(chips.map(middle));
    expect(Math.max(...lines) - Math.min(...lines)).toBeLessThan(4);
    const field = await middle(row.locator('.address-group'));
    expect(Math.abs(await middle(row.locator('[data-action="remove"]')) - field)).toBeLessThan(3);
    expect(Math.abs(await middle(row.locator('.participant-number')) - field)).toBeLessThan(3);
    // The disc is not the fieldset's legend (Safari puts a legend on its border): the name is kept for screen readers
    await expect(page.getByRole('group', { name: 'participant 1' })).toHaveCount(1);
});

test('two participants on phones, three on computers; on phones, the first screen fits without scrolling', async ({ app }) => {
    const { page } = app;
    const isPhone = await phone(page);
    await expect(page.locator('#participants .participant')).toHaveCount(isPhone ? 2 : 3);
    if (!isPhone) return;
    const bottom = await page.locator('#to-meeting').evaluate(button => button.getBoundingClientRect().bottom);
    expect(bottom).toBeLessThanOrEqual(page.viewportSize().height);
});
