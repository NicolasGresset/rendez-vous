// kesako-search-shots.js - Screenshots of the address field's suggestions for docs/kesako.md (docs/img/kesako/): a
// place found in the local file, and an address completed by the IGN Géoplateforme (one of its calls per shot).
// Needs the dev server (BASE_URL), Firefox and ImageMagick. Usage: node scripts/eval/kesako-search-shots.js

import path from 'path';
import { spawnSync } from 'child_process';
import { createRequire } from 'module';

const require = createRequire(import.meta.url);
const { withFirefox } = require('../firefox-bidi.js');

const BASE_URL = process.env.BASE_URL || 'http://localhost:3001';
const OUT = new URL('../../docs/img/kesako/', import.meta.url).pathname;
const SHOTS = [{ file: 'recherche-lieu', query: 'jean jau', wait: 250 }, { file: 'recherche-adresse', query: '3 place du capitole', wait: 2500 }];

await withFirefox(async ({ send, context, evaluate, screenshot, errors }) => {
    for (const shot of SHOTS) {
        await send('browsingContext.navigate', { context, url: `${BASE_URL}/`, wait: 'complete' });
        await new Promise(resolve => setTimeout(resolve, 2500)); // the places file
        await evaluate(`(() => {
            const input = document.querySelector('#participants .participant [name="address"]');
            input.scrollIntoView({ block: 'start' });
            window.scrollBy(0, -20);
            input.focus();
            input.value = ${JSON.stringify(shot.query)};
            input.dispatchEvent(new Event('input', { bubbles: true }));
        })()`);
        await new Promise(resolve => setTimeout(resolve, shot.wait));
        const raw = await screenshot(`kesako-${shot.file}.png`);
        const out = path.join(OUT, `${shot.file}.png`);
        if (spawnSync('convert', [raw, '-crop', '640x520+0+0', '-dither', 'None', '-colors', '128', `PNG8:${out}`], { stdio: 'inherit' }).status !== 0) {
            throw new Error('convert failed');
        }
        console.log(out);
    }
    // Leaving the page for the next shot aborts the suggestions' pending call: not a fault of the page
    const real = errors.filter(e => !/NetworkError when attempting to fetch/.test(e));
    if (real.length) throw new Error(`page errors: ${real.join('; ')}`);
}, { width: 1280, height: 900, finePointer: true });
