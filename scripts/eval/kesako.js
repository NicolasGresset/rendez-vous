// kesako.js - Measures for docs/kesako.md: four ways of picking a bar, on 30 groups of 3 people drawn at random
// (fixed seed), everyone by bike, then everyone on foot + transit, Tuesday 19:00. For each method, the first bar's
// score against the best bar of the file (from an oracle of exact times to every bar) and the time it takes:
//   weber:  the bar closest to the geometric median of the starting points (Weiszfeld), as the crow flies;
//   bary:   the former page: 8 bars around the barycenter, closest first, 700 m apart (engine.js, removed);
//   brute:  every bar exact (the oracle itself, timed with the middleware's 6 MOTIS calls at once);
//   zones:  the service, asked to a local middleware (API_URL).
// Needs a local MOTIS (MOTIS_URL) on a timetable holding EVAL_DATE, and the middleware on it.
// Usage: node scripts/eval/kesako.js groups | oracle | compare [--json FILE]

import fs from 'fs';
import os from 'os';
import path from 'path';
import { CATEGORIES, LATE_TOLERANCE_MIN, forEachLimited, transitTrip } from './common.js';
import { streetDurations } from './motis.js';
import { METRICS } from './scoring.js';

const DATE = process.env.EVAL_DATE || '2026-12-15';
const SLOT = '19:00';
const SLOT_TO = `19:${String(LATE_TOLERANCE_MIN).padStart(2, '0')}`;
const EVAL_DIR = process.env.EVAL_DIR || path.join(os.homedir(), 'motis', 'kesako', 'eval');
const API_URL = process.env.API_URL || 'http://localhost:8090';
const GROUPS = 30;
const SEED = 20261208;
const MIN_APART_M = 2000; // between any two people of a group
const MAX_APART_M = 15000;
const MOTIS_PARALLEL = 6; // middleware/motis.go: calls at once for one computation
const FORMER_PARALLEL = 3; // the former page's Transitous calls at once
const CONFIGS = { bike: ['bike'], transit: ['walk', 'transit'] };

const data = JSON.parse(fs.readFileSync(new URL('../../data/pois-toulouse.json', import.meta.url)));
const barCategories = new Set(CATEGORIES.bar);
const bars = data.places.filter(p => barCategories.has(p.category));

// Great-circle distance in meters
export function distanceM(a, b) {
    const rad = deg => deg * Math.PI / 180;
    const h = Math.sin(rad(b.lat - a.lat) / 2) ** 2
        + Math.cos(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.sin(rad(b.lon - a.lon) / 2) ** 2;
    return 2 * 6371000 * Math.asin(Math.sqrt(h));
}

// Reproducible pseudo-random numbers in [0, 1) (mulberry32)
function random(seed) {
    let a = seed;
    return () => {
        a = (a + 0x6D2B79F5) | 0;
        let t = Math.imul(a ^ (a >>> 15), 1 | a);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

// GROUPS groups of 3 starting points, places of the file (homes stand-ins) drawn at random, 2 to 15 km apart
export function drawGroups() {
    const next = random(SEED);
    const pool = data.places.filter(p => !barCategories.has(p.category));
    const groups = [];
    while (groups.length < GROUPS) {
        const points = [0, 1, 2].map(() => pool[Math.floor(next() * pool.length)]);
        const ok = points.every((a, i) => points.slice(i + 1).every(b => {
            const d = distanceM(a, b);
            return d >= MIN_APART_M && d <= MAX_APART_M;
        }));
        if (ok) {
            groups.push({ id: `K${String(groups.length + 1).padStart(2, '0')}`,
                points: points.map(p => ({ name: p.name, lat: p.lat, lon: p.lon, people: 1 })) });
        }
    }
    return groups;
}

const oraclePath = id => path.join(EVAL_DIR, `oracle-${id}.json`);

// Exact walk, bike and transit times of every person to every bar; the transit part timed as the brute force
async function buildOracle(group) {
    const times = [];
    let streetMs = 0;
    for (const point of group.points) {
        const start = Date.now();
        const bike = await streetDurations('bike', point, bars);
        streetMs += Date.now() - start;
        times.push({ walk: await streetDurations('walk', point, bars), bike, transit: new Array(bars.length).fill(null) });
    }
    const pairs = group.points.flatMap((_, i) => bars.map((_, j) => [i, j]));
    let failures = 0;
    const start = Date.now();
    await forEachLimited(pairs, MOTIS_PARALLEL, async ([i, j]) => {
        try {
            const trip = await transitTrip(group.points[i], bars[j], `${DATE} ${SLOT}`, `${DATE} ${SLOT_TO}`);
            times[i].transit[j] = trip ? trip.seconds : null;
        } catch {
            failures++;
        }
    });
    return { id: group.id, date: DATE, bars: bars.map(b => b.id), times, failures,
        bruteMs: { bike: streetMs, transit: Date.now() - start }, journeys: pairs.length };
}

// Fastest time of each person for the modes, null when someone cannot reach the bar
function fastest(oracle, modes, j) {
    const seconds = oracle.times.map(t => {
        const known = modes.map(m => t[m][j]).filter(x => x != null);
        return known.length ? Math.min(...known) : null;
    });
    return seconds.every(s => s != null) ? seconds : null;
}

function scoresOf(oracle, modes, metric) {
    return bars.map((_, j) => {
        const seconds = fastest(oracle, modes, j);
        return seconds ? METRICS[metric].score(seconds, seconds.map(() => 1)) : null;
    });
}

// Geometric median of the points (Weiszfeld), on a local flat projection
export function geometricMedian(points) {
    const lat0 = points.reduce((s, p) => s + p.lat, 0) / points.length;
    const kx = Math.cos(lat0 * Math.PI / 180);
    const xy = points.map(p => [p.lon * kx, p.lat]);
    let [x, y] = [xy.reduce((s, q) => s + q[0], 0) / xy.length, xy.reduce((s, q) => s + q[1], 0) / xy.length];
    for (let k = 0; k < 1000; k++) {
        let wx = 0;
        let wy = 0;
        let w = 0;
        for (const [qx, qy] of xy) {
            const d = Math.hypot(qx - x, qy - y);
            if (d < 1e-12) return { lat: qy, lon: qx / kx };
            wx += qx / d;
            wy += qy / d;
            w += 1 / d;
        }
        const [nx, ny] = [wx / w, wy / w];
        const moved = Math.hypot(nx - x, ny - y);
        [x, y] = [nx, ny];
        if (moved < 1e-9) break;
    }
    return { lat: y, lon: x / kx };
}

const closestBar = point => bars.reduce((best, b, j) => (distanceM(point, b) < distanceM(point, bars[best]) ? j : best), 0);

// The former page's candidates (engine.js findCandidates, bars only): within a radius of the barycenter growing
// from 1 km by 500 m up to 5 km, closest first, a place mapped twice under one name once, 700 m apart, 8 at most
export function formerCandidates(points) {
    const center = { lat: points.reduce((s, p) => s + p.lat, 0) / points.length,
        lon: points.reduce((s, p) => s + p.lon, 0) / points.length };
    const pick = radius => {
        const seen = new Set();
        const nearby = bars.map((b, j) => ({ j, d: distanceM(center, b) }))
            .filter(c => c.d <= radius).sort((a, b) => a.d - b.d)
            .filter(c => !seen.has(bars[c.j].name) && seen.add(bars[c.j].name));
        const chosen = [];
        for (const c of nearby) {
            if (chosen.length === 8) break;
            if (chosen.every(k => distanceM(bars[k], bars[c.j]) >= 700)) chosen.push(c.j);
        }
        return chosen;
    };
    let radius = 1000;
    let chosen = pick(radius);
    while (chosen.length < 8 && radius < 5000) {
        radius += 500;
        chosen = pick(radius);
    }
    return { center, radius, chosen };
}

// Wall time of the trips a method needs to the bars `targets`: transit /plan or one street call per person
async function timeTrips(group, modes, targets, parallel) {
    const start = Date.now();
    if (modes.includes('transit')) {
        const pairs = group.points.flatMap((_, i) => targets.map(j => [i, j]));
        await forEachLimited(pairs, parallel, ([i, j]) => transitTrip(group.points[i], bars[j], `${DATE} ${SLOT}`, `${DATE} ${SLOT_TO}`));
    } else {
        await Promise.all(group.points.map(p => streetDurations('bike', p, targets.map(j => bars[j]))));
    }
    return Date.now() - start;
}

let asked = 0;
async function askService(group, modes) {
    asked++;
    const start = Date.now();
    const res = await fetch(`${API_URL}/v1/toulouse/proposals`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Forwarded-For': `10.9.${asked >> 8 & 255}.${asked & 255}` },
        body: JSON.stringify({ meetingTime: `${DATE}T${SLOT}`, placeType: 'bar',
            participants: group.points.map(({ lat, lon }) => ({ lat, lon, modes, people: 1 })) }),
    });
    const answer = await res.json();
    if (!res.ok) throw new Error(`API ${res.status}: ${answer.error}`);
    return { ms: Date.now() - start, ids: answer.proposals.map(k => answer.places[k].id) };
}

async function compare() {
    const index = new Map(bars.map((b, j) => [b.id, j]));
    const rows = [];
    for (const group of drawGroups()) {
        const oracle = JSON.parse(fs.readFileSync(oraclePath(group.id)));
        if (oracle.date !== DATE) throw new Error(`the oracle of ${group.id} is for ${oracle.date}`);
        for (const [config, modes] of Object.entries(CONFIGS)) {
            const scores = Object.fromEntries(Object.keys(METRICS).map(m => [m, scoresOf(oracle, modes, m)]));
            const best = Object.fromEntries(Object.keys(METRICS).map(m =>
                [m, Math.min(...scores[m].filter(s => s != null))]));
            const weberJ = closestBar(geometricMedian(group.points));
            const former = formerCandidates(group.points);
            const service = await askService(group, modes);
            const picks = {
                weber: { bars: [weberJ], ms: await timeTrips(group, modes, [weberJ], MOTIS_PARALLEL) },
                bary: { bars: former.chosen, ms: await timeTrips(group, modes, former.chosen, FORMER_PARALLEL) },
                brute: { bars: bars.map((_, j) => j), ms: oracle.bruteMs[config] },
                zones: { bars: [index.get(service.ids[0])], ms: service.ms },
            };
            const row = { group: group.id, config, methods: {} };
            for (const [method, pick] of Object.entries(picks)) {
                row.methods[method] = { ms: pick.ms, calls: modes.includes('transit') ? pick.bars.length * 3 : 3 };
                for (const metric of Object.keys(METRICS)) {
                    // A method keeps its best bar by its own exact times (weber: its only bar, even unreachable)
                    const reachable = pick.bars.filter(j => scores[metric][j] != null);
                    const chosen = reachable.length ? Math.min(...reachable.map(j => scores[metric][j])) : null;
                    row.methods[method][metric] = chosen == null ? null
                        : { gapS: chosen - best[metric], gapPct: 100 * (chosen - best[metric]) / best[metric] };
                }
            }
            row.best = best;
            rows.push(row);
        }
        process.stderr.write(`${group.id} `);
    }
    process.stderr.write('\n');
    return rows;
}

function summary(rows) {
    const quantile = (xs, q) => {
        const s = [...xs].sort((a, b) => a - b);
        return s[Math.min(s.length - 1, Math.floor(q * s.length))];
    };
    const f = x => (x == null ? '-' : x.toFixed(1));
    for (const metric of Object.keys(METRICS)) {
        console.log(`\n## ${METRICS[metric].label}\n`);
        console.log('| config | method | gap median / mean / max (min) | gap % median / max | unreachable | time median / max (s) |');
        console.log('|---|---|---|---|---|---|');
        for (const config of Object.keys(CONFIGS)) {
            for (const method of ['weber', 'bary', 'brute', 'zones']) {
                const r = rows.filter(x => x.config === config).map(x => x.methods[method]);
                const gaps = r.filter(m => m[metric]).map(m => m[metric].gapS / 60);
                const pct = r.filter(m => m[metric]).map(m => m[metric].gapPct);
                const ms = r.map(m => m.ms / 1000);
                console.log(`| ${config} | ${method} | ${f(quantile(gaps, 0.5))} / ${f(gaps.reduce((s, x) => s + x, 0) / gaps.length)} / ${f(Math.max(...gaps))} `
                    + `| ${f(quantile(pct, 0.5))} / ${f(Math.max(...pct))} | ${r.length - gaps.length} | ${quantile(ms, 0.5).toFixed(2)} / ${Math.max(...ms).toFixed(2)} |`);
            }
        }
    }
}

// The former page's computation timed against the services it used, on a few groups only (quotas): the 24 transit
// trips of `bary` to Transitous (3 at once) and to the Tisséo API (2 calls a trip, 6 trips at once), the bike matrix
// to openrouteservice. Keys from .env (TISSEO_API_KEY, OPENROUTESERVICE_API_KEY), never printed.
async function formerServices(count) {
    const env = Object.fromEntries(fs.readFileSync(new URL('../../.env', import.meta.url), 'utf8').split('\n')
        .map(line => line.match(/^([A-Z_]+)=(.*)$/)).filter(Boolean).map(m => [m[1], m[2].trim()]));
    const headers = { 'User-Agent': 'rendez-vous-evaluation' };
    const arriveBy = new Date(`${DATE}T${SLOT_TO}:00+01:00`).toISOString();
    const transitous = (from, to) => fetch(`https://api.transitous.org/api/v6/plan?${new URLSearchParams({
        fromPlace: `${from.lat},${from.lon}`, toPlace: `${to.lat},${to.lon}`, time: arriveBy, arriveBy: 'true',
        maxItineraries: 5, detailedTransfers: false })}`, { headers }).then(r => r.text());
    const tisseoCall = (from, to, departure) => fetch(`https://api.tisseo.fr/v2/journeys.xml?${new URLSearchParams({
        key: env.TISSEO_API_KEY, lang: 'fr', departurePlaceXY: `${from.lon},${from.lat}`, arrivalPlaceXY: `${to.lon},${to.lat}`,
        firstDepartureDatetime: `${DATE} ${departure}`, number: 4 })}`, { headers }).then(r => {
        if (!r.ok) throw new Error(`Tisséo ${r.status}`);
        return r.text();
    });
    const tisseo = async (from, to) => {
        await tisseoCall(from, to, '18:10');
        await tisseoCall(from, to, '17:50');
    };
    const ors = points => fetch('https://api.openrouteservice.org/v2/matrix/cycling-regular', {
        method: 'POST', headers: { ...headers, Authorization: env.OPENROUTESERVICE_API_KEY, 'Content-Type': 'application/json' },
        body: JSON.stringify({ locations: points.map(p => [p.lon, p.lat]), sources: [0, 1, 2],
            destinations: points.slice(3).map((_, j) => j + 3), metrics: ['duration'] }),
    }).then(r => {
        if (!r.ok) throw new Error(`openrouteservice ${r.status}`);
        return r.json();
    });
    for (const group of drawGroups().slice(0, count)) {
        const targets = formerCandidates(group.points).chosen.map(j => bars[j]);
        const pairs = group.points.flatMap(p => targets.map(t => [p, t]));
        const timed = async fn => {
            const start = Date.now();
            await fn();
            return ((Date.now() - start) / 1000).toFixed(1);
        };
        const t1 = await timed(() => forEachLimited(pairs, 3, ([p, t]) => transitous(p, t)));
        const t2 = await timed(() => forEachLimited(pairs, 6, ([p, t]) => tisseo(p, t)));
        const t3 = await timed(() => ors([...group.points, ...targets])).catch(err => err.message);
        console.log(`${group.id}: ${pairs.length} trips, Transitous ${t1} s, Tisséo ${t2} s; openrouteservice bike matrix ${t3} s`);
    }
}

if (import.meta.url === `file://${process.argv[1]}`) {
    const command = process.argv[2];
    if (command === 'services') {
        await formerServices(3);
        process.exit(0);
    }
    if (command === 'groups') {
        for (const g of drawGroups()) console.log(g.id, g.points.map(p => `${p.name} (${p.lat}, ${p.lon})`).join(' | '));
    } else if (command === 'oracle') {
        fs.mkdirSync(EVAL_DIR, { recursive: true });
        for (const group of drawGroups()) {
            if (fs.existsSync(oraclePath(group.id)) && !process.argv.includes('--force')) continue;
            const oracle = await buildOracle(group);
            fs.writeFileSync(oraclePath(group.id), JSON.stringify(oracle));
            console.log(`${group.id}: ${oracle.journeys} journeys in ${(oracle.bruteMs.transit / 1000).toFixed(1)} s, ${oracle.failures} failed`);
        }
    } else if (command === 'compare') {
        const rows = await compare();
        const jsonIndex = process.argv.indexOf('--json');
        if (jsonIndex > 0) fs.writeFileSync(process.argv[jsonIndex + 1], JSON.stringify(rows, null, 1));
        summary(rows);
    } else {
        console.error('Usage: node scripts/eval/kesako.js groups | oracle | compare [--json FILE]');
        process.exit(1);
    }
}
