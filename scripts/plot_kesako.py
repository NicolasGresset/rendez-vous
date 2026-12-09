#!/usr/bin/env python3
"""Plot the comparison of the methods for docs/kesako.md.

Reads the rows written by `node scripts/eval/kesako.js compare --json FILE`
and draws two figures: each method's gap to the best bar (score équitable),
and its response time; with --estimate-cost, the cost of MOTIS's estimate
against the number of bars (`node scripts/eval/kesako-estimate-cost.js`).
Labels in French.

Usage: python3 scripts/plot_kesako.py COMPARE_JSON [--estimate-cost JSON]
"""

import argparse
import json
import statistics
from pathlib import Path

import matplotlib

matplotlib.use('Agg')
import matplotlib.pyplot as plt  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
OUTPUT_DIR = ROOT / 'docs' / 'img' / 'kesako'

MARK = '#2a78d6'
SURFACE = '#fcfcfb'
INK = '#0b0b0b'
SECONDARY_INK = '#52514e'
MUTED_INK = '#898781'
GRID = '#e1e0d9'
AXIS = '#c3c2b7'

METHODS = {
    'weber': 'bar le plus proche\nde la médiane',
    'bary': 'barycentre,\n8 bars',
    'brute': 'force brute',
    'zones': 'méthode\nhiérarchique\net zones',
}
# The brute force is the reference of the gaps: always 0, not drawn there
GAP_METHODS = {k: v for k, v in METHODS.items() if k != 'brute'}
CONFIGS = {'bike': 'Tous à vélo', 'transit': 'Tous en transports en commun'}
# The former page's 24 transit trips against the services it used, 3 groups,
# 2026-12-08 (`node scripts/eval/kesako.js services`), median of the three
FORMER_SERVICES_S = {'Transitous': 69.1, 'API Tisséo': 2.9}


def style(axes):
    """Recessive grid and axes."""
    axes.set_facecolor(SURFACE)
    axes.set_axisbelow(True)
    for side in ('top', 'right', 'left'):
        axes.spines[side].set_visible(False)
    axes.spines['bottom'].set_color(AXIS)
    axes.tick_params(length=0, colors=MUTED_INK, labelsize=9)


def plot_gaps(rows, output):
    """One dot per group: gap of the method's first bar to the best bar."""
    figure, panels = plt.subplots(1, 2, figsize=(10, 4.6), facecolor=SURFACE)
    for axes, (config, title) in zip(panels, CONFIGS.items()):
        style(axes)
        axes.grid(axis='y', color=GRID, linewidth=0.8)
        for k, method in enumerate(GAP_METHODS):
            gaps = [r['methods'][method]['half']['gapS'] / 60 for r in rows
                    if r['config'] == config]
            spread = [k + 0.2 * ((i % 7) - 3) / 3 for i in range(len(gaps))]
            axes.scatter(spread, gaps, s=22, color=MARK, alpha=0.75,
                         edgecolors=SURFACE, linewidths=1)
            median = statistics.median(gaps)
            axes.plot([k - 0.32, k + 0.32], [median, median], color=INK,
                      linewidth=2)
            axes.annotate(f'{median:.1f}'.replace('.', ','),
                          (k + 0.32, median), xytext=(3, 0),
                          textcoords='offset points', va='center',
                          fontsize=8, fontweight='bold', color=INK)
        axes.set_xticks(range(len(GAP_METHODS)), list(GAP_METHODS.values()),
                        fontsize=8)
        axes.set_title(title, loc='left', fontsize=11, color=INK, pad=8)
        axes.set_ylim(bottom=-1)
        axes.margins(y=0.08)
    panels[0].set_ylabel('minutes de plus que le meilleur bar',
                         color=MUTED_INK, fontsize=9)
    figure.suptitle('Écart au meilleur bar, 30 groupes de trois '
                    '(score équitable ; trait noir : médiane)\n'
                    'Le meilleur bar est celui de la force brute, '
                    'qui y est donc toujours.', x=0.01, ha='left', fontsize=12,
                    color=INK)
    figure.tight_layout()
    figure.savefig(output, dpi=160, facecolor=SURFACE)
    print(f'Written: {output}')


def plot_times(rows, output):
    """Median response time of each method, log scale."""
    figure, panels = plt.subplots(
        1, 2, figsize=(11, 4.6), sharey=True, facecolor=SURFACE,
        gridspec_kw={'width_ratios': [len(METHODS),
                                      len(METHODS) + len(FORMER_SERVICES_S)]})
    for axes, (config, title) in zip(panels, CONFIGS.items()):
        style(axes)
        axes.grid(axis='y', color=GRID, linewidth=0.8)
        labels, values = [], []
        for method, label in METHODS.items():
            labels.append(label)
            values.append(statistics.median(
                r['methods'][method]['ms'] / 1000 for r in rows
                if r['config'] == config))
        if config == 'transit':
            for service, seconds in FORMER_SERVICES_S.items():
                labels.append(f'barycentre,\n8 bars\n({service})')
                values.append(seconds)
        positions = range(len(values))
        axes.bar(positions, values, width=0.6, color=MARK)
        for x, value in zip(positions, values):
            text = f'{value:.2f} s' if value < 1 else f'{value:.1f} s'
            axes.annotate(text.replace('.', ','), (x, value), xytext=(0, 4),
                          textcoords='offset points', ha='center',
                          fontsize=8, color=SECONDARY_INK)
        axes.set_xticks(list(positions), labels, fontsize=8)
        axes.set_yscale('log')
        axes.set_ylim(0.02, 300)
        axes.set_yticks([0.1, 1, 10, 100], ['0,1 s', '1 s', '10 s', '100 s'])
        axes.minorticks_off()
        axes.set_title(title, loc='left', fontsize=11, color=INK, pad=8)
    panels[0].set_ylabel('secondes (échelle logarithmique)',
                         color=MUTED_INK, fontsize=9)
    panels[1].tick_params(labelleft=True)
    figure.suptitle('Temps de calcul, médiane (MOTIS sur un PC, sauf mention)',
                    x=0.01, ha='left', fontsize=12, color=INK)
    figure.tight_layout()
    figure.savefig(output, dpi=160, facecolor=SURFACE)
    print(f'Written: {output}')


def plot_estimate_cost(cost, output):
    """One person's estimate toward N bars, against N times the cost of one."""
    figure, axes = plt.subplots(figsize=(8, 4.6), facecolor=SURFACE)
    style(axes)
    axes.spines['left'].set_visible(False)
    axes.grid(axis='y', color=GRID, linewidth=0.8)
    sizes = sorted({r['n'] for r in cost['runs']})
    medians = [statistics.median(r['ms'] for r in cost['runs'] if r['n'] == n)
               for n in sizes]
    one = medians[0]
    axes.plot([0, sizes[-1]], [0, one * sizes[-1]], color=MUTED_INK,
              linewidth=1.5, linestyle=(0, (4, 3)))
    axes.annotate(f'{sizes[-1]} estimations vers 1 bar\n'
                  f'({sizes[-1]} × {one:.0f} ms ≈ {one * sizes[-1] / 1000:.1f} s)'
                  .replace('.', ','),
                  (sizes[-1] * 0.6, one * sizes[-1] * 0.6), xytext=(-10, 6),
                  textcoords='offset points', ha='right', va='bottom',
                  fontsize=9, color=SECONDARY_INK)
    axes.scatter([r['n'] for r in cost['runs']], [r['ms'] for r in cost['runs']],
                 s=14, color=MARK, alpha=0.45, linewidths=0)
    axes.plot(sizes, medians, color=MARK, linewidth=2, marker='o',
              markersize=5, markeredgecolor=SURFACE, markeredgewidth=1)
    axes.annotate(f'une estimation vers {sizes[-1]} bars\n'
                  f'({medians[-1] / 1000:.1f} s)'.replace('.', ','),
                  (sizes[-1], medians[-1]), xytext=(-6, 14),
                  textcoords='offset points', ha='right', va='bottom',
                  fontsize=9, color=INK)
    axes.set_xlim(0, sizes[-1] * 1.03)
    axes.set_ylim(0, one * sizes[-1] * 1.08)
    axes.set_xlabel('nombre de bars', color=MUTED_INK, fontsize=9)
    ticks = range(0, int(one * sizes[-1]) + 1, 1000)
    axes.set_yticks(list(ticks), [f'{ms // 1000} s' for ms in ticks])
    axes.set_title('Temps d\'une estimation pour une personne, selon le nombre '
                   'de bars\n(un point par mesure, '
                   f'{len(cost["runs"]) // len(sizes)} par nombre de bars ; '
                   'MOTIS sur un PC)',
                   loc='left', fontsize=11, color=INK, pad=8)
    figure.tight_layout()
    figure.savefig(output, dpi=160, facecolor=SURFACE)
    print(f'Written: {output}')


def main():
    """Read the comparison and draw both figures."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('compare', type=Path)
    parser.add_argument('--estimate-cost', type=Path)
    args = parser.parse_args()
    rows = json.loads(args.compare.read_text(encoding='utf-8'))
    OUTPUT_DIR.mkdir(parents=True, exist_ok=True)
    plot_gaps(rows, OUTPUT_DIR / 'comparaison-ecarts.png')
    plot_times(rows, OUTPUT_DIR / 'comparaison-temps.png')
    if args.estimate_cost:
        cost = json.loads(args.estimate_cost.read_text(encoding='utf-8'))
        plot_estimate_cost(cost, OUTPUT_DIR / 'cout-estimation.png')


if __name__ == '__main__':
    main()
