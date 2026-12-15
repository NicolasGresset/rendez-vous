// The feedback (js/feedback.js): its dialog, what it sends, and its replay (scripts/replay-feedback.js)
import fs from 'node:fs';
import { createRequire } from 'node:module';
import { expect, test } from './support.mjs';

const require = createRequire(import.meta.url);
const { replayScript } = require('../../scripts/replay-feedback.js');
const { FIXTURE_FILE } = require('../../scripts/location-fixture.js');

const dialog = app => app.page.locator('#feedback');
const footerLink = app => app.page.locator('.footer a', { hasText: 'donner un avis' });
const sent = async app => (await app.calls()).feedbacks || [];
const star = (app, n) => dialog(app).locator('.feedback-star').nth(n - 1);

test('the footer opens the feedback; a rating alone is sent, without any state', async ({ app }) => {
    await footerLink(app).click();
    await expect(dialog(app)).toBeVisible();
    await expect(dialog(app).locator('.feedback-state')).toBeHidden(); // nobody placed: nothing to join
    await expect(dialog(app).locator('.feedback-summary li')).toHaveCount(1);
    await star(app, 4).click();
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-thanks')).toBeVisible();
    const [body] = await sent(app);
    expect(body).toEqual({ phone: await app.page.evaluate(() => matchMedia('(max-width: 768px)').matches), rating: 4 });
    await dialog(app).getByRole('button', { name: 'Fermer' }).click();
    await expect(dialog(app)).toBeHidden();
});

test('nothing to say: the visitor is told, nothing is sent; a star clicked again takes the rating back', async ({ app }) => {
    await footerLink(app).click();
    await star(app, 3).click();
    await expect(dialog(app).locator('[name="rating"][value="3"]')).toBeChecked();
    await star(app, 3).click();
    await expect(dialog(app).locator('[name="rating"]:checked')).toHaveCount(0);
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-status')).toHaveText('Choisissez une note ou écrivez un commentaire.');
    expect(await sent(app)).toEqual([]);
});

test('the positions entered are joined only when the box is ticked', async ({ app }) => {
    await app.fill();
    await footerLink(app).click();
    await expect(dialog(app).locator('.feedback-state')).toBeVisible();
    await expect(dialog(app).locator('[name="consent"]')).not.toBeChecked();
    await dialog(app).locator('[name="comment"]').fill('  Le champ adresse est trop petit  ');
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-thanks')).toBeVisible();
    await dialog(app).getByRole('button', { name: 'Fermer' }).click();

    await footerLink(app).click();
    await expect(dialog(app).locator('[name="comment"]')).toHaveValue(''); // sent, so emptied
    await dialog(app).locator('[name="comment"]').fill('Encore');
    await dialog(app).locator('[name="consent"]').check();
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-thanks')).toBeVisible();

    const [without, withState] = await sent(app);
    expect(without.comment).toBe('Le champ adresse est trop petit');
    expect(without.state).toBeUndefined();
    expect(withState.state.participants).toHaveLength(3);
    expect(withState.state.participants[1].people).toBe(2);
    expect(withState.state.answer).toBeUndefined();
    expect(withState.state.meetingTime).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d$/);
});

test('under the results: the result shown is joined, the places asked since and the one chosen included', async ({ app }) => {
    await app.run();
    await app.page.locator('.zone-others summary').click();
    await app.page.locator('.zone-other', { hasText: 'calculer' }).first().click();
    await expect(app.page.locator('.location-best')).toBeVisible();
    await app.page.locator('#result-feedback').click();
    // What is sent follows the box
    const summary = dialog(app).locator('.feedback-summary li');
    await dialog(app).locator('.feedback-details summary').click();
    await expect(summary).toHaveCount(2);
    await expect(summary.nth(1)).toHaveText('Ni les positions ni le résultat : la case n\'est pas cochée.');
    await dialog(app).locator('[name="consent"]').check();
    await expect(summary).toHaveCount(5);
    const names = await app.page.locator('.proposal-name').allTextContents();
    await expect(summary.nth(3)).toContainText(names.join(', '));
    await expect(summary.nth(4)).toContainText(await app.page.locator('.location-best strong').textContent());
    await dialog(app).locator('[name="consent"]').uncheck();
    await expect(summary).toHaveCount(2);
    await dialog(app).locator('[name="consent"]').check();
    await star(app, 2).click();
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-thanks')).toBeVisible();

    const fixture = JSON.parse(fs.readFileSync(FIXTURE_FILE, 'utf8'));
    const { bodies, feedbacks: [body] } = await app.calls();
    const { state } = body;
    expect(state.participants).toEqual(bodies[0].participants);
    expect([state.meetingTime, state.placeType]).toEqual([bodies[0].meetingTime, bodies[0].placeType]);
    expect(state.answer).toEqual(JSON.parse(fixture.answers['/v1/toulouse/proposals'].text));
    expect(state.places).toEqual([JSON.parse(fixture.answers['/v1/toulouse/place'].text)]);
    expect(state.selected).toBeGreaterThanOrEqual(state.answer.places.length); // another place of a zone
});

test('a refusal is told, the text kept to try again', async ({ app }) => {
    await app.fail('feedback', { status: 429, body: { error: 'rate_limited', retryAfter: 3000 } });
    await footerLink(app).click();
    await dialog(app).locator('[name="comment"]').fill('Bien');
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-status')).toHaveText('Beaucoup d\'avis d\'affilée : réessayez dans 50 min.');
    await expect(dialog(app).locator('[name="comment"]')).toHaveValue('Bien');
    await expect(dialog(app).locator('.feedback-thanks')).toBeHidden();
});

test('from another page, the footer\'s link opens the feedback on the tool', async ({ app }) => {
    await app.page.goto('/legal');
    await app.page.locator('.footer a', { hasText: 'donner un avis' }).click();
    await expect(dialog(app)).toBeVisible();
    expect(new URL(app.page.url()).hash).toBe(''); // a reload does not open it again
});

test('a feedback is replayed as the visitor saw it, without any call', async ({ app, context }) => {
    await app.run();
    await app.page.locator('.zone-others summary').click();
    await app.page.locator('.zone-other', { hasText: 'calculer' }).first().click();
    const chosen = await app.page.locator('.location-best strong').textContent();
    const proposals = await app.page.locator('.proposal-name').allTextContents();
    await app.page.locator('#result-feedback').click();
    await dialog(app).locator('[name="comment"]').fill('À rejouer');
    await dialog(app).locator('[name="consent"]').check();
    await dialog(app).getByRole('button', { name: 'Envoyer' }).click();
    await expect(dialog(app).locator('.feedback-thanks')).toBeVisible();
    const [body] = await sent(app);
    // As the API stores it, received a few minutes after the recording
    const fixture = JSON.parse(fs.readFileSync(FIXTURE_FILE, 'utf8'));
    const stored = { received: new Date(fixture.now + 5 * 60000).toISOString(), comment: body.comment, phone: body.phone, state: body.state };

    const page = await context.newPage(); // without the fixture's replay of the API
    const errors = [];
    const outside = [];
    page.on('pageerror', e => errors.push(e.message));
    page.on('request', r => { if (r.url().includes('/v1/') || r.url().includes('geopf')) outside.push(r.url()); });
    await page.route('https://tile.openstreetmap.org/**', route => route.fulfill({ status: 204 }));
    await page.addInitScript({ content: replayScript(stored) });
    await page.goto('/');
    await expect(page.locator('.proposal-name')).toHaveText(proposals);
    await expect(page.locator('.location-best strong')).toHaveText(chosen);
    await expect(page.locator('#participants .participant')).toHaveCount(3);
    expect(await page.locator('[name="place-type"]:checked').getAttribute('value')).toBe(body.state.placeType);
    expect(await page.locator('#slot').textContent()).toBe(body.state.meetingTime.slice(11));
    expect(outside).toEqual([]);
    expect(errors).toEqual([]);
    await page.close();
});
