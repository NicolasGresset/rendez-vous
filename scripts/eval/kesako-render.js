// kesako-render.js - Draws map figures for docs/kesako.md: each scene is a caption above a grey OpenStreetMap map
// with lines, discs, circles, areas and labels, screenshotted by headless Firefox (scripts/firefox-bidi.js) on the
// dev server (BASE_URL), reduced to 128 colours by ImageMagick's `convert`. A few dozen map tiles per scene.

import fs from 'fs';
import path from 'path';
import { spawnSync } from 'child_process';
import { createRequire } from 'module';

const require = createRequire(import.meta.url);
const { withFirefox } = require('../firefox-bidi.js');

const BASE_URL = process.env.BASE_URL || 'http://localhost:3001';
export const INK = '#0b0b0b';
export const MUTED = '#898781';
export const SURFACE = '#fcfcfb';
// Participants: the page's colours (css/base.css)
export const PEOPLE = ['#2a78d6', '#d0451b', '#1f8a5b'];
// Places that matter in a figure: the bar a method picks (neutral), the best bar by bike, the best in transit
export const PINS = { picked: '#3b3b3b', bike: '#b08400', transit: '#a3399e' };

// The app's place pin (css/rendez-vous.css .rank-pin), inline in a caption
export const pinGlyph = color => `<span style="display:inline-block;width:11px;height:11px;margin:0 5px -1px 2px;border-radius:50% 50% 50% 0;transform:rotate(-45deg);background:${color}"></span>`;

const setupPage = (width, height, captionHeight) => `(async () => {
    const load = (tag, attrs) => new Promise((resolve, reject) => {
        const el = Object.assign(document.createElement(tag), attrs, { onload: resolve, onerror: reject });
        document.head.append(el);
    });
    await load('link', { rel: 'stylesheet', href: '/assets/vendor/leaflet/leaflet.css' });
    await load('script', { src: '/assets/vendor/leaflet/leaflet.js' });
    document.body.innerHTML = '';
    document.body.style.cssText = 'margin:0;background:${SURFACE};overflow:hidden';
    const caption = document.createElement('div');
    caption.style.cssText = 'box-sizing:border-box;width:${width}px;height:${captionHeight}px;padding:10px 14px;font:15px/1.35 system-ui,sans-serif;color:${INK};background:${SURFACE}';
    const box = document.createElement('div');
    box.style.cssText = 'width:${width}px;height:${height - captionHeight}px';
    document.body.append(caption, box);
    const map = L.map(box, { zoomControl: false, zoomAnimation: false, fadeAnimation: false, markerZoomAnimation: false });
    map.createPane('areas').style.opacity = 0.28;
    const tiles = L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', { maxZoom: 19, attribution: '&copy; OpenStreetMap' });
    tiles.addTo(map);
    map.getPane('tilePane').style.filter = 'grayscale(1) opacity(0.55)';
    const layer = L.layerGroup().addTo(map);
    const text = (point, html, style, dx = 0, dy = 0) => L.marker(point, { interactive: false, icon: L.divIcon({ className: '', iconSize: [0, 0],
        html: '<div style="transform:translate(calc(-50% + ' + dx + 'px),calc(-50% + ' + dy + 'px));width:max-content;' + style + '">' + html + '</div>' }) }).addTo(layer);
    window.drawScene = async scene => {
        caption.innerHTML = scene.caption;
        const captionHeight = scene.captionHeight || ${captionHeight};
        caption.style.height = captionHeight + 'px';
        box.style.height = (${height} - captionHeight) + 'px';
        map.invalidateSize();
        layer.clearLayers();
        const loaded = new Promise(resolve => { tiles.once('load', resolve); setTimeout(resolve, 15000); });
        if (scene.center) map.setView(scene.center, scene.zoom); else map.fitBounds(scene.bounds, { padding: [30, 30] });
        for (const s of scene.shapes) {
            if (s.type === 'area') L.polygon(s.points, { pane: 'areas', color: s.color, fillColor: s.color, fillOpacity: 1, opacity: 1, weight: s.weight || 30, lineJoin: 'round' }).addTo(layer);
            if (s.type === 'line') L.polyline(s.points, { color: s.color, weight: s.weight || 3, opacity: s.opacity ?? 1, dashArray: s.dash || null }).addTo(layer);
            if (s.type === 'circle') L.circle(s.center, { radius: s.radius, color: s.color, weight: s.weight || 2, dashArray: s.dash || null, fill: !!s.fill, fillColor: s.color, fillOpacity: s.fill || 0 }).addTo(layer);
            if (s.type === 'dot') L.circleMarker(s.point, { radius: s.radius || 6, weight: s.stroke ?? 2, color: s.strokeColor || '${SURFACE}', fillColor: s.color, fillOpacity: 1 }).addTo(layer);
            if (s.type === 'pin') {
                const size = s.size || 26;
                L.marker(s.point, { interactive: false, zIndexOffset: 1000, icon: L.divIcon({ className: '', iconSize: [size, size],
                    iconAnchor: [size / 2, Math.round(size / 2 + size / Math.SQRT2)],
                    html: '<span style="display:inline-grid;place-items:center;width:' + size + 'px;height:' + size + 'px;box-sizing:border-box;border-radius:50% 50% 50% 0;transform:rotate(-45deg);background:' + s.color + ';border:2px solid ${SURFACE};box-shadow:0 1px 4px rgb(0 0 0 / 0.35);color:#fff;font:700 13px system-ui,sans-serif"><span style="transform:rotate(45deg)">' + (s.text || '') + '</span></span>' }) }).addTo(layer);
            }
            if (s.type === 'label') text(s.point, s.html, 'background:${SURFACE}e6;color:${INK};padding:1px 6px;border-radius:4px;font:' + (s.font || '600 13px system-ui,sans-serif') + ';' + (s.style || ''), s.dx || 0, s.dy || 0);
        }
        await loaded;
        // 'load' may come before every tile is there: wait for all the tile images, 10 s at most
        for (let k = 0; k < 50 && [...box.querySelectorAll('img.leaflet-tile')].some(img => !img.complete || !img.naturalWidth); k++) {
            await new Promise(resolve => setTimeout(resolve, 200));
        }
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    };
})()`;

// Renders the scenes into dir/<scene.file>.png
export async function renderScenes(dir, scenes, { width = 700, height = 660, captionHeight = 84 } = {}) {
    fs.mkdirSync(dir, { recursive: true });
    await withFirefox(async ({ send, context, evaluate, screenshot, errors }) => {
        await send('browsingContext.navigate', { context, url: `${BASE_URL}/legal`, wait: 'complete' });
        await evaluate(setupPage(width, height, captionHeight));
        for (const scene of scenes) {
            await evaluate(`window.drawScene(${JSON.stringify(scene)})`);
            const shot = await screenshot(`kesako-${scene.file}.png`);
            const out = path.join(dir, `${scene.file}.png`);
            const convert = spawnSync('convert', [shot, '-dither', 'None', '-colors', '128', `PNG8:${out}`], { stdio: 'inherit' });
            if (convert.status !== 0) throw new Error('convert failed');
            console.log(`${scene.file}: ${Math.round(fs.statSync(out).size / 1024)} KB`);
        }
        if (errors.length) throw new Error(`page errors: ${errors.join('; ')}`);
    }, { width, height });
}

// Bounds of [lat, lon] points
export const boundsOf = points => [[Math.min(...points.map(p => p[0])), Math.min(...points.map(p => p[1]))],
    [Math.max(...points.map(p => p[0])), Math.max(...points.map(p => p[1]))]];

// Google-style encoded polyline -> [lat, lon] pairs
export function decodePolyline(points, precision) {
    const factor = 10 ** precision;
    const path = [];
    let lat = 0;
    let lon = 0;
    let i = 0;
    const next = () => {
        let result = 0;
        let shift = 0;
        let b;
        do {
            b = points.charCodeAt(i++) - 63;
            result |= (b & 0x1f) << shift;
            shift += 5;
        } while (b >= 0x20);
        return result & 1 ? ~(result >> 1) : result >> 1;
    };
    while (i < points.length) {
        lat += next();
        lon += next();
        path.push([lat / factor, lon / factor]);
    }
    return path;
}
