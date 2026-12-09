// The page "Comment ça marche": generated from docs/kesako.md (scripts/build-explainer.mjs), committed, kept current.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { PAGE, SOURCE, renderArticle, renderPage, servedImage, webpSize } from '../../scripts/build-explainer.mjs';

const read = path => fs.readFileSync(new URL(`../../${path}`, import.meta.url), 'utf8');
const markdown = fs.readFileSync(SOURCE, 'utf8');
const fixedSize = () => [10, 10];

test('the page is current: generated again from the article, it does not change', () => {
    assert.equal(fs.readFileSync(PAGE, 'utf8'), renderPage(markdown),
        'docs/kesako.md or its images changed: run node scripts/build-explainer.mjs');
});

test('every image of the article is served, as WebP, its size read from its header', () => {
    const { images } = renderArticle(markdown);
    assert.ok(images.length > 0);
    for (const { served } of images) {
        const [width, height] = webpSize(fs.readFileSync(new URL(`../../${served}`, import.meta.url)));
        assert.ok(width > 0 && height > 0, served);
    }
    assert.equal(servedImage('../assets/img/comment-ca-marche/kesako-zones-centre.webp'),
        'assets/img/comment-ca-marche/kesako-zones-centre.webp');
});

test('the article points only to the served WebP files, and every one of them is used', () => {
    for (const href of ['./img/kesako/zones-centre.png', '../assets/img/comment-ca-marche/x.png', '../assets/img/x.webp',
        '../assets/img/comment-ca-marche/../x.webp']) {
        assert.throws(() => servedImage(href), /must point to a WebP file/, href);
    }
    const used = new Set(renderArticle(markdown).images.map(({ served }) => served.split('/').pop()));
    const files = fs.readdirSync(new URL('../../assets/img/comment-ca-marche/', import.meta.url));
    assert.deepEqual(files.filter(file => !used.has(file)), [], 'images not used by docs/kesako.md');
});

test('the first heading is the title, the others go one level down', () => {
    const { title, body } = renderArticle('# Titre\n\nTexte.\n\n# Partie\n\n## Section\n\n### Détail\n', fixedSize);
    assert.equal(title, 'Titre');
    assert.match(body, /<h2 id="partie">Partie<\/h2>/);
    assert.match(body, /<h3 id="section">Section<\/h3>/);
    assert.match(body, /<h4 id="detail">Détail<\/h4>/);
    assert.doesNotMatch(body, /<h1/);
});

test('links leaving the site open apart, images load lazily with their size', () => {
    const { body } = renderArticle('# T\n\n[a](https://fr.wikipedia.org/wiki/A) [b](legal) ![c](../assets/img/comment-ca-marche/x-y.webp)\n', fixedSize);
    assert.match(body, /<a href="https:\/\/fr\.wikipedia\.org\/wiki\/A" target="_blank" rel="noopener noreferrer">a<\/a>/);
    assert.match(body, /<a href="legal">b<\/a>/);
    assert.match(body, /<img src="assets\/img\/comment-ca-marche\/x-y\.webp" alt="c" width="10" height="10" loading="lazy">/);
});

test('every page has the same navigation and footer', () => {
    const part = (html, tag) => html.match(new RegExp(`<${tag} class="${tag}[^]*?</${tag}>`))[0];
    const pages = ['index.html', 'legal.html', 'comment-ca-marche.html'].map(read);
    for (const tag of ['nav', 'footer']) {
        for (const html of pages.slice(1)) assert.equal(part(html, tag), part(pages[0], tag), tag);
    }
});
