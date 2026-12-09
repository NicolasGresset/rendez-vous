#!/usr/bin/env python3
"""Plot the places per zone of the bars of data/pois-toulouse.json.

The number of zones and the plotted figures are printed. Labels are in
French, for docs/kesako.md.

Usage: python3 scripts/plot_zones.py [--output FILE]
"""

import argparse
import json
from collections import Counter
from pathlib import Path

import matplotlib

matplotlib.use('Agg')
import matplotlib.pyplot as plt  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
DATA_FILE = ROOT / 'data' / 'pois-toulouse.json'
DEFAULT_OUTPUT = ROOT / 'docs' / 'img' / 'zones-distribution.png'

BAR_COLOR = '#2a78d6'
SURFACE = '#fcfcfb'
INK = '#0b0b0b'
SECONDARY_INK = '#52514e'
MUTED_INK = '#898781'
GRID = '#e1e0d9'
AXIS = '#c3c2b7'


def bar_zone_sizes(data):
    """Return the number of places of each zone of bars."""
    places_per_zone = Counter(
        place['zone'] for place in data['places'] if 'zone' in place
    )
    return [places_per_zone[index] for index, zone in enumerate(data['zones'])
            if zone['kind'] == 'bar']


def print_figures(sizes):
    """Print the figures behind the plot."""
    print(f'Zones of bars: {len(sizes)}')
    print(f'Bars: {sum(sizes)}')
    print(f'Largest zone: {max(sizes)}')
    print('Places in the zone: zones')
    for places, zones in sorted(Counter(sizes).items()):
        print(f'{places:>18}: {zones}')


def annotate(axes, distribution, largest):
    """Explain the lone bars and name the largest zone."""
    axes.annotate('bars seuls : en périphérie, ou sans autre bar\nà moins de 5 min à pied',
                  (1, distribution[1]), xytext=(2.2, distribution[1] * 0.8),
                  fontsize=9, color=SECONDARY_INK, va='center',
                  arrowprops={'arrowstyle': '-', 'color': AXIS})
    axes.annotate('place de la Trinité', (largest, distribution[largest]),
                  xytext=(largest - 0.4, distribution[largest] + 18),
                  fontsize=9, color=SECONDARY_INK, ha='right', va='center',
                  arrowprops={'arrowstyle': '-', 'color': AXIS})


def plot(sizes, output):
    """Draw the distribution and save it."""
    distribution = Counter(sizes)
    figure, axes = plt.subplots(figsize=(9, 4), facecolor=SURFACE)
    axes.bar(list(distribution), list(distribution.values()), width=0.72,
             color=BAR_COLOR)
    for places, zones in distribution.items():
        axes.annotate(str(zones), (places, zones), xytext=(0, 3),
                      textcoords='offset points', ha='center', fontsize=9,
                      color=SECONDARY_INK)
    axes.set_facecolor(SURFACE)
    axes.set_axisbelow(True)
    axes.grid(axis='y', color=GRID, linewidth=0.8)
    for side in ('top', 'right', 'left'):
        axes.spines[side].set_visible(False)
    axes.spines['bottom'].set_color(AXIS)
    axes.tick_params(length=0, colors=MUTED_INK, labelsize=9)
    axes.set_xticks(range(1, max(sizes) + 1))
    annotate(axes, distribution, max(sizes))
    axes.margins(y=0.12)
    axes.set_title('Nombre de bars par zone', loc='left', fontsize=12,
                   color=INK, pad=10)
    axes.set_xlabel('bars dans la zone', color=MUTED_INK, fontsize=9)
    axes.set_ylabel('zones', color=MUTED_INK, fontsize=9)
    figure.tight_layout()
    output.parent.mkdir(parents=True, exist_ok=True)
    figure.savefig(output, dpi=160, facecolor=SURFACE)
    print(f'Written: {output}')


def main():
    """Read the places file, print the figures and draw the plot."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('--output', type=Path, default=DEFAULT_OUTPUT)
    args = parser.parse_args()
    with DATA_FILE.open(encoding='utf-8') as file:
        sizes = bar_zone_sizes(json.load(file))
    print_figures(sizes)
    plot(sizes, args.output)


if __name__ == '__main__':
    main()
