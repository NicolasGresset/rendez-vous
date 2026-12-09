// kesako-figures.js - The map figures of docs/kesako.md, written to docs/img/kesako/. One group of the measures
// (kesako.js, GROUP) is followed through the methods; its oracle must exist. Needs the local MOTIS (MOTIS_URL), the
// dev server (BASE_URL), Firefox, ImageMagick and the Tisséo GTFS (GTFS_ZIP) for the metro lines.
// Usage: node scripts/eval/kesako-figures.js [figure…]   (default: all; names below)

import fs from 'fs';
import os from 'os';
import path from 'path';
import { execFileSync } from 'child_process';
import { CATEGORIES, LATE_TOLERANCE_MIN } from './common.js';
import { MOTIS_URL, streetDurations } from './motis.js';
import { METRICS } from './scoring.js';
import { drawGroups, distanceM, formerCandidates, geometricMedian } from './kesako.js';
import { renderScenes, boundsOf, decodePolyline, pinGlyph, INK, MUTED, PEOPLE, PINS } from './kesako-render.js';

const OUT = new URL('../../docs/img/kesako/', import.meta.url).pathname;
const GROUP = process.env.GROUP || 'K19';
const NAMES = ['Francis', 'Sébastien', 'Paulette'];
const DATE = process.env.EVAL_DATE || '2026-12-15';
const EVAL_DIR = process.env.EVAL_DIR || path.join(os.homedir(), 'motis', 'kesako', 'eval');
const GTFS_ZIP = process.env.GTFS_ZIP || path.join(os.homedir(), 'motis', 'kesako', 'tisseo-gtfs.zip');
const CHOSEN = '#6250d6';
// The zones kept by the funnel: apart from the people's colours and from PINS
const KEPT_COLORS = ['#6250d6', '#c2387a', '#a0522d'];
const ZONE_COLORS = ['#2a78d6', '#eb6834', '#1baf7a', '#e87ba4', '#6250d6', '#c7a516', '#4aa3c7', '#a0522d'];

const data = JSON.parse(fs.readFileSync(new URL('../../data/pois-toulouse.json', import.meta.url)));
const barCategories = new Set(CATEGORIES.bar);
const bars = data.places.filter(p => barCategories.has(p.category));
const group = drawGroups().find(g => g.id === GROUP);
const oracle = JSON.parse(fs.readFileSync(path.join(EVAL_DIR, `oracle-${GROUP}.json`)));
const ll = p => [p.lat, p.lon];
const min = s => `${Math.round(s / 60)} min`;
const station = name => data.places.find(p => p.category === 'metro' && p.name === name);

function scores(modes) {
    return bars.map((_, j) => {
        const s = oracle.times.map(t => Math.min(...modes.map(m => t[m][j] ?? Infinity)));
        return s.every(Number.isFinite) ? { score: METRICS.half.score(s, [1, 1, 1]), seconds: s } : null;
    });
}
const bestOf = sc => sc.reduce((b, x, j) => (x && (b < 0 || x.score < sc[b].score) ? j : b), -1);

// The participants, their names above them unless offsets (by index: [dx, dy] in pixels) move one
const people = (offsets = {}) => group.points.flatMap((p, i) => [
    { type: 'dot', point: ll(p), color: PEOPLE[i], radius: 9 },
    { type: 'label', point: ll(p), dx: offsets[i]?.[0] ?? 0, dy: offsets[i]?.[1] ?? -22, html: NAMES[i], style: `color:${PEOPLE[i]}` },
]);
const pin = (place, color, text = '') => ({ type: 'pin', point: ll(place), color, text });

// ---- Metro: lines A and B, their termini, Jean Jaurès
function metroLines() {
    const csv = file => execFileSync('unzip', ['-p', GTFS_ZIP, file], { maxBuffer: 1 << 28 }).toString().replace(/^\uFEFF/, '').trim().split('\n').map(l => l.replace(/\r$/, '').split(','));
    const table = file => {
        const [header, ...rows] = csv(file);
        return rows.map(r => Object.fromEntries(header.map((h, k) => [h, r[k]])));
    };
    const routes = table('routes.txt').filter(r => r.route_type === '1');
    const lines = {};
    for (const r of routes) {
        const shapeIds = new Set(table('trips.txt').filter(t => t.route_id === r.route_id).map(t => t.shape_id));
        const longest = [...shapeIds].map(id => table('shapes.txt').filter(s => s.shape_id === id))
            .sort((a, b) => b.length - a.length)[0]
            .sort((a, b) => Number(a.shape_pt_sequence) - Number(b.shape_pt_sequence));
        lines[r.route_short_name] = { color: `#${r.route_color}`, points: longest.map(s => [Number(s.shape_pt_lat), Number(s.shape_pt_lon)]) };
    }
    return lines;
}

async function bestJourney(from, to, transitModes = null) {
    const params = new URLSearchParams({ fromPlace: `${from.lat},${from.lon}`, toPlace: `${to.lat},${to.lon}`,
        time: new Date(`${DATE}T19:${LATE_TOLERANCE_MIN}:00+01:00`).toISOString(), arriveBy: 'true', maxItineraries: 5 });
    if (transitModes) params.set('transitModes', transitModes);
    const body = await (await fetch(`${MOTIS_URL}/api/v6/plan?${params}`)).json();
    const slot = Date.parse(`${DATE}T19:00:00+01:00`);
    const cost = it => Math.max(Date.parse(it.endTime), slot) - Date.parse(it.startTime);
    return body.itineraries.filter(it => it.legs.some(l => l.mode !== 'WALK')).sort((a, b) => cost(a) - cost(b))[0];
}
const describe = it => it.legs.filter(l => l.mode !== 'WALK').map(l => `${l.mode === 'SUBWAY' ? 'métro' : 'bus'} ${l.routeShortName}`).join(' puis ');

// Metro lines of other cities from OpenStreetMap (Overpass, one query per city, kept in OSM_DIR), and their transfer
// stations: a station named here must lie within 300 m of stops of two lines at least, or the figure fails
const OSM_DIR = process.env.OSM_DIR || path.join(os.homedir(), 'motis', 'kesako', 'osm');
const CITIES = {
    lyon: { name: 'Lyon', bbox: '45.69,4.77,45.81,4.95', transfers: { Bellecour: [45.7578, 4.8320, -50, 8], 'Hôtel de Ville': [45.7676, 4.8364, -55, -16],
        Charpennes: [45.7706, 4.8633, 40, -16], 'Saxe-Gambetta': [45.7536, 4.8473, 62, 12] } },
    prague: { name: 'Prague', bbox: '49.98,14.24,50.14,14.62', transfers: { 'Můstek': [50.0838, 14.4237, -42, -6], Muzeum: [50.0794, 14.4310, 36, 14],
        Florenc: [50.0905, 14.4396, 40, -12] } },
};

async function cityLines(key) {
    const file = path.join(OSM_DIR, `${key}.json`);
    if (!fs.existsSync(file)) {
        const query = `[out:json][timeout:90];relation[route=subway](${CITIES[key].bbox});out geom;`;
        const res = await fetch('https://overpass-api.de/api/interpreter', { method: 'POST', headers: { 'User-Agent': 'kesako-figures' },
            body: new URLSearchParams({ data: query }) });
        if (!res.ok) throw new Error(`Overpass ${res.status}`);
        fs.mkdirSync(OSM_DIR, { recursive: true });
        fs.writeFileSync(file, await res.text());
    }
    return JSON.parse(fs.readFileSync(file)).elements.map(r => ({
        ref: r.tags.ref, color: r.tags.colour,
        ways: r.members.filter(m => m.type === 'way' && m.geometry).map(m => m.geometry.map(g => [g.lat, g.lon])),
        stops: r.members.filter(m => m.type === 'node' && m.role.startsWith('stop')).map(m => ({ lat: m.lat, lon: m.lon })),
    }));
}

const FIGURES = {
    async etoiles() {
        const scenes = [];
        for (const key of Object.keys(CITIES)) {
            const city = CITIES[key];
            const lines = await cityLines(key);
            const transfers = Object.entries(city.transfers).map(([name, [lat, lon, dx, dy]]) => {
                const refs = new Set(lines.filter(l => l.stops.some(s => distanceM(s, { lat, lon }) < 300)).map(l => l.ref));
                if (refs.size < 2) throw new Error(`${name}: not a transfer in the OSM data`);
                return { name, lat, lon, dx, dy, refs: [...refs].sort() };
            });
            const shapes = [
                ...lines.flatMap(l => l.ways.map(w => ({ type: 'line', points: w, color: l.color, weight: 6 }))),
                ...transfers.flatMap(s => [{ type: 'dot', point: ll(s), color: INK, radius: 7 },
                    { type: 'label', point: ll(s), html: s.name, dx: s.dx, dy: s.dy }]),
            ];
            console.log(`${city.name}: ${new Set(lines.map(l => l.ref)).size} lines, transfers ${transfers.map(s => `${s.name} (${s.refs.join('/')})`).join(', ')}`);
            scenes.push({ file: `etoile-${key}`, bounds: boundsOf(lines.flatMap(l => l.ways.flat())),
                caption: `<b>Le métro de ${city.name}</b><br>${new Set(lines.map(l => l.ref)).size} lignes ; toutes les correspondances (en noir) sont au centre. © les contributeurs d'OpenStreetMap.`, shapes });
        }
        return scenes;
    },

    async metro() {
        const lines = metroLines();
        const [b, a, jj] = ['Borderouge', 'Balma-Gramont', 'Jean Jaurès'].map(station);
        const pairs = [[b, jj], [a, jj], [b, a]];
        // Metro only: the trip between the termini through Jean Jaurès (a bus across the branches may be faster)
        const journeys = await Promise.all(pairs.map(([p, q]) => bestJourney(p, q, 'SUBWAY')));
        const minutes = it => Math.round((Date.parse(it.endTime) - Date.parse(it.startTime)) / 60000);
        const km = (p, q) => `${(distanceM(p, q) / 1000).toFixed(1).replace('.', ',')} km`;
        const mid = (p, q) => [(p.lat + q.lat) / 2, (p.lon + q.lon) / 2];
        const trip = journeys[2].legs.filter(l => l.mode !== 'WALK');
        const tripPath = l => decodePolyline(l.legGeometry.points, l.legGeometry.precision);
        const pill = 'background:' + INK + ';color:#fff;';
        const middle = points => points[Math.floor(points.length / 2)];
        const shapes = [
            ...Object.values(lines).map(l => ({ type: 'line', points: l.points, color: l.color, weight: 5, opacity: 0.35 })),
            ...trip.map(l => ({ type: 'line', points: tripPath(l), color: INK, weight: 13 })),
            ...trip.map(l => ({ type: 'line', points: tripPath(l), color: lines[l.routeShortName].color, weight: 8 })),
            ...pairs.map(([p, q]) => ({ type: 'line', points: [ll(p), ll(q)], color: INK, weight: 1.5, dash: '6 6' })),
            // Distances on the dotted lines, times (journeys to and from Jean Jaurès) on the metro
            ...pairs.map(([p, q], k) => ({ type: 'label', point: mid(p, q), html: km(p, q), font: '600 12px system-ui,sans-serif',
                dx: [14, -34, 22][k], dy: [0, -16, -14][k] })),
            ...trip.map((l, k) => ({ type: 'label', point: middle(tripPath(l)), html: `${minutes(journeys[k])} min`,
                font: '700 13px system-ui,sans-serif', style: pill, dx: [-34, 36][k], dy: [0, 20][k] })),
            ...[[b, -52, -14], [a, 62, -14], [jj, -62, 6]].flatMap(([s, dx, dy]) => [{ type: 'dot', point: ll(s), color: INK, radius: 7 },
                { type: 'label', point: ll(s), html: s.name, dx, dy }]),
        ];
        pairs.forEach(([p, q], k) => console.log(`${p.name} -> ${q.name}: ${describe(journeys[k])}, ${minutes(journeys[k])} min`));
        return [{ file: 'metro-etoile', bounds: boundsOf([...[b, a, jj].map(ll), ...trip.flatMap(tripPath)]),
            caption: `<b>Borderouge → Balma-Gramont en métro : ${minutes(journeys[2])} min pour ${km(b, a)}</b><br>`
                + `Pointillés : distance à vol d'oiseau. Trait épais : le trajet, par Jean Jaurès ; `
                + `<span style="${pill}padding:0 4px;border-radius:3px">en noir</span>, le temps de chaque morceau, un mardi soir.`,
            captionHeight: 84, shapes }];
    },

    async garonne() {
        const from = { lat: 43.6010, lon: 1.4395 };
        const to = { lat: 43.6010, lon: 1.4345 };
        const body = await (await fetch(`${MOTIS_URL}/api/v6/plan?${new URLSearchParams({ fromPlace: `${from.lat},${from.lon}`,
            toPlace: `${to.lat},${to.lon}`, directModes: 'WALK', transitModes: '', time: `${DATE}T18:00:00Z` })}`)).json();
        const walk = body.direct[0];
        const route = walk.legs.flatMap(l => decodePolyline(l.legGeometry.points, l.legGeometry.precision));
        const shapes = [
            { type: 'line', points: route, color: PEOPLE[0], weight: 5 },
            { type: 'line', points: [ll(from), ll(to)], color: INK, weight: 2, dash: '6 6' },
            { type: 'dot', point: ll(from), color: INK, radius: 7 }, { type: 'dot', point: ll(to), color: INK, radius: 7 },
            { type: 'label', point: [from.lat + 0.0007, (from.lon + to.lon) / 2], html: `${Math.round(distanceM(from, to))} m à vol d'oiseau` },
        ];
        return [{ file: 'garonne', bounds: boundsOf([...route, ll(from), ll(to)]),
            caption: `<b>D'une rive à l'autre de la Garonne</b><br>${Math.round(distanceM(from, to))} m à vol d'oiseau, ${Math.round(walk.legs.reduce((s, l) => s + l.distance, 0) / 10) * 10} m et ${min(walk.duration)} à pied par le pont le plus proche.`,
            shapes }];
    },

    async weber() {
        const median = geometricMedian(group.points);
        const j = bars.reduce((b, x, k) => (distanceM(median, x) < distanceM(median, bars[b]) ? k : b), 0);
        const bike = scores(['bike']);
        const transit = scores(['walk', 'transit']);
        const [bb, bt] = [bestOf(bike), bestOf(transit)];
        const shapes = [
            ...bars.map(b => ({ type: 'dot', point: ll(b), color: MUTED, radius: 3, stroke: 0 })),
            { type: 'circle', center: ll(median), radius: 350, color: INK, weight: 2 },
            ...people({ 1: [62, 6] }),
            { type: 'label', point: ll(median), html: 'médiane géométrique', dx: -110, dy: 6 },
            pin(bars[j], PINS.picked), pin(bars[bb], PINS.bike), pin(bars[bt], PINS.transit),
        ];
        console.log(`weber ${bars[j].name}: bike ${min(bike[j].score)} vs ${min(bike[bb].score)}, transit ${min(transit[j].score)} vs ${min(transit[bt].score)}`);
        return [{ file: 'weber', bounds: boundsOf([...group.points.map(ll), ll(bars[bb]), ll(bars[bt])]),
            caption: `<b>La médiane géométrique tombe sur Sébastien</b><br>${pinGlyph(PINS.picked)}le bar le plus proche, ${bars[j].name} : ${min(bike[j].score)} à vélo, ${min(transit[j].score)} en transports<br>`
                + `${pinGlyph(PINS.bike)}le meilleur à vélo, ${bars[bb].name} : ${min(bike[bb].score)}<br>${pinGlyph(PINS.transit)}le meilleur en transports, ${bars[bt].name} : ${min(transit[bt].score)}`,
            captionHeight: 112, shapes }];
    },

    async barycentre() {
        const { center, radius, chosen } = formerCandidates(group.points);
        const transit = scores(['walk', 'transit']);
        const bt = bestOf(transit);
        const inBox = bars.filter(b => distanceM(center, b) < radius + 2500);
        const base = [
            ...inBox.map(b => ({ type: 'dot', point: ll(b), color: MUTED, radius: 3, stroke: 0 })),
            { type: 'circle', center: ll(center), radius, color: INK, dash: '6 6' },
            ...people({ 1: [-68, 4] }),
            { type: 'dot', point: ll(center), color: INK, radius: 5, stroke: 0 },
            { type: 'label', point: ll(center), html: 'barycentre', dx: 52, dy: -12 },
        ];
        const bounds = boundsOf([...group.points.map(ll), [center.lat - radius / 111000, center.lon], [center.lat + radius / 111000, center.lon]]);
        const picked = n => chosen.slice(0, n).flatMap((k, i) => [
            { type: 'circle', center: ll(bars[k]), radius: 700, color: PINS.picked, weight: 1, fill: 0.06 },
            pin(bars[k], PINS.picked, String(i + 1)),
        ]);
        const best = chosen.reduce((b, k) => (transit[k] && (!transit[b] || transit[k].score < transit[b].score) ? k : b), chosen[0]);
        const scenes = [{ file: 'barycentre-0', bounds, caption: `<b>Le barycentre des trois points de départ</b><br>Tous les bars sont en gris ; on cherche dans un cercle de ${radius / 1000} km, élargi tant qu'il manque des bars.`, shapes: base }];
        for (const n of [1, 2, 3]) {
            scenes.push({ file: `barycentre-${n}`, bounds, shapes: [...base, ...picked(n)],
                caption: `<b>Bar n° ${n} : le plus proche du barycentre${n > 1 ? ' hors des disques de 700 m déjà pris' : ''}</b><br>${n === 1 ? 'Autour de lui, un disque de 700 m où on ne prendra plus de bar.' : 'Et on recommence, jusqu\'à 8 bars.'}` });
        }
        scenes.push({ file: 'barycentre-8', bounds: boundsOf([...group.points.map(ll), ll(bars[bt]), ...chosen.map(k => ll(bars[k]))]),
            shapes: [...base, ...picked(8), pin(bars[bt], PINS.transit)],
            caption: `<b>Les 8 bars évalués, et le meilleur bar de la ville en transports</b><br>${pinGlyph(PINS.picked)}le meilleur des 8, ${bars[best].name} : ${min(transit[best].score)}<br>${pinGlyph(PINS.transit)}le meilleur bar, ${bars[bt].name} : ${min(transit[bt].score)}, hors du cercle`,
            captionHeight: 90 });
        return scenes;
    },

    async trinite() {
        const zone = data.zones.findIndex(z => z.kind === 'bar' && z.name === 'Place de la Trinité');
        const members = bars.filter(b => b.zone === zone);
        const shapes = [
            ...bars.map(b => ({ type: 'dot', point: ll(b), color: b.zone === zone ? CHOSEN : MUTED, radius: b.zone === zone ? 7 : 5 })),
        ];
        return [{ file: 'trinite', center: [members.reduce((s, b) => s + b.lat, 0) / members.length, members.reduce((s, b) => s + b.lon, 0) / members.length], zoom: 17,
            caption: `<b>Place de la Trinité : ${members.length} bars à quelques pas les uns des autres</b><br>Pour quelqu'un qui arrive en métro ou à vélo, c'est à peu près le même endroit.`, shapes }];
    },

    async 'zones-centre'() {
        const box = [[43.594, 1.432], [43.612, 1.456]];
        const inside = b => b.lat > box[0][0] && b.lat < box[1][0] && b.lon > box[0][1] && b.lon < box[1][1];
        const zones = new Map();
        bars.filter(inside).forEach(b => zones.set(b.zone, [...(zones.get(b.zone) || []), b]));
        // Colours far apart for neighbouring zones: the most crowded zones first, each takes the colour whose closest
        // zone already coloured with it is farthest (the gap between two zones: their closest two bars)
        const groups = [...zones.values()].filter(m => m.length > 1);
        const gap = (g, h) => Math.min(...g.flatMap(x => h.map(y => distanceM(x, y))));
        const crowd = g => groups.filter(h => h !== g && gap(g, h) < 400).length;
        const colorOf = new Map();
        for (const g of [...groups].sort((x, y) => crowd(y) - crowd(x))) {
            const room = c => Math.min(Infinity, ...[...colorOf].filter(([, k]) => k === c).map(([h]) => gap(g, h)));
            colorOf.set(g, ZONE_COLORS.reduce((best, c) => (room(c) > room(best) ? c : best), ZONE_COLORS[0]));
        }
        const closestSame = Math.min(...groups.flatMap(g => groups.filter(h => h !== g && colorOf.get(h) === colorOf.get(g)).map(h => gap(g, h))));
        console.log(`zones-centre: ${groups.length} zones, two zones of one colour at least ${Math.round(closestSame)} m apart`);
        const shapes = [];
        for (const members of zones.values()) {
            if (members.length === 1) {
                shapes.push({ type: 'dot', point: ll(members[0]), color: MUTED, radius: 5 });
                continue;
            }
            const color = colorOf.get(members);
            shapes.unshift({ type: 'area', points: hull(members.map(ll)), color, weight: 22 });
            members.forEach(b => shapes.push({ type: 'dot', point: ll(b), color, radius: 5 }));
        }
        return [{ file: 'zones-centre', bounds: box,
            caption: `<b>Les zones de bars du centre-ville</b><br>Une couleur par zone ; en gris, les bars seuls dans la leur.`, shapes }];
    },

    async 'zones-entonnoir'() {
        const transit = scores(['walk', 'transit']);
        const groups = new Map();
        bars.forEach((b, j) => groups.set(b.zone, [...(groups.get(b.zone) || []), j]));
        const repOf = z => groups.get(z).find(j => Math.abs(bars[j].lat - data.zones[z].lat) < 1e-5 && Math.abs(bars[j].lon - data.zones[z].lon) < 1e-5);
        const reps = [...groups.keys()].map(z => ({ z, rep: repOf(z) }));
        // The middleware's estimate: per person the shortest of the walk and the transit estimate leaving 60 min before
        const departure = new Date(`${DATE}T18:00:00+01:00`);
        const estimates = [];
        for (const p of group.points) {
            const walk = await streetDurations('walk', p, reps.map(r => bars[r.rep]));
            const params = { one: `${p.lat},${p.lon}`, many: reps.map(r => `${bars[r.rep].lat},${bars[r.rep].lon}`), time: departure.toISOString(), arriveBy: false };
            const body = await (await fetch(`${MOTIS_URL}/api/experimental/one-to-many-intermodal`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(params) })).json();
            estimates.push(body.transit_durations.map((set, k) => Math.min(walk[k] ?? Infinity, ...set.map(e => e.duration))));
        }
        reps.forEach((r, k) => {
            const s = estimates.map(e => e[k]);
            r.estimate = s.every(Number.isFinite) ? METRICS.half.score(s, [1, 1, 1]) : Infinity;
        });
        const top = [...reps].sort((a, b) => a.estimate - b.estimate).slice(0, 20)
            .sort((a, b) => (transit[a.rep]?.score ?? Infinity) - (transit[b.rep]?.score ?? Infinity));
        const kept = [];
        for (const r of top) if (kept.length < 3 && kept.every(k => distanceM(bars[k.rep], bars[r.rep]) >= 500)) kept.push(r);
        kept.forEach(r => {
            const rest = groups.get(r.z).filter(j => j !== r.rep);
            r.exact = [r.rep];
            while (r.exact.length < 5 && rest.length) {
                rest.sort((a, b) => Math.min(...r.exact.map(k => distanceM(bars[k], bars[b]))) - Math.min(...r.exact.map(k => distanceM(bars[k], bars[a]))));
                r.exact.push(rest.shift());
            }
            r.best = r.exact.reduce((b, j) => (transit[j] && transit[j].score < transit[b].score ? j : b), r.exact[0]);
        });
        const all = reps.map(r => ({ type: 'dot', point: ll(bars[r.rep]), color: MUTED, radius: 4, stroke: 0 }));
        const topDots = top.map(r => ({ type: 'dot', point: ll(bars[r.rep]), color: PINS.picked, radius: 5 }));
        const keptShapes = kept.flatMap((r, i) => [
            ...(groups.get(r.z).length > 1 ? [{ type: 'area', points: hull(groups.get(r.z).map(j => ll(bars[j]))), color: KEPT_COLORS[i], weight: 26 }] : []),
            ...groups.get(r.z).map(j => ({ type: 'dot', point: ll(bars[j]), color: r.exact.includes(j) ? KEPT_COLORS[i] : MUTED, radius: r.exact.includes(j) ? 6 : 4 })),
            pin(bars[r.best], KEPT_COLORS[i], String(i + 1)),
        ]);
        const legend = kept.map((r, i) => `${pinGlyph(KEPT_COLORS[i])}${i + 1}. zone ${data.zones[r.z].name} : ${bars[r.best].name}, ${min(transit[r.best].score)}`).join('<br>');
        const wide = boundsOf([...group.points.map(ll), ...top.map(r => ll(bars[r.rep]))]);
        console.log('kept zones:', kept.map(r => `${data.zones[r.z].name} (${r.exact.length} exact, best ${bars[r.best].name} ${min(transit[r.best].score)})`).join('; '));
        return [
            { file: 'entonnoir-1', bounds: wide, shapes: [...all, ...people()],
                caption: `<b>1. Estimer : un point par zone, ${reps.length} zones</b><br>Une recherche par personne donne un temps approché vers tous les représentants.` },
            { file: 'entonnoir-2', bounds: wide, shapes: [...all, ...topDots, ...people()],
                caption: `<b>2. Calculer exactement : les 20 meilleures zones selon l'estimation</b><br>60 trajets exacts (20 zones × 3 personnes).` },
            { file: 'entonnoir-3', bounds: wide, shapes: [...all, ...topDots, ...keptShapes, ...people()],
                caption: `<b>3. Les 3 meilleures zones, à 500 m au moins l'une de l'autre</b><br>${legend}`, captionHeight: 112 },
            { file: 'entonnoir-4', bounds: boundsOf(kept.flatMap(r => groups.get(r.z).map(j => ll(bars[j])))), shapes: [...all, ...topDots, ...keptShapes],
                caption: `<b>4. Jusqu'à 5 bars calculés exactement dans chaque zone</b><br>En couleur les bars calculés, en gris les autres : dans la zone Jean Jaurès, 5 sur ${groups.get(kept[0].z).length}.<br>${legend}`, captionHeight: 132 },
        ];
    },
};

// Convex hull (monotone chain) of [lat, lon] points
function hull(points) {
    if (points.length < 3) return points;
    const sorted = [...points].sort((a, b) => a[1] - b[1] || a[0] - b[0]);
    const turn = (o, a, b) => (a[1] - o[1]) * (b[0] - o[0]) - (a[0] - o[0]) * (b[1] - o[1]);
    const half = list => {
        const chain = [];
        list.forEach(p => {
            while (chain.length >= 2 && turn(chain[chain.length - 2], chain[chain.length - 1], p) <= 0) chain.pop();
            chain.push(p);
        });
        return chain.slice(0, -1);
    };
    return [...half(sorted), ...half([...sorted].reverse())];
}

const wanted = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(FIGURES);
const scenes = [];
for (const name of wanted) scenes.push(...await FIGURES[name]());
await renderScenes(OUT, scenes);
