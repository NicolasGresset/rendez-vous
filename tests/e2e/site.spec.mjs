import { expect, test } from '@playwright/test';

test('the legal page is served at its clean URL, with the Content-Security-Policy', async ({ page, request }) => {
    const response = await page.goto('/legal');
    expect(response.status()).toBe(200);
    expect(response.headers()['content-security-policy']).toContain("default-src 'self'");
    await expect(page.locator('h1')).toBeVisible();
    const old = await request.get('/legal.html', { maxRedirects: 0 });
    expect(old.status()).toBe(308);
});

test('the page loads nothing from a third party but the map tiles', async ({ page }) => {
    const hosts = new Set();
    page.on('request', r => hosts.add(new URL(r.url()).hostname));
    await page.route('https://tile.openstreetmap.org/**', route => route.abort());
    await page.goto('/', { waitUntil: 'load' });
    await page.waitForTimeout(500);
    hosts.delete('tile.openstreetmap.org');
    hosts.delete('localhost');
    expect([...hosts]).toEqual([]);
});

test('how it works: reached from the navigation, served at its clean URL, every figure there', async ({ page, request }) => {
    const problems = [];
    page.on('pageerror', e => problems.push(e.message));
    await page.addInitScript(() => document.addEventListener('securitypolicyviolation',
        e => console.error(`CSP ${e.violatedDirective} ${e.blockedURI}`)));
    page.on('console', m => { if (m.type() === 'error') problems.push(m.text()); });
    await page.route('https://tile.openstreetmap.org/**', route => route.abort());
    await page.goto('/');
    await page.locator('.nav-explainer a').click();
    await expect(page).toHaveURL(/\/comment-ca-marche$/);
    // Only this page's errors: leaving the home page aborts its calls
    problems.length = 0;
    await page.reload();
    await expect(page.locator('h1')).toHaveText('Comment fonctionne Rendez-vous ?');
    const sources = await page.locator('.article-content img').evaluateAll(images => images.map(i => i.getAttribute('src')));
    expect(sources.length).toBeGreaterThan(10);
    for (const src of sources) expect((await request.get(`/${src}`)).status(), src).toBe(200);
    const old = await request.get('/comment-ca-marche.html', { maxRedirects: 0 });
    expect(old.status()).toBe(308);
    expect(problems).toEqual([]);
});

test('phones: the link to how it works is in the navigation on the welcome only', async ({ page }) => {
    await page.route('https://tile.openstreetmap.org/**', route => route.abort());
    await page.goto('/');
    test.skip(!await page.evaluate(() => matchMedia('(max-width: 768px)').matches), 'phones only');
    await expect(page.locator('.nav-explainer')).toBeVisible();
    await page.evaluate(() => { document.body.dataset.step = 'participants'; });
    await expect(page.locator('.nav-explainer')).toBeHidden();
    await expect(page.locator('.footer a[href="comment-ca-marche"]')).toBeAttached();
});
