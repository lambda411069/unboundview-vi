#!/usr/bin/env python3
"""Generate the UnboundView VI visual identity.

The icon is the final direction: a solid, faceless ghost with a camera on its
chest, in front of a hollow geometric Roman numeral VI on a cyan-black field.

Outputs:
  assets/branding/icon.svg, icon.png, icon-512.png, icon-64.png, icon-40.png
  assets/branding/banner.svg / banner.png       1600x560 README hero
  assets/branding/social-preview.svg / .png     1280x640 GitHub social preview
  assets/branding/wordmark-light.svg / wordmark-dark.svg

Requires Python 3, fontTools, and rsvg-convert.
"""
from __future__ import annotations

import subprocess
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "branding"
FONTS = ROOT / "assets" / "fonts"

SORA = FONTS / "Sora.ttf"
SPACE = FONTS / "SpaceGrotesk.ttf"

UNBOUND_TRACKING = 14
VIEW_TRACKING = 14
VI_TRACKING = 14
GAP_VIEW = 22
GAP_VI = 38
VI_SCALE = 0.56
CAP_SORA = 730
CAP_SPACE = 700

TAGLINE = "THE VIEW, UNBOUND."
TAG_TRACKING = 120
SUBTITLE = "FREE CAMERA MOD  /  GTA VI 1.0.2.1  /  PENGVIN"
SUB_TRACKING = 60

_FONT_CACHE: dict[tuple[Path, int], TTFont] = {}


def font(path: Path, weight: int) -> TTFont:
    key = (path, weight)
    if key not in _FONT_CACHE:
        _FONT_CACHE[key] = instantiateVariableFont(
            TTFont(path), {"wght": weight}, inplace=False
        )
    return _FONT_CACHE[key]


def kerning(font_: TTFont, left: str, right: str) -> int:
    """Pair positioning from the first matching PairPos subtable."""
    if "GPOS" not in font_:
        return 0
    for lookup in font_["GPOS"].table.LookupList.Lookup:
        if lookup.LookupType != 2:
            continue
        for sub in lookup.SubTable:
            if sub.Format == 1:
                coverage = sub.Coverage.glyphs
                if left not in coverage:
                    continue
                for record in sub.PairSet[coverage.index(left)].PairValueRecord:
                    if record.SecondGlyph == right:
                        value = record.Value1
                        return value.XAdvance if value and hasattr(value, "XAdvance") else 0
            else:
                coverage = sub.Coverage.glyphs
                if left not in coverage:
                    continue
                left_class = sub.ClassDef1.classDefs.get(left, 0)
                right_class = sub.ClassDef2.classDefs.get(right, 0)
                value = sub.Class1Record[left_class].Class2Record[right_class].Value1
                return value.XAdvance if value and hasattr(value, "XAdvance") else 0
    return 0


def text_path(
    font_: TTFont, text: str, tracking: int = 0, start: float = 0.0
) -> tuple[str, float]:
    """Return an SVG path and the end pen position, in font units."""
    cmap = font_.getBestCmap()
    metrics = font_["hmtx"]
    glyphs = font_.getGlyphSet()
    pen = SVGPathPen(glyphs)
    x = start
    previous: str | None = None
    for character in text:
        name = cmap.get(ord(character))
        if name is None:
            continue
        if previous is not None:
            x += kerning(font_, previous, name)
        glyphs[name].draw(TransformPen(pen, (1, 0, 0, 1, x, 0)))
        x += metrics[name][0] + tracking
        previous = name
    return pen.getCommands(), x - tracking


UNBOUND_FONT = font(SORA, 600)
VIEW_FONT = font(SORA, 800)
VI_FONT = font(SORA, 600)
TAG_FONT = font(SPACE, 500)

UNBOUND_D, UNBOUND_W = text_path(UNBOUND_FONT, "UNBOUND", UNBOUND_TRACKING)
VIEW_START = UNBOUND_W + GAP_VIEW
VIEW_D, VIEW_END = text_path(VIEW_FONT, "VIEW", VIEW_TRACKING, VIEW_START)
VI_START = VIEW_END + GAP_VI
VI_D, VI_W = text_path(VI_FONT, "VI", VI_TRACKING)
WORDMARK_END = VI_START + VI_W * VI_SCALE
TAG_D, TAG_W = text_path(TAG_FONT, TAGLINE, TAG_TRACKING)
SUB_D, SUB_W = text_path(TAG_FONT, SUBTITLE, SUB_TRACKING)


# --------------------------------------------------------------------------
# Icon
# --------------------------------------------------------------------------

ICON_GHOST = (
    "M256 118 C310 118 346 158 346 216 L346 344 "
    "C346 370 318 380 306 358 C292 334 276 352 268 370 "
    "C262 384 250 384 244 370 C236 352 220 334 206 358 "
    "C194 380 166 370 166 344 L166 216 C166 158 202 118 256 118 Z"
)

# Hollow geometric VI: only the outline is drawn. This is deliberately not
# the serif/neon treatment of the official GTA VI lettering.
ICON_VI = """<g fill="none" stroke="#18C9BC" stroke-width="14" stroke-linejoin="round">
    <path d="M72 92 L205 420 L338 92 L284 92 L205 345 L126 92 Z"/>
  </g>
  <rect x="366" y="92" width="62" height="306" rx="6" fill="none" stroke="#18C9BC" stroke-width="14"/>"""

ICON_CAMERA = """<rect x="230" y="213" width="52" height="17" rx="6" fill="#041316"/>
    <rect x="202" y="225" width="108" height="72" rx="14" fill="#041316"/>
    <circle cx="256" cy="261" r="24" fill="#06282C"/>
    <circle cx="256" cy="261" r="24" fill="none" stroke="#8CF5FF" stroke-width="6"/>
    <circle cx="256" cy="261" r="10.5" fill="#60EFDA"/>
    <circle cx="256" cy="261" r="5" fill="#031316"/>
    <circle cx="249" cy="254" r="3" fill="#FFFFFF" opacity="0.9"/>"""

ICON_BG = """<radialGradient id="bg" cx="50%" cy="47%" r="70%">
      <stop offset="0%" stop-color="#062A30"/>
      <stop offset="55%" stop-color="#03171C"/>
      <stop offset="100%" stop-color="#01080B"/>
    </radialGradient>"""


def icon_svg() -> str:
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" role="img" aria-label="UnboundView VI icon - a faceless ghost with a camera in front of the hollow Roman numeral VI">
  <title>UnboundView VI</title>
  <defs>
    {ICON_BG}
    <filter id="ghostShadow" x="-30%" y="-20%" width="160%" height="160%">
      <feDropShadow dx="0" dy="8" stdDeviation="9" flood-color="#00080A" flood-opacity="0.55"/>
    </filter>
  </defs>
  <rect width="512" height="512" fill="url(#bg)"/>
  {ICON_VI}
  <g filter="url(#ghostShadow)">
    <path d="{ICON_GHOST}" fill="#F2FFFB"/>
    {ICON_CAMERA}
  </g>
</svg>
'''


# --------------------------------------------------------------------------
# Wordmark and cards
# --------------------------------------------------------------------------


def wordmark_markup(
    *, gradient_id: str | None, unbound: str, view: str, vi: str
) -> str:
    view_fill = f"url(#{gradient_id})" if gradient_id else view
    return (
        f'<path d="{UNBOUND_D}" fill="{unbound}"/>\n'
        f'      <path d="{VIEW_D}" fill="{view_fill}"/>\n'
        f'      <g transform="translate({VI_START} 0) scale({VI_SCALE})">'
        f'<path d="{VI_D}" fill="{vi}"/></g>'
    )


def card(
    *,
    prefix: str,
    width: int,
    height: int,
    icon_x: float,
    icon_y: float,
    icon_size: float,
    icon_rx: float,
    text_x: float,
    cap: float,
    baseline: float,
    tag_cap: float,
    tag_base: float,
    rule_y: float,
    rule_x2: float,
    sub_cap: float,
    sub_base: float,
    frame_margin: float,
    frame_len: float,
    stars: list[tuple[float, float, float, float]],
) -> str:
    s = cap / CAP_SORA
    tag_s = tag_cap / CAP_SPACE
    sub_s = sub_cap / CAP_SPACE
    center_x = icon_x + icon_size / 2
    center_y = icon_y + icon_size / 2
    icon_text = (OUT / "icon.svg").read_text()
    inner = icon_text[icon_text.find(">") + 1 : icon_text.rfind("</svg>")]

    star_svg = "\n".join(
        f'    <circle cx="{x}" cy="{y}" r="{r}" opacity="{opacity}"/>'
        for x, y, r, opacity in stars
    )
    wordmark = wordmark_markup(
        gradient_id=f"{prefix}_view",
        unbound="#F2FFFB",
        view="#18C9BC",
        vi="#6FE9DD",
    )
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" role="img" aria-label="UnboundView VI - a free camera for GTA VI on PengVIn">
  <title>UnboundView VI</title>
  <defs>
    <radialGradient id="{prefix}_bg" cx="{center_x / width * 100:.2f}%" cy="50%" r="82%">
      <stop offset="0%" stop-color="#073238"/>
      <stop offset="48%" stop-color="#03171C"/>
      <stop offset="100%" stop-color="#01080B"/>
    </radialGradient>
    <radialGradient id="{prefix}_halo" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#56F0DB" stop-opacity="0.16"/>
      <stop offset="45%" stop-color="#18C9BC" stop-opacity="0.08"/>
      <stop offset="100%" stop-color="#18C9BC" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="{prefix}_rim" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#8CF5FF"/>
      <stop offset="100%" stop-color="#18C9BC"/>
    </linearGradient>
    <linearGradient id="{prefix}_view" x1="{VIEW_START}" y1="0" x2="{VIEW_END}" y2="0" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#8CF5FF"/>
      <stop offset="100%" stop-color="#18C9BC"/>
    </linearGradient>
    <linearGradient id="{prefix}_rule" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0%" stop-color="#8CF5FF" stop-opacity="0.9"/>
      <stop offset="60%" stop-color="#18C9BC" stop-opacity="0.65"/>
      <stop offset="100%" stop-color="#18C9BC" stop-opacity="0.1"/>
    </linearGradient>
    <clipPath id="{prefix}_icon_clip">
      <rect x="{icon_x}" y="{icon_y}" width="{icon_size}" height="{icon_size}" rx="{icon_rx}"/>
    </clipPath>
    <filter id="{prefix}_shadow" x="-30%" y="-30%" width="160%" height="170%">
      <feDropShadow dx="0" dy="18" stdDeviation="22" flood-color="#00040C" flood-opacity="0.75"/>
    </filter>
  </defs>

  <rect width="{width}" height="{height}" fill="url(#{prefix}_bg)"/>
  <circle cx="{center_x}" cy="{center_y}" r="{icon_size * 0.98}" fill="url(#{prefix}_halo)"/>
  <circle cx="{center_x}" cy="{center_y}" r="{icon_size * 0.72}" fill="none" stroke="#7BEFFF" stroke-width="1.2" opacity="0.11"/>
  <circle cx="{center_x}" cy="{center_y}" r="{icon_size * 0.88}" fill="none" stroke="#18C9BC" stroke-width="1.0" opacity="0.10"/>
  <g fill="#CFF7F2">
{star_svg}
  </g>

  <g filter="url(#{prefix}_shadow)">
    <g clip-path="url(#{prefix}_icon_clip)">
      <svg x="{icon_x}" y="{icon_y}" width="{icon_size}" height="{icon_size}" viewBox="0 0 512 512">
{inner}
      </svg>
    </g>
  </g>
  <rect x="{icon_x}" y="{icon_y}" width="{icon_size}" height="{icon_size}" rx="{icon_rx}" fill="none" stroke="url(#{prefix}_rim)" stroke-width="2.2" opacity="0.65"/>

  <g transform="translate({text_x} {baseline}) scale({s} {-s})">
      {wordmark}
  </g>
  <g transform="translate({text_x} {tag_base}) scale({tag_s} {-tag_s})">
    <path d="{TAG_D}" fill="#9AB4B8"/>
  </g>
  <rect x="{text_x}" y="{rule_y}" width="{rule_x2 - text_x}" height="2" fill="url(#{prefix}_rule)"/>
  <g transform="translate({text_x} {sub_base}) scale({sub_s} {-sub_s})">
    <path d="{SUB_D}" fill="#5C7A80"/>
  </g>

  <g fill="none" stroke="url(#{prefix}_rim)" stroke-width="3.2" stroke-linecap="round" opacity="0.38">
    <path d="M{frame_margin} {frame_margin + frame_len} V{frame_margin} H{frame_margin + frame_len}"/>
    <path d="M{width - frame_margin - frame_len} {frame_margin} H{width - frame_margin} V{frame_margin + frame_len}"/>
    <path d="M{width - frame_margin} {height - frame_margin - frame_len} V{height - frame_margin} H{width - frame_margin - frame_len}"/>
    <path d="M{frame_margin + frame_len} {height - frame_margin} H{frame_margin} V{height - frame_margin - frame_len}"/>
  </g>
</svg>
'''


def wordmark(light: bool) -> str:
    if light:
        mark = wordmark_markup(
            gradient_id="word_view", unbound="#F2FFFB", view="#18C9BC", vi="#6FE9DD"
        )
        gradient = f'''<linearGradient id="word_view" x1="{VIEW_START}" y1="0" x2="{VIEW_END}" y2="0" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#8CF5FF"/>
      <stop offset="100%" stop-color="#18C9BC"/>
    </linearGradient>'''
    else:
        mark = wordmark_markup(
            gradient_id=None, unbound="#071A1E", view="#071A1E", vi="#071A1E"
        )
        gradient = ""
    w = int(WORDMARK_END + 200)
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} 1000" role="img" aria-label="UnboundView VI wordmark">
  <title>UnboundView VI</title>
  <defs>
    {gradient}
  </defs>
  <g transform="translate(100 850) scale(1 -1)">
      {mark}
  </g>
</svg>
'''


def render(svg: Path, png: Path, width: int, height: int) -> None:
    subprocess.run(
        ["rsvg-convert", "-w", str(width), "-h", str(height), str(svg), "-o", str(png)],
        check=True,
    )


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "icon.svg").write_text(icon_svg())

    # Banner: 1600x560. The main wordmark cap is 86 px.
    cap_banner = 86
    banner_text_x = 400.0
    s_banner = cap_banner / CAP_SORA
    wordmark_end_px = banner_text_x + WORDMARK_END * s_banner
    banner = card(
        prefix="b",
        width=1600,
        height=560,
        icon_x=60,
        icon_y=130,
        icon_size=300,
        icon_rx=58,
        text_x=banner_text_x,
        cap=cap_banner,
        baseline=260,
        tag_cap=25,
        tag_base=318,
        rule_y=342,
        rule_x2=min(1500, wordmark_end_px),
        sub_cap=15,
        sub_base=386,
        frame_margin=36,
        frame_len=62,
        stars=[
            (1210, 86, 1.4, 0.38),
            (1340, 136, 1.0, 0.26),
            (1490, 92, 1.3, 0.32),
            (1050, 66, 0.9, 0.22),
            (1430, 470, 1.1, 0.20),
            (720, 72, 0.9, 0.22),
            (1530, 330, 0.9, 0.17),
            (820, 486, 0.8, 0.16),
        ],
    )
    (OUT / "banner.svg").write_text(banner)

    # Social preview: 1280x640. The icon and text block are both centred at y=320.
    cap_social = 66
    social_text_x = 370.0
    s_social = cap_social / CAP_SORA
    social_end_px = social_text_x + WORDMARK_END * s_social
    social = card(
        prefix="s",
        width=1280,
        height=640,
        icon_x=60,
        icon_y=180,
        icon_size=280,
        icon_rx=54,
        text_x=social_text_x,
        cap=cap_social,
        baseline=306,
        tag_cap=19,
        tag_base=350,
        rule_y=368,
        rule_x2=min(1210, social_end_px),
        sub_cap=12,
        sub_base=400,
        frame_margin=28,
        frame_len=50,
        stars=[
            (930, 82, 1.2, 0.34),
            (1090, 132, 0.9, 0.24),
            (1190, 90, 1.0, 0.26),
            (1010, 540, 0.9, 0.18),
            (760, 70, 0.8, 0.22),
            (820, 520, 0.9, 0.17),
            (1240, 300, 0.8, 0.15),
        ],
    )
    (OUT / "social-preview.svg").write_text(social)

    (OUT / "wordmark-light.svg").write_text(wordmark(True))
    (OUT / "wordmark-dark.svg").write_text(wordmark(False))

    render(OUT / "icon.svg", OUT / "icon.png", 1024, 1024)
    render(OUT / "icon.svg", OUT / "icon-512.png", 512, 512)
    render(OUT / "icon.svg", OUT / "icon-64.png", 64, 64)
    render(OUT / "icon.svg", OUT / "icon-40.png", 40, 40)
    render(OUT / "banner.svg", OUT / "banner.png", 1600, 560)
    render(OUT / "social-preview.svg", OUT / "social-preview.png", 1280, 640)
    print("wrote UnboundView VI branding to", OUT)


if __name__ == "__main__":
    main()
