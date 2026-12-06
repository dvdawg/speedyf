"""Builds SleepyF's app icon: the orbital from the app icon, tucked into bed.

    python3 scripts/sleepy-icon.py

Reads src-tauri/icons/app-icon-source.png and writes
src-tauri/icons/sleepy/icon.png (sleepy_icon.rs shows it while SleepyF is on).
The orbital is cut from the app icon itself, at its own size and place, so
the two icons stay in step; run this again whenever the app icon changes.

Needs Pillow and rsvg-convert (librsvg).
"""
import subprocess
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / 'src-tauri/icons/app-icon-source.png'
OUT = ROOT / 'src-tauri/icons/sleepy/icon.png'

# The tile's lilac, and the box around the orbital in the app icon.
TILE = (0xe3, 0xe1, 0xfd)
ORBITAL_BOX = (300, 235, 725, 790)

PILLOW = ('#f1eeff', '#e9e5ff')
COVER = ('#d3cbfc', '#c7bdfa')
SHEET = '#f7f5ff'
SHADE = 0.10
ZZZ = '#a99dfb'

# The blanket's top edge: a little higher over the body, easing down to the
# sides, a touch off centre so it reads as cloth rather than an arc.
EDGE = [(20, 750), (200, 696), (380, 668), (536, 654), (700, 663), (860, 692), (1004, 744)]

PILLOW_PATH = ('M296 330 C370 352 440 348 512 348 C584 348 654 352 728 330 C716 380 722 440 730 520 '
               'C664 506 590 502 512 502 C434 502 360 506 294 520 C302 440 308 380 296 330 Z')


def cut_orbital(icon: Image.Image) -> tuple[Image.Image, Image.Image]:
    """The orbital on a transparent ground, and the tile with it painted out."""
    x0, y0, x1, y1 = ORBITAL_BOX
    orbital = Image.new('RGBA', (x1 - x0, y1 - y0), (0, 0, 0, 0))
    src, dst = icon.load(), orbital.load()
    for y in range(y0, y1):
        for x in range(x0, x1):
            r, g, b, _ = src[x, y]
            distance = sum((v - t) ** 2 for v, t in zip((r, g, b), TILE)) ** 0.5
            alpha = min(1.0, max(0.0, (distance - 6) / 70))
            if alpha <= 0:
                continue
            # take the tile back out of the anti-aliased edge
            rgb = [min(255, max(0, round((v - (1 - alpha) * t) / alpha))) for v, t in zip((r, g, b), TILE)]
            dst[x - x0, y - y0] = (*rgb, round(alpha * 255))
    tile = icon.copy()
    ImageDraw.Draw(tile).rectangle(ORBITAL_BOX, fill=(*TILE, 255))
    return orbital, tile


def smooth(points: list[tuple[float, float]]) -> str:
    """A Catmull-Rom curve through the points, as SVG cubic Beziers."""
    path = f'M{points[0][0]} {points[0][1]}'
    padded = [points[0], *points, points[-1]]
    for i in range(1, len(padded) - 2):
        p0, p1, p2, p3 = padded[i - 1 : i + 3]
        c1 = (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6)
        c2 = (p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6)
        path += f' C{c1[0]:.1f} {c1[1]:.1f} {c2[0]:.1f} {c2[1]:.1f} {p2[0]} {p2[1]}'
    return path


def fold(x: float) -> float:
    """Depth of the turned-down sheet: deeper in the middle, thin at the sides."""
    return 14 + 16 * (1 - abs(x - 512) / 512)


def render(body: str) -> Image.Image:
    svg = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">{body}</svg>'
    png = subprocess.run(['rsvg-convert', '-w', '1024', '-h', '1024'], input=svg.encode(),
                         capture_output=True, check=True).stdout
    return Image.open(BytesIO(png)).convert('RGBA')


BEHIND = f'''<defs>
  <linearGradient id="p" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{PILLOW[0]}"/><stop offset="1" stop-color="{PILLOW[1]}"/></linearGradient>
  <filter id="s" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="12"/></filter>
</defs>
<path d="{PILLOW_PATH}" fill="#3b2f8f" opacity="{SHADE}" filter="url(#s)" transform="translate(0 10)"/>
<path d="{PILLOW_PATH}" fill="url(#p)" stroke="url(#p)" stroke-width="36" stroke-linejoin="round"/>'''

BLANKET = smooth(EDGE) + ' L1004 1004 L20 1004 Z'
COVER_PATH = smooth([(x, y + fold(x)) for x, y in EDGE]) + ' L1004 1004 L20 1004 Z'

IN_FRONT = f'''<defs>
  <path id="b" d="{BLANKET}"/>
  <clipPath id="c"><use href="#b"/></clipPath>
  <linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{COVER[0]}"/><stop offset="1" stop-color="{COVER[1]}"/></linearGradient>
  <filter id="s" x="-10%" y="-30%" width="120%" height="160%"><feGaussianBlur stdDeviation="8"/></filter>
</defs>
<use href="#b" fill="#3b2f8f" opacity="{SHADE}" filter="url(#s)" transform="translate(0 -6)"/>
<use href="#b" fill="{SHEET}"/>
<g clip-path="url(#c)"><path d="{COVER_PATH}" fill="url(#g)"/></g>
<g fill="none" stroke="{ZZZ}" stroke-linecap="round" stroke-linejoin="round" transform="skewX(-10) translate(-10 -24)">
  <path d="M690 316 h18 l-18 20 h18" stroke-width="9"/>
  <path d="M722 288 h24 l-24 26 h24" stroke-width="10"/>
  <path d="M760 250 h30 l-30 33 h30" stroke-width="11"/>
</g>'''


def main() -> None:
    icon = Image.open(SOURCE).convert('RGBA')
    orbital, tile = cut_orbital(icon)
    sleepy = tile
    sleepy.alpha_composite(render(BEHIND))
    sleepy.alpha_composite(orbital, ORBITAL_BOX[:2])
    sleepy.alpha_composite(render(IN_FRONT))
    # the app icon's own corners and margin
    sleepy.putalpha(icon.getchannel('A'))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    sleepy.save(OUT, optimize=True)
    print(f'wrote {OUT.relative_to(ROOT)}')


if __name__ == '__main__':
    main()
