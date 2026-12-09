// build-explainer.js - Builds the page "Comment ça marche" (comment-ca-marche.html) from its source, docs/kesako.md,
// with marked (a development dependency: the site keeps no dependency and no build step, the page is committed).
// Images: each one the article uses, from docs/img to assets/img/comment-ca-marche as WebP (ImageMagick, the smaller of
// lossy quality 82 and lossless), with its size in the page so that lazy loading does not shift the text.
// Usage: node scripts/build-explainer.mjs (after editing the article or its images). A unit test checks the page is current.

import fs from 'fs';
import path from 'path';
import { execFileSync } from 'child_process';
import { Marked } from 'marked';

const ROOT = path.join(path.dirname(new URL(import.meta.url).pathname), '..');
export const SOURCE = path.join(ROOT, 'docs', 'kesako.md');
export const PAGE = path.join(ROOT, 'comment-ca-marche.html');
const IMAGE_DIR = 'assets/img/comment-ca-marche';

// docs/img/kesako/zones-centre.png -> assets/img/comment-ca-marche/kesako-zones-centre.webp
export const servedImage = href => {
    const rel = href.replace(/^\.\/img\//, '');
    return `${IMAGE_DIR}/${rel.replace(/\.[a-z]+$/i, '').replace(/[/.]/g, '-')}.webp`;
};

// Width and height of a WebP file, from its header (simple lossy, lossless or extended)
export function webpSize(buffer) {
    const chunk = buffer.toString('ascii', 12, 16);
    if (chunk === 'VP8 ') return [buffer.readUInt16LE(26) & 0x3fff, buffer.readUInt16LE(28) & 0x3fff];
    if (chunk === 'VP8L') {
        const bits = buffer.readUInt32LE(21);
        return [(bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1];
    }
    if (chunk === 'VP8X') return [buffer.readUIntLE(24, 3) + 1, buffer.readUIntLE(27, 3) + 1];
    throw new Error(`not a WebP image (${chunk})`);
}

const escapeAttribute = s => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
const slug = text => text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase()
    .replace(/<[^>]+>/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

// The article's title and its body as HTML, and the images it uses ({ href, served })
export function renderArticle(markdown, sizeOf = served => webpSize(fs.readFileSync(path.join(ROOT, served)))) {
    const images = [];
    let title = null;
    const marked = new Marked({
        renderer: {
            // The first # is the page's title (its h1); the other headings go one level down (# parts are h2)
            heading({ tokens, depth }) {
                const text = this.parser.parseInline(tokens);
                if (depth === 1 && title === null) {
                    title = text;
                    return '';
                }
                const level = Math.min(depth + 1, 6);
                return `<h${level} id="${slug(text)}">${text}</h${level}>\n`;
            },
            link({ href, title: hint, tokens }) {
                const text = this.parser.parseInline(tokens);
                const external = /^https?:/.test(href) ? ' target="_blank" rel="noopener noreferrer"' : '';
                return `<a href="${escapeAttribute(href)}"${hint ? ` title="${escapeAttribute(hint)}"` : ''}${external}>${text}</a>`;
            },
            image({ href, text }) {
                const served = servedImage(href);
                images.push({ href, served });
                const [width, height] = sizeOf(served);
                return `<img src="${served}" alt="${escapeAttribute(text)}" width="${width}" height="${height}" loading="lazy">`;
            },
        },
    });
    const body = marked.parse(markdown);
    if (!title) throw new Error('the article has no title (# …)');
    return { title, body, images };
}

export function renderPage(markdown, sizeOf) {
    const { title, body } = renderArticle(markdown, sizeOf);
    const indented = body.trim().split('\n').map(line => (line ? `                ${line}` : line)).join('\n');
    return `<!DOCTYPE html>
<html lang="fr">

<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <meta name="description"
        content="Comment Rendez-vous choisit un lieu de rendez-vous équitable pour un groupe : temps de trajet, transports en commun, zones de bars.">
    <!-- Generated from docs/kesako.md by scripts/build-explainer.mjs: edit the article, then run the script -->
    <title>${title.replace(/<[^>]+>/g, '')} — Rendez-vous</title>
    <link rel="stylesheet" href="css/fonts.css">
    <link rel="stylesheet" href="css/base.css">
    <link rel="stylesheet" href="css/article.css">
</head>

<body>

    <!-- ======= NAVIGATION ======= -->
    <nav class="nav" aria-label="Navigation principale">
        <div class="nav-inner">
            <a href="/" class="nav-logo">rendez-vous.</a>
            <ul class="nav-links" role="list">
                <li class="nav-explainer"><a href="comment-ca-marche"><span class="nav-long">comment ça marche</span><span class="nav-short">infos</span></a></li>
                <li><a href="https://github.com/NicolasGresset/rendez-vous" target="_blank" rel="noopener noreferrer">code ↗</a></li>
                <li><a href="https://gresset-bourgeois.fr" target="_blank" rel="noopener noreferrer"><span class="nav-long">gresset-bourgeois.fr</span><span class="nav-short">ngb.</span> ↗</a></li>
            </ul>
        </div>
    </nav>

    <!-- ======= PAGE HEADER ======= -->
    <header class="page-header">
        <div class="container">
            <h1 class="page-header-title">${title}</h1>
        </div>
    </header>

    <main>
        <div class="container page-main">
            <div class="article-content article-content--parts">
${indented}
            </div>
        </div>
    </main>

    <!-- ======= FOOTER ======= -->
    <footer class="footer">
        <div class="footer-inner">
            <span class="footer-text">© 2026 <a href="https://gresset-bourgeois.fr">Nicolas Gresset-Bourgeois</a></span>
            <span class="footer-text">Toulouse, France &middot; <a href="comment-ca-marche">comment ça marche</a> &middot; <a href="legal">mentions légales et confidentialité</a> &middot; <a href="/#avis">donner un avis</a></span>
        </div>
    </footer>

</body>

</html>
`;
}

// The smaller of lossy and lossless WebP; sizes in bytes
function convert(source, target) {
    const lossy = `${target}.lossy`;
    const lossless = `${target}.lossless`;
    execFileSync('convert', [source, '-quality', '82', `webp:${lossy}`]);
    execFileSync('convert', [source, '-define', 'webp:lossless=true', `webp:${lossless}`]);
    const [keep, drop] = fs.statSync(lossy).size <= fs.statSync(lossless).size ? [lossy, lossless] : [lossless, lossy];
    fs.renameSync(keep, target);
    fs.unlinkSync(drop);
    return [fs.statSync(source).size, fs.statSync(target).size];
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
    const markdown = fs.readFileSync(SOURCE, 'utf8');
    const dir = path.join(ROOT, IMAGE_DIR);
    fs.rmSync(dir, { recursive: true, force: true });
    fs.mkdirSync(dir, { recursive: true });
    let before = 0;
    let after = 0;
    for (const { href, served } of renderArticle(markdown, () => [0, 0]).images) {
        const [a, b] = convert(path.join(path.dirname(SOURCE), href), path.join(ROOT, served));
        before += a;
        after += b;
    }
    fs.writeFileSync(PAGE, renderPage(markdown));
    console.log(`${path.relative(ROOT, PAGE)} written; images ${Math.round(before / 1024)} KB -> ${Math.round(after / 1024)} KB`);
}
