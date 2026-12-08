// Text colors against their backgrounds: 4.5:1 at least (WCAG AA for body text).
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { PARTICIPANT_COLORS } from '../../js/labels.js';

const css = fs.readFileSync(new URL('../../css/base.css', import.meta.url), 'utf8');
const variable = name => css.match(new RegExp(`--${name}:\\s*(#[0-9A-Fa-f]{6})`))[1];

const channels = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
// color-mix(in srgb, color share, base)
const mix = (color, share, base) => `#${channels(color).map((c, i) => Math.round(share * c + (1 - share) * channels(base)[i])
    .toString(16).padStart(2, '0')).join('')}`;

function luminance(hex) {
    const [r, g, b] = channels(hex).map(c => c / 255)
        .map(c => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const contrast = (a, b) => {
    const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (light + 0.05) / (dark + 0.05);
};

test('the white number is readable on every participant\'s color', () => {
    PARTICIPANT_COLORS.forEach(color => assert.ok(contrast(color, '#FFFFFF') >= 4.5, color));
});

test('muted and secondary text are readable on every background of the page', () => {
    for (const text of ['color-text-muted', 'color-text-secondary', 'color-text-primary']) {
        for (const background of ['color-bg', 'color-surface', 'color-surface-hover']) {
            const ratio = contrast(variable(text), variable(background));
            assert.ok(ratio >= 4.5, `${text} on ${background}: ${ratio.toFixed(2)}`);
        }
    }
});

test('muted text is readable on every participant\'s tinted trip card', () => {
    const rule = fs.readFileSync(new URL('../../css/rendez-vous.css', import.meta.url), 'utf8')
        .match(/\.trip-card \{[^}]*?--color-text-muted: var\(--([a-z-]+)\);[^}]*?color-mix\(in srgb, var\(--participant\) (\d+)%, var\(--([a-z-]+)\)\)/);
    const [, muted, share, base] = rule;
    PARTICIPANT_COLORS.forEach(color => {
        const ratio = contrast(variable(muted), mix(color, Number(share) / 100, variable(base)));
        assert.ok(ratio >= 4.5, `${color}: ${ratio.toFixed(2)}`);
    });
});
