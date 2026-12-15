// What search engines and shared links read: the head of each page, robots.txt and sitemap.xml
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';

const SITE = 'https://onsevoitou.fr';
const PAGES = { '/': 'index.html', '/comment-ca-marche': 'comment-ca-marche.html', '/legal': 'legal.html' };
const file = path => new URL(`../../${path}`, import.meta.url);
const read = path => fs.readFileSync(file(path), 'utf8');
const content = (html, name) => html.match(new RegExp(`<meta (?:property|name)="${name}" content="([^"]+)">`))?.[1];

test('each page gives its own address, a title and a description to a shared link', () => {
    for (const [url, name] of Object.entries(PAGES)) {
        const html = read(name);
        assert.ok(html.includes(`<link rel="canonical" href="${SITE}${url}">`), name);
        assert.equal(content(html, 'og:url'), SITE + url, name);
        for (const property of ['og:title', 'og:description', 'og:image:alt']) assert.ok(content(html, property), `${name} ${property}`);
    }
});

test('the images and icons named are served, the shared image at the size announced', () => {
    for (const name of Object.values(PAGES)) {
        const html = read(name);
        const image = content(html, 'og:image');
        assert.ok(image.startsWith(`${SITE}/`), 'an absolute address');
        const png = fs.readFileSync(file(image.slice(SITE.length + 1)));
        assert.equal(png.readUInt32BE(16), Number(content(html, 'og:image:width')));
        assert.equal(png.readUInt32BE(20), Number(content(html, 'og:image:height')));
        assert.ok(png.length < 300_000, 'light enough for messaging apps');
        const icons = [...html.matchAll(/<link rel="(?:icon|apple-touch-icon)" href="\/([^"]+)"/g)].map(m => m[1]);
        assert.equal(icons.length, 3, name);
        icons.forEach(icon => assert.ok(fs.existsSync(file(icon)), icon));
    }
});

test('the sitemap lists every page, and robots.txt gives its address', () => {
    const urls = [...read('sitemap.xml').matchAll(/<loc>([^<]+)<\/loc>/g)].map(m => m[1]);
    assert.deepEqual(urls.sort(), Object.keys(PAGES).map(url => SITE + url).sort());
    assert.ok(read('robots.txt').includes(`Sitemap: ${SITE}/sitemap.xml`));
});
