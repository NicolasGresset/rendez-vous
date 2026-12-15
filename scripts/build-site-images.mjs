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

// Three people, in the colors of the page's participants, whose ways meet at the place
const WAYS = [
    { color: '#2563EB', start: [70, 120], path: 'M70 120 H190 Q220 120 220 150 V230 Q220 290 290 290' },
    { color: '#9333EA', start: [500, 80], path: 'M500 80 V170 Q500 200 470 200 H340 Q300 200 300 240 V290' },
    { color: '#0F766E', start: [430, 500], path: 'M430 500 H340 Q300 500 300 460 V300' },
];
const PLACE = [300, 290];
const person = ({ color, start: [x, y] }, k) => `<circle cx="${x}" cy="${y}" r="32" fill="${color}" stroke="#fff" stroke-width="6"/>
    <text x="${x}" y="${y + 11}" text-anchor="middle" font-size="32" font-weight="700" fill="#fff">${k + 1}</text>`;
const drawing = `<svg viewBox="0 0 570 570" width="570" height="570">
    ${[90, 200, 310, 400, 480].map(v => `<path d="M0 ${v} H700 M${v} -100 V700" stroke="#DCE6F7" stroke-width="10"/>`).join('')}
    ${WAYS.map(w => `<path d="${w.path}" fill="none" stroke="${w.color}" stroke-width="13" stroke-linecap="round"/>`).join('')}
    ${WAYS.map(person).join('')}
    <svg x="${PLACE[0] - 70}" y="${PLACE[1] - 134}" width="140" height="140" viewBox="0 0 64 64">${icon}</svg>
</svg>`;
const share = `<style>
    @font-face { font-family: Atkinson; src: url(data:font/woff2;base64,${font}); font-weight: 200 800; }
    body { margin: 0; width: 1200px; height: 630px; display: flex; align-items: center; background: #F5F8FF; color: #0C1A2E;
        font-family: Atkinson; overflow: hidden; }
    div { flex: 1; padding-left: 72px; } h1 { font-size: 82px; line-height: 1.05; margin: 0 0 28px; }
    p { font-size: 36px; line-height: 1.35; margin: 0; color: #3A5070; } b { display: block; margin-top: 44px; font-size: 32px; color: #1D4ED8; }
    body > svg { margin: 0 30px; overflow: visible; } </style>
    <div><h1>On se voit<br>où&nbsp;?</h1><p>Le lieu le plus rapide<br>à rejoindre pour tout<br>le groupe.</p><b>onsevoitou.fr</b></div>${drawing}`;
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
