// build-explainer.js - Builds the page "Comment ça marche" (comment-ca-marche.html) from its source, docs/kesako.md,
// with marked (a development dependency: the site keeps no dependency and no build step, the page is committed).
// Images: the article points to the WebP files the page serves (assets/img/comment-ca-marche, written there by the
// figures' scripts, scripts/webp.js); their size goes in the page so that lazy loading does not shift the text.
// Usage: node scripts/build-explainer.mjs (after editing the article or its images). A unit test checks the page is current.

import fs from 'fs';
import path from 'path';
import { Marked } from 'marked';

const ROOT = path.join(path.dirname(new URL(import.meta.url).pathname), '..');
export const SOURCE = path.join(ROOT, 'docs', 'kesako.md');
export const PAGE = path.join(ROOT, 'comment-ca-marche.html');
const IMAGE_DIR = 'assets/img/comment-ca-marche';

// ../assets/img/comment-ca-marche/x.webp (from docs/, so that GitHub shows it too) -> assets/img/comment-ca-marche/x.webp
export const servedImage = href => {
    const match = href.match(new RegExp(`^\\.\\./(${IMAGE_DIR}/[\\w.-]+\\.webp)$`));
    if (!match) throw new Error(`image ${href}: the article must point to a WebP file of ../${IMAGE_DIR}/`);
    return match[1];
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
        content="Comment On se voit où ? choisit un lieu de rendez-vous équitable pour un groupe : temps de trajet, transports en commun, zones de bars.">
    <!-- Generated from docs/kesako.md by scripts/build-explainer.mjs: edit the article, then run the script -->
    <title>${title.replace(/<[^>]+>/g, '')} — On se voit où ?</title>
    <link rel="canonical" href="https://onsevoitou.fr/comment-ca-marche">
    <link rel="icon" href="/favicon.svg" type="image/svg+xml">
    <link rel="icon" href="/assets/img/site/icon-48.png" type="image/png" sizes="48x48">
    <link rel="apple-touch-icon" href="/assets/img/site/icon-180.png">
    <!-- What a shared link shows (scripts/build-site-images.mjs draws the image) -->
    <meta property="og:type" content="website">
    <meta property="og:site_name" content="On se voit où ?">
    <meta property="og:locale" content="fr_FR">
    <meta property="og:url" content="https://onsevoitou.fr/comment-ca-marche">
    <meta property="og:title" content="Comment ça marche ? — On se voit où ?">
    <meta property="og:description" content="Comment l'outil choisit un lieu équitable pour un groupe : temps de trajet, transports en commun, zones de bars.">
    <meta property="og:image" content="https://onsevoitou.fr/assets/img/site/share.png">
    <meta property="og:image:width" content="1200">
    <meta property="og:image:height" content="630">
    <meta property="og:image:alt" content="Trois personnes parties de trois endroits se rejoignent au même lieu">
    <meta name="twitter:card" content="summary_large_image">
    <link rel="stylesheet" href="css/fonts.css">
    <link rel="stylesheet" href="css/base.css">
    <link rel="stylesheet" href="css/article.css">
</head>

<body>

    <!-- ======= NAVIGATION ======= -->
    <nav class="nav" aria-label="Navigation principale">
        <div class="nav-inner">
            <a href="/" class="nav-logo">on se voit où&nbsp;?</a>
            <ul class="nav-links" role="list">
                <li class="nav-explainer"><a href="comment-ca-marche"><span class="nav-long">comment ça marche</span><span class="nav-short">infos</span></a></li>
                <li><a href="https://github.com/NicolasGresset/rendez-vous" target="_blank" rel="noopener noreferrer">code ↗</a></li>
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
            <span class="footer-text">© 2026 On se voit où&nbsp;?</span>
            <span class="footer-text">Toulouse, France &middot; <a href="comment-ca-marche">comment ça marche</a> &middot; <a href="legal">mentions légales et confidentialité</a> &middot; <a href="/#avis">donner un avis</a></span>
        </div>
    </footer>

</body>

</html>
`;
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
    const markdown = fs.readFileSync(SOURCE, 'utf8');
    fs.writeFileSync(PAGE, renderPage(markdown));
    const used = new Set(renderArticle(markdown).images.map(image => path.basename(image.served)));
    const unused = fs.readdirSync(path.join(ROOT, IMAGE_DIR)).filter(file => !used.has(file));
    console.log(`${path.relative(ROOT, PAGE)} written, ${used.size} images${unused.length ? `; not used by the article: ${unused.join(', ')}` : ''}`);
}
