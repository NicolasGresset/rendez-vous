// webp.js - Writes the figures of docs/kesako.md as WebP, where the page "Comment ça marche" serves them
// (assets/img/comment-ca-marche): each image the smaller of lossy quality 82 and lossless, by ImageMagick's `convert`.
// Neither always wins (measured 2026-12-09: lossless for charts and the search screenshots, lossy for the maps).
// scripts/webp.py applies the same rule to the Python charts.

const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');

const FIGURE_DIR = path.join(__dirname, '..', 'assets', 'img', 'comment-ca-marche');

// source (any image convert reads) -> target .webp; options go before the output (e.g. ['-colors', '128'])
function toWebp(source, target, options = []) {
    const lossy = `${target}.lossy`;
    const lossless = `${target}.lossless`;
    execFileSync('convert', [source, ...options, '-quality', '82', `webp:${lossy}`]);
    execFileSync('convert', [source, ...options, '-define', 'webp:lossless=true', `webp:${lossless}`]);
    const [keep, drop] = fs.statSync(lossy).size <= fs.statSync(lossless).size ? [lossy, lossless] : [lossless, lossy];
    fs.renameSync(keep, target);
    fs.unlinkSync(drop);
    return fs.statSync(target).size;
}

module.exports = { FIGURE_DIR, toWebp };
