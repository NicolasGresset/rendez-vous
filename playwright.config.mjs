// Browser tests (tests/e2e): the page served by the dev server, API answers replayed from the fixture, so
// no call to any service and no quota. WebKit needs system libraries: on GitHub only (CI is set there).
import { defineConfig, devices } from '@playwright/test';

const CI = !!process.env.CI;
// Another port when 3001 is taken by a dev server to leave alone: BASE_URL=http://localhost:3002 npm run test:e2e
const BASE_URL = process.env.BASE_URL || 'http://localhost:3001';

export default defineConfig({
    testDir: 'tests/e2e',
    testMatch: '*.spec.mjs',
    timeout: 60000,
    forbidOnly: CI,
    // GitHub's machines are slow enough for timing-sensitive tests to fail now and then (see CLAUDE.md, Open topics)
    retries: CI ? 1 : 0,
    workers: CI ? 2 : undefined,
    reporter: CI ? [['list'], ['html', { open: 'never' }]] : 'list',
    use: { baseURL: BASE_URL, trace: 'retain-on-failure', screenshot: 'only-on-failure' },
    // No API behind it: what a test does not answer itself fails, rather than calling the real one
    webServer: { command: 'node scripts/dev-server.js', env: { API_URL: 'http://127.0.0.1:9', PORT: new URL(BASE_URL).port }, url: BASE_URL, reuseExistingServer: !CI },
    projects: [
        { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
        { name: 'mobile-chrome', use: { ...devices['Pixel 7'] } },
        ...(CI ? [{ name: 'mobile-safari', use: { ...devices['iPhone 15'] } }] : []),
    ],
});
