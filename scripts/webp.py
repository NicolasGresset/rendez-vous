"""Save the charts of docs/kesako.md as WebP, where the page serves them.

The same rule as scripts/webp.js: the smaller of lossy quality 82 and
lossless, by ImageMagick's `convert`, from a PNG drawn by matplotlib.
"""

import subprocess
import tempfile
from pathlib import Path

FIGURE_DIR = (Path(__file__).resolve().parent.parent
              / 'assets' / 'img' / 'comment-ca-marche')


def save_webp(figure, output, **savefig_kwargs):
    """Draw the figure to a PNG, then keep its smaller WebP as output."""
    with tempfile.TemporaryDirectory() as tmp:
        png = Path(tmp) / 'figure.png'
        figure.savefig(png, **savefig_kwargs)
        lossy = Path(tmp) / 'lossy.webp'
        lossless = Path(tmp) / 'lossless.webp'
        subprocess.run(['convert', png, '-quality', '82', f'webp:{lossy}'],
                       check=True)
        subprocess.run(['convert', png, '-define', 'webp:lossless=true',
                        f'webp:{lossless}'], check=True)
        smaller = min(lossy, lossless, key=lambda p: p.stat().st_size)
        output.parent.mkdir(parents=True, exist_ok=True)
        output.write_bytes(smaller.read_bytes())
    print(f'Written: {output}')
