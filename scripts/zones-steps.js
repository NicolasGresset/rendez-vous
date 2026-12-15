// zones-steps.js - Draws, step by step on the Leaflet map, how 16 bars around Compans and
// Arnaud-Bernard form their zones, for the page explaining the tool. Labels in French.
// Each step shows the possible merges, then the merges made: two groups merge when each is the
// other's closest. The engine (engine/src/build/zones.rs) makes one merge at a time, over all the bars,
// replayed here by clusterPlaces; this presentation by steps gives the same zones (docs/evaluation.md,
// § Clusters), which the script checks: it stops if the file, the replay or these steps disagree.
// Writes the images docs/kesako.md shows (FIGURE_DIR/zones-etapes-*.webp): the start, the merges made at the first
// three steps and the final zones.
// Needs cargo for the engine's walking times and an OpenStreetMap extract of the area, the dev server (BASE_URL), Firefox and ImageMagick's `convert`.
// About 20 map tiles from openstreetmap.org, once per run.
// Usage: node scripts/zones-steps.js <extract.osm.pbf>

const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');
const { withFirefox } = require('./firefox-bidi.js');
const { FIGURE_DIR, toWebp } = require('./webp.js');

const ROOT = path.join(__dirname, '..');
const PLACES_FILE = path.join(ROOT, 'data', 'pois-toulouse.json');
const ENGINE_MANIFEST = path.join(ROOT, 'engine', 'Cargo.toml');
const ZONE_WALK_S = 5 * 60; // no two places of a zone further apart than this on foot, either way
const BARS = new Set(['amenity=bar', 'amenity=pub', 'amenity=biergarten']);
const PREFIX = 'zones-etapes-';
// The frames the article shows, among those of every step
const SHOWN = ['00-depart', '01a-possibles', '01b-fusions', '02b-fusions', '03b-fusions', '06-zones'];
const BASE_URL = process.env.BASE_URL || 'http://localhost:3001';
const WIDTH = 700;
const HEIGHT = 760;
const CAPTION_HEIGHT = 86;
const MAX_LABELLED_EDGES = 5; // beyond, the times of the possible merges overlap
const LABEL_LIFT_PX = 17; // above the edge, so as not to hide a bar
// Far apart on the map when their colours are close (blue and violet)
const ZONES = [
    { name: 'A. Bernard', color: '#2a78d6', label: [0.00095, 0.0003] },
    { name: 'Compans-Caffarelli', color: '#eb6834', label: [0.0009, 0.0002] },
    { name: 'Rue de la Chaîne', color: '#1baf7a', label: [-0.00062, -0.0002] },
    { name: 'Concorde', color: '#e87ba4', label: [0.00052, 0.0004] },
    { name: 'Place du Peyrou', color: '#6250d6', label: [-0.00042, 0.0006] },
];

const INK = '#0b0b0b';
const SECONDARY_INK = '#52514e';
const REFUSED = '#d03b3b';
const IDLE = '#898781';

const duration = s => (s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, '0')}`);
const plural = (n, word) => `${n} ${word}${n > 1 ? 's' : ''}`;

// The engine's walks of at most ZONE_WALK_S between the candidate places of the places file:
// {id: {id reached: seconds}}. A walk beyond ZONE_WALK_S could never join two places of a zone
function engineWalks(osmPath) {
    const output = execFileSync('cargo', ['run', '--release', '--quiet', '--manifest-path', ENGINE_MANIFEST,
        '--bin', 'measure', '--', 'zone-walks', osmPath, PLACES_FILE, String(ZONE_WALK_S)], { stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 28 });
    return JSON.parse(output);
}

// Walking seconds from each place to the others it reaches (a Map per index in places), from the engine's walks
function walkingTimes(places, walks) {
    const index = new Map(places.map((p, i) => [p.id, i]));
    return places.map(p => new Map(Object.entries(walks[p.id] || {})
        .filter(([id]) => index.has(id))
        .map(([id, seconds]) => [index.get(id), seconds])));
}

// Complete linkage: starting from one group per place, merges the two groups whose longest walk
// once merged is the shortest, as long as it stays within limit. Unlike chaining places close to
// each other, it cannot run away along a street of bars. Lone places stay groups of one.
// Reproducible: ties go to the first groups, in the file's order. Returns groups of indices
function clusterPlaces(count, times, limit) {
    const walk = (a, b) => Math.max(times[a].get(b) ?? Infinity, times[b].get(a) ?? Infinity);
    const groups = new Map(Array.from({ length: count }, (_, i) => [i, [i]])); // by the id of their first place
    const groupOf = Array.from({ length: count }, (_, i) => i);
    const longest = (a, b) => {
        let worst = 0;
        for (const x of a) {
            for (const y of b) {
                worst = Math.max(worst, walk(x, y));
                if (worst > limit) return worst;
            }
        }
        return worst;
    };
    for (;;) {
        let best = null;
        for (const [i, group] of groups) {
            // Only groups holding a neighbour of its first place can merge with it
            const others = [...new Set([...times[group[0]].keys()].map(k => groupOf[k]))]
                .filter(j => j > i).sort((a, b) => a - b);
            for (const j of others) {
                const d = longest(group, groups.get(j));
                if (d <= limit && (!best || d < best.d)) best = { i, j, d };
            }
        }
        if (!best) return [...groups.values()];
        const merged = groups.get(best.j);
        merged.forEach(k => { groupOf[k] = best.i; });
        groups.set(best.i, groups.get(best.i).concat(merged));
        groups.delete(best.j);
    }
}

// Runs in the page: a full-page Leaflet map, then window.drawFrame for each image
const setupPage = bounds => `(async () => {
    const load = (tag, attrs) => new Promise((resolve, reject) => {
        const el = Object.assign(document.createElement(tag), attrs, { onload: resolve, onerror: reject });
        document.head.append(el);
    });
    await load('link', { rel: 'stylesheet', href: '/assets/vendor/leaflet/leaflet.css' });
    await load('script', { src: '/assets/vendor/leaflet/leaflet.js' });
    document.body.innerHTML = '';
    document.body.style.cssText = 'margin:0;background:#fcfcfb;overflow:hidden';
    const caption = document.createElement('div');
    caption.style.cssText = 'box-sizing:border-box;width:${WIDTH}px;height:${CAPTION_HEIGHT}px;padding:10px 14px;font:15px/1.35 system-ui,sans-serif;background:#fcfcfb';
    const box = document.createElement('div');
    box.style.cssText = 'width:${WIDTH}px;height:${HEIGHT - CAPTION_HEIGHT}px';
    document.body.append(caption, box);
    const map = L.map(box, { zoomControl: false, zoomAnimation: false, fadeAnimation: false, markerZoomAnimation: false });
    map.createPane('hulls').style.opacity = 0.28;
    const tiles = L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', {
        maxZoom: 19, attribution: '&copy; OpenStreetMap',
    });
    const loaded = new Promise(resolve => tiles.once('load', resolve));
    map.fitBounds(${JSON.stringify(bounds)}, { padding: [34, 34] });
    tiles.addTo(map);
    map.getPane('tilePane').style.filter = 'grayscale(1) opacity(0.55)';
    const layer = L.layerGroup().addTo(map);
    const text = (point, html, style, lift = 0) => L.marker(point, { interactive: false, icon: L.divIcon({ className: '', iconSize: [0, 0],
        html: '<div style="transform:translate(-50%,calc(-50% - ' + lift + 'px));width:max-content;background:#fcfcfbe6;color:${INK};' + style + '">' + html + '</div>' }) }).addTo(layer);
    window.drawFrame = frame => {
        caption.innerHTML = frame.caption;
        layer.clearLayers();
        frame.hulls.forEach(h => L.polygon(h.points, { pane: 'hulls', color: h.color, fillColor: h.color, fillOpacity: 1, opacity: 1, weight: 34, lineJoin: 'round', lineCap: 'round' }).addTo(layer));
        frame.edges.forEach(e => L.polyline(e.points, { color: e.color, weight: e.weight, opacity: e.opacity }).addTo(layer));
        frame.bars.forEach(b => L.circleMarker(b.point, { radius: 7, weight: 2, color: '#fcfcfb', fillColor: b.color, fillOpacity: 1 }).addTo(layer));
        frame.edges.filter(e => e.label).forEach(e => text([(e.points[0][0] + e.points[1][0]) / 2, (e.points[0][1] + e.points[1][1]) / 2],
            e.label, 'padding:0 3px;border-radius:3px;font:' + e.labelWeight + ' 11px system-ui,sans-serif', ${LABEL_LIFT_PX}));
        frame.labels.forEach(l => text(l.point, l.text, 'padding:1px 6px;border-radius:4px;font:600 14px system-ui,sans-serif'));
        return new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    };
    await loaded;
})()`;

// Convex hull (monotone chain) of [lat, lon] points, the map being small enough to be flat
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

// The merges of each step, from one group per bar: every pair of groups within the limit is an
// edge, each group points to its closest edge, and two groups pointing to each other merge
function stepsOf(indices, times, limit) {
    const walk = (a, b) => Math.max(times[a].get(b) ?? Infinity, times[b].get(a) ?? Infinity);
    // The two bars of the groups furthest apart on foot, which is the distance between the groups
    const link = (a, b) => {
        let best = null;
        a.forEach(x => b.forEach(y => {
            if (!best || walk(x, y) > best.walk) best = { from: x, to: y, walk: walk(x, y) };
        }));
        return best;
    };
    const steps = [];
    let groups = indices.map(i => [i]);
    for (;;) {
        const edges = groups.flatMap((a, i) => groups.slice(i + 1).map((b, k) => ({ i, j: i + 1 + k, ...link(a, b) })))
            .filter(e => e.walk <= limit);
        const closest = groups.map((_, i) => edges.filter(e => e.i === i || e.j === i)
            .reduce((best, e) => (!best || e.walk < best.walk ? e : best), null));
        const merges = edges.filter(e => closest[e.i] === e && closest[e.j] === e);
        steps.push({ groups, edges, merges });
        if (!merges.length) return { steps, link };
        const merged = new Set(merges.flatMap(e => [e.i, e.j]));
        groups = [...groups.filter((_, i) => !merged.has(i)), ...merges.map(e => [...groups[e.i], ...groups[e.j]])];
    }
}

// The images of all the steps: the bars alone, then for each step the possible merges and the
// merges made, and last the final zones with the merge closest to the limit, refused
function buildFrames(bars, { steps, link }, finalZones) {
    const point = i => [bars.get(i).lat, bars.get(i).lon];
    const colorOf = new Map();
    finalZones.forEach(z => z.indices.forEach(i => colorOf.set(i, z.color)));
    const drawing = groups => ({
        hulls: groups.filter(g => g.length > 1).map(g => ({ color: colorOf.get(g[0]), points: hull(g.map(point)) })),
        bars: groups.flatMap(g => g.map(i => ({ point: point(i), color: g.length > 1 ? colorOf.get(i) : IDLE }))),
    });
    const edgeLine = (e, style) => ({ points: [point(e.from), point(e.to)], label: duration(e.walk), labelWeight: 400, ...style });
    const POSSIBLE = { color: SECONDARY_INK, weight: 1.5, opacity: 0.7 };
    const MERGING = { color: INK, weight: 4, opacity: 1, labelWeight: 700 };

    const count = steps.length - 1;
    const frames = [{
        file: '00-depart', caption: `<b>Départ : ${bars.size} bars, un groupe par bar</b><br>Deux bars ne peuvent être dans une même zone que s'ils sont à 5 min à pied au plus l'un de l'autre.`,
        edges: [], labels: [], ...drawing(steps[0].groups),
    }];
    steps.slice(0, count).forEach((step, k) => {
        const name = String(k + 1).padStart(2, '0');
        const labelled = step.edges.length <= MAX_LABELLED_EDGES;
        frames.push({
            file: `${name}a-possibles`,
            caption: `<b>Étape ${k + 1}/${count} : ${plural(step.edges.length, 'fusion')} possible${step.edges.length > 1 ? 's' : ''}</b><br>Une arête relie deux groupes si leurs deux bars les plus éloignés sont à 5 min à pied au plus${labelled ? ' : ce temps est indiqué' : ''}.`,
            edges: step.edges.map(e => ({ ...edgeLine(e, POSSIBLE), label: labelled ? duration(e.walk) : null })), labels: [], ...drawing(step.groups),
        });
        frames.push({
            file: `${name}b-fusions`,
            caption: `<b>Étape ${k + 1}/${count} : ${plural(step.merges.length, 'fusion')}</b><br>Deux groupes fusionnent si chacun est le plus proche de l'autre, parmi ses arêtes.`,
            edges: [...step.edges.filter(e => !step.merges.includes(e)).map(e => ({ points: [point(e.from), point(e.to)], color: SECONDARY_INK, weight: 1, opacity: 0.25 })),
                ...step.merges.map(e => edgeLine(e, MERGING))],
            labels: [], ...drawing(step.groups),
        });
    });
    const refused = finalZones.flatMap((a, i) => finalZones.slice(i + 1).map(b => ({ a, b, ...link(a.indices, b.indices) })))
        .sort((p, q) => p.walk - q.walk)[0];
    frames.push({
        file: `${String(count + 1).padStart(2, '0')}-zones`,
        caption: `<b>Fin : ${finalZones.length} zones, plus aucune arête</b><br>La fusion la moins longue serait ${refused.a.name} + ${refused.b.name} : <b style="color:${REFUSED}">${duration(refused.walk)}, plus de 5 min, refusée</b>.`,
        edges: [edgeLine(refused, { color: REFUSED, weight: 2, opacity: 1, labelWeight: 700 })],
        labels: finalZones.map(z => {
            const lat = z.indices.reduce((s, i) => s + bars.get(i).lat, 0) / z.indices.length;
            const lon = z.indices.reduce((s, i) => s + bars.get(i).lon, 0) / z.indices.length;
            return { text: z.name, point: [lat + z.label[0], lon + z.label[1]] };
        }),
        ...drawing(steps[count].groups),
    });
    return frames;
}

const main = async () => {
    const data = JSON.parse(fs.readFileSync(PLACES_FILE, 'utf8'));
    const members = data.places.filter(p => BARS.has(p.category));
    const times = walkingTimes(members, engineWalks(process.argv[2]));

    const key = group => [...group].sort((a, b) => a - b).join();
    const inFile = new Map();
    members.forEach((p, i) => inFile.set(p.zone, [...(inFile.get(p.zone) || []), i]));
    const replayed = new Set(clusterPlaces(members.length, times, ZONE_WALK_S).map(key));
    if ([...inFile.values()].some(g => !replayed.has(key(g))) || inFile.size !== replayed.size) {
        throw new Error('the replay does not give the zones of the file: is it from this extract?');
    }
    const finalZones = ZONES.map(zone => {
        const index = data.zones.findIndex(z => z.kind === 'bar' && z.name === zone.name);
        return { ...zone, indices: inFile.get(index) };
    });
    const shown = finalZones.flatMap(z => z.indices).sort((a, b) => a - b);
    const result = stepsOf(shown, times, ZONE_WALK_S);
    const last = result.steps[result.steps.length - 1].groups.map(key).sort();
    if (last.join('|') !== finalZones.map(z => key(z.indices)).sort().join('|')) {
        throw new Error('the steps do not give the zones of the file');
    }

    const bars = new Map(shown.map(i => [i, members[i]]));
    const lats = shown.map(i => members[i].lat);
    const lons = shown.map(i => members[i].lon);
    const bounds = [[Math.min(...lats), Math.min(...lons)], [Math.max(...lats), Math.max(...lons)]];
    const frames = buildFrames(bars, result, finalZones).filter(frame => SHOWN.includes(frame.file));
    if (frames.length !== SHOWN.length) {
        throw new Error(`the steps changed: frames ${SHOWN.filter(f => !frames.some(frame => frame.file === f)).join(', ')} missing`);
    }

    fs.mkdirSync(FIGURE_DIR, { recursive: true });
    fs.readdirSync(FIGURE_DIR).filter(f => f.startsWith(PREFIX)).forEach(f => fs.unlinkSync(path.join(FIGURE_DIR, f)));
    await withFirefox(async ({ send, context, evaluate, screenshot, errors }) => {
        await send('browsingContext.navigate', { context, url: `${BASE_URL}/legal`, wait: 'complete' });
        await evaluate(setupPage(bounds));
        for (const frame of frames) {
            await evaluate(`window.drawFrame(${JSON.stringify(frame)})`);
            const shot = await screenshot(`zones-${frame.file}.png`);
            const size = toWebp(shot, path.join(FIGURE_DIR, `${PREFIX}${frame.file}.webp`), ['-dither', 'None', '-colors', '128']);
            console.log(`${frame.file}: ${Math.round(size / 1024)} KB`);
        }
        if (errors.length) throw new Error(`page errors: ${errors.join('; ')}`);
    }, { width: WIDTH, height: HEIGHT });
    result.steps.forEach((s, k) => console.log(`step ${k + 1}: ${s.groups.length} groups, ${s.edges.length} edges, ${s.merges.length} merges`));
};

if (require.main === module) {
    main().catch(err => {
        console.error(err);
        process.exit(1);
    });
}

module.exports = { ZONE_WALK_S, walkingTimes, clusterPlaces };
