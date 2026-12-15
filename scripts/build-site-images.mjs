// build-site-images.mjs - The image shown when the site's link is shared (Open Graph, 1200 x 630) and the icons drawn
// from favicon.svg, as files served with the page (assets/img/site). Run after changing one of them:
//
//   node scripts/build-site-images.mjs      needs Playwright's Chromium (npx playwright install chromium --only-shell)
//
// The picture is drawn here, not a screenshot: a map's tiles would need OpenStreetMap's credit in it.
import fs from 'node:fs';
import { chromium } from '@playwright/test';

const ROOT = new URL('../', import.meta.url);
const OUTPUT = new URL('assets/img/site/', ROOT);
const read = path => fs.readFileSync(new URL(path, ROOT));
const icon = read('favicon.svg').toString();
const font = read('assets/fonts/atkinson-hyperlegible-next-latin.woff2').toString('base64');

// Three people, in the colors of the page's participants, whose ways meet at the place. Messaging apps may crop the image to
// its central square (WhatsApp, seen 2026-12-15): all that matters is inside, x from 285 to 915
const WAYS = [
    { color: '#2563EB', start: [370, 270], path: 'M370 270 H450 Q480 270 480 300 V390 Q480 450 540 450 H600' },
    { color: '#9333EA', start: [830, 250], path: 'M830 250 V330 Q830 360 800 360 H640 Q600 360 600 400 V450' },
    { color: '#0F766E', start: [800, 545], path: 'M800 545 H640 Q600 545 600 505 V460' },
];
const PLACE = [600, 450];
const person = ({ color, start: [x, y] }, k) => `<circle cx="${x}" cy="${y}" r="34" fill="${color}" stroke="#fff" stroke-width="6"/>
    <text x="${x}" y="${y + 12}" text-anchor="middle" font-size="34" font-weight="700" fill="#fff">${k + 1}</text>`;
const lines = (from, step, end, d) => Array.from({ length: Math.ceil((end - from) / step) }, (_, k) => d(from + k * step)).join(' ');
const share = `<style>
    @font-face { font-family: Atkinson; src: url(data:font/woff2;base64,${font}); font-weight: 200 800; }
    body { margin: 0; background: #F5F8FF; font-family: Atkinson; } svg { display: block; }</style>
<svg width="1200" height="630" viewBox="0 0 1200 630">
    <path d="${lines(250, 100, 630, y => `M0 ${y} H1200`)} ${lines(50, 110, 1200, x => `M${x} 190 V630`)}" stroke="#DCE6F7" stroke-width="10"/>
    <rect width="1200" height="185" fill="#F5F8FF"/>
    <text x="600" y="128" text-anchor="middle" font-size="84" font-weight="700" fill="#0C1A2E">On se voit où\u00A0?</text>
    ${WAYS.map(w => `<path d="${w.path}" fill="none" stroke="${w.color}" stroke-width="14" stroke-linecap="round"/>`).join('')}
    ${WAYS.map(person).join('')}
    <svg x="${PLACE[0] - 80}" y="${PLACE[1] - 152}" width="160" height="160" viewBox="0 0 64 64">${icon}</svg>
</svg>`;
const square = (size, margin, background) => `<style>body { margin: 0; background: ${background}; }
    svg { display: block; width: ${size - 2 * margin}px; margin: ${margin}px; }</style>${icon}`;

const browser = await chromium.launch();
const shoot = async (name, width, height, html) => {
    const page = await browser.newPage({ viewport: { width, height } });
    await page.setContent(html);
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: new URL(name, OUTPUT).pathname, omitBackground: true });
    await page.close();
};
fs.mkdirSync(OUTPUT, { recursive: true });
await shoot('share.png', 1200, 630, share);
await shoot('icon-48.png', 48, 48, square(48, 0, 'transparent'));      // browsers and search engines without SVG icons
await shoot('icon-180.png', 180, 180, square(180, 24, '#F5F8FF'));     // a phone's home screen, opaque
await browser.close();
