// kesako-estimate-cost.js - Cost of MOTIS's estimate (one-to-many-intermodal, forward from 18:00) for one person
// toward N bars drawn at random, N from 1 to every bar, several runs each, one call at a time; for docs/kesako.md.
// Needs a local MOTIS (MOTIS_URL) on a timetable holding EVAL_DATE. Writes EVAL_DIR/estimate-cost.json.
// Usage: node scripts/eval/kesako-estimate-cost.js

import fs from 'fs';
import os from 'os';
import path from 'path';
import { CATEGORIES } from './common.js';
import { drawGroups } from './kesako.js';

const MOTIS_URL = process.env.MOTIS_URL || 'http://localhost:8080';
const DATE = process.env.EVAL_DATE || '2026-12-15';
const EVAL_DIR = process.env.EVAL_DIR || path.join(os.homedir(), 'motis', 'kesako', 'eval');
const GROUP = process.env.GROUP || 'K19';
const RUNS = 7;
const SIZES = [1, 2, 5, 10, 20, 50, 100, 200];

const data = JSON.parse(fs.readFileSync(new URL('../../data/pois-toulouse.json', import.meta.url)));
const barCategories = new Set(CATEGORIES.bar);
const bars = data.places.filter(p => barCategories.has(p.category));
const person = drawGroups().find(g => g.id === GROUP).points[0];
const departure = new Date(`${DATE}T18:00:00+01:00`).toISOString();

// Reproducible shuffle (mulberry32), a different subset for every run
function random(seed) {
    let a = seed;
    return () => {
        a = (a + 0x6D2B79F5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}
const next = random(20261209);
const sample = n => bars.map(b => [next(), b]).sort((x, y) => x[0] - y[0]).slice(0, n).map(([, b]) => b);

async function estimate(targets) {
    const start = process.hrtime.bigint();
    const res = await fetch(`${MOTIS_URL}/api/experimental/one-to-many-intermodal`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ one: `${person.lat},${person.lon}`, many: targets.map(b => `${b.lat},${b.lon}`),
            time: departure, arriveBy: false }),
    });
    if (!res.ok) throw new Error(`MOTIS ${res.status}`);
    const body = await res.json();
    if (body.transit_durations.length !== targets.length) throw new Error('answer of another length');
    return Number(process.hrtime.bigint() - start) / 1e6;
}

await estimate(sample(10)); // warm-up
const sizes = [...SIZES, bars.length];
const runs = [];
for (let r = 0; r < RUNS; r++) {
    for (const n of sizes) runs.push({ n, ms: await estimate(sample(n)) });
}
for (const n of sizes) {
    const ms = runs.filter(x => x.n === n).map(x => x.ms).sort((a, b) => a - b);
    console.log(`${String(n).padStart(4)} bars: median ${ms[Math.floor(ms.length / 2)].toFixed(0)} ms, ${ms[0].toFixed(0)}–${ms.at(-1).toFixed(0)}`);
}
fs.writeFileSync(path.join(EVAL_DIR, 'estimate-cost.json'),
    JSON.stringify({ date: DATE, group: GROUP, person: person.name, bars: bars.length, runs }, null, 1));
