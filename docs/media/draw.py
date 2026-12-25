"""Draws the vector pictures of the README: the pool, the buttons, the badges and the tiles of sections.

    pip install fonttools
    python docs/media/draw.py

The beasts, the tiles and the colours repeat crates/hp-ui (picture.rs, tile.rs, tokens.rs), so the
page looks like the program. Text becomes outlines: GitHub shows an SVG without outside fonts.
"""

import hashlib
import math
import re
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

HERE = Path(__file__).parent
ASSETS = HERE.parent.parent / "crates/hp-ui/assets"

# picture.rs
SIDE = 10
MASK_ROWS = (4, 5)
EYES = (2, 3, 6, 7)
COATS = ("FF7A45", "FFC21A", "3E7BFA", "17B26A", "F06BB0", "8B6CF0", "25B7D3", "E5484D")
EARS = (
    ((1, 0), (8, 0), (1, 1), (2, 1), (7, 1), (8, 1)),
    ((4, 0), (5, 0), (4, 1)),
    ((0, 1), (9, 1), (0, 2), (9, 2)),
    ((2, 1), (4, 1), (5, 1), (7, 1)),
    ((2, 0), (7, 0), (2, 1), (3, 1), (6, 1), (7, 1)),
)
MOUTHS = (
    ((4, 7), (5, 7)),
    ((3, 7), (4, 8), (5, 8), (6, 7)),
    ((3, 7), (4, 7), (5, 7), (6, 7)),
    ((5, 7),),
)
CUTS = (
    (),
    ((1, 2), (8, 2), (1, 9), (8, 9)),
    ((1, 2), (2, 2), (7, 2), (8, 2), (1, 9), (8, 9)),
)
MARK_BODY, MARK_SHADE = "FFD21F", "F0C000"
DARK, CLOSED = "131313", "8E8E88"

THEMES = {
    "dark": {"ground": "090909", "island": "161616", "text": "F5F5F5", "second": "A8A8A8"},
    "light": {"ground": "EBEBEB", "island": "FFFFFF", "text": "121212", "second": "5B5B5B"},
}

def blend(over, under, share):
    pairs = [(int(over[i : i + 2], 16), int(under[i : i + 2], 16)) for i in (0, 2, 4)]
    return "".join(f"{round(a * share + b * (1 - share)):02X}" for a, b in pairs)


def cells(points, size, x=0.0, y=0.0):
    """One path of square pixels, neighbours in a row joined."""
    path = []
    for row in range(SIDE * 4):
        columns = sorted(column for column, line in points if line == row)
        while columns:
            start = columns.pop(0)
            end = start + 1
            while columns and columns[0] == end:
                end = columns.pop(0) + 1
            left, top, width = x + start * size, y + row * size, (end - start) * size
            path.append(f"M{left:g} {top:g}h{width:g}v{size:g}h{-width:g}z")
    return "".join(path)


class Beast:
    def __init__(self, name=None):
        if name is None:
            self.body, self.shade = MARK_BODY, MARK_SHADE
            self.ears, self.mouth, self.cut = EARS[0], (), ()
            self.cheeks = self.looks_right = False
            return
        byte = hashlib.sha256(name.encode()).digest()
        self.body = COATS[byte[0] % 8]
        self.shade = blend("000000", self.body, 0.18)
        self.cut = CUTS[byte[1] % 3]
        self.ears = EARS[byte[2] % 5]
        self.looks_right = byte[3] % 2 == 0
        self.mouth = MOUTHS[byte[4] % 4]
        self.cheeks = byte[5] % 2 == 0

    def layers(self):
        """Body, shade and mask."""
        head = {(c, r) for c in range(1, 9) for r in range(2, 10) if r not in MASK_ROWS}
        head -= set(self.cut)
        shade = {(c, r) for c, r in head if r == 9} | (head & set(self.mouth))
        if self.cheeks:
            shade |= head & {(1, 7), (8, 7)}
        ears = {(c, r) for c, r in self.ears}
        mask = {(c, r) for c in range(SIDE) for r in MASK_ROWS}
        return (head - shade) | ears, shade, mask

    def draw(self, size, x, y, mask, moves):
        body, shade, band = self.layers()
        whites = {(c, r) for c in EYES for r in MASK_ROWS}
        first = 1 if self.looks_right else 0
        pupils = {(EYES[0] + first, 5), (EYES[2] + first, 5)}
        closed = {(c, 5) for c in EYES}
        out = [f'<path fill="#{self.body}" d="{cells(body, size, x, y)}"/>']
        if shade:
            out.append(f'<path fill="#{self.shade}" d="{cells(shade, size, x, y)}"/>')
        out.append(f'<path fill="#{mask}" d="{cells(band, size, x, y)}"/>')
        if moves:
            out.append(f'<path fill="#{CLOSED}" d="{cells(closed, size, x, y)}"/>')
        # The band again under the eyes: open eyes cover the closed ones whole.
        eyes = (
            f'<path fill="#FFF" d="{cells(whites, size, x, y)}"/>'
            f'<path fill="#{DARK}" d="{cells(pupils, size, x, y)}"/>'
        )
        out.append(f'<g class="{moves}">{eyes}</g>' if moves else eyes)
        return "".join(out)


class Type:
    def __init__(self, weight):
        self.font = TTFont(ASSETS / f"fonts/Onest-{weight}.ttf")
        self.glyphs, self.names = self.font.getGlyphSet(), self.font.getBestCmap()
        self.units = self.font["head"].unitsPerEm

    def width(self, text, size):
        return sum(self.glyphs[self.names[ord(c)]].width for c in text) * size / self.units

    def path(self, text, size, x, baseline):
        scale, out = size / self.units, []
        for letter in text:
            glyph = self.glyphs[self.names[ord(letter)]]
            pen = SVGPathPen(self.glyphs, lambda n: f"{n:.1f}".rstrip("0").rstrip("."))
            glyph.draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
            out.append(pen.getCommands())
            x += glyph.width * scale
        return "".join(out)


BOLD, SEMI, MEDIUM = Type("Bold"), Type("SemiBold"), Type("Medium")


def document(width, height, body, label, style=""):
    style = f"<style>{style}</style>" if style else ""
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" '
        f'viewBox="0 0 {width} {height}" role="img" aria-label="{label}">'
        f"<title>{label}</title>{style}{body}</svg>\n"
    )


def stairs(width, height, pixel=4, cut=2):
    """A rectangle whose corners are stairs of pixels, as those of the tiles."""
    step = pixel * cut
    corners = [f"v{pixel}h{pixel}", f"h-{pixel}v{pixel}", f"v-{pixel}h-{pixel}", f"h{pixel}v-{pixel}"]
    top_right, bottom_right, bottom_left, top_left = (corner * cut for corner in corners)
    return (
        f"M{step} 0H{width - step}{top_right}V{height - step}{bottom_right}"
        f"H{step}{bottom_left}V{step}{top_left}z"
    )


def pool(theme):
    """Rows of beasts round the name. A wave starts at the mark and wakes them one after another."""
    colors = THEMES[theme]
    plate, pitch, columns, rows = 64, 80, 14, 5
    width, height = 1200, 480
    left, top = (width - columns * pitch + 16) / 2, (height - rows * pitch + 16) / 2
    period = 9.0
    style = (
        "@keyframes w{0%,3%{opacity:0}4%,52%{opacity:1}53%,54%{opacity:0}55%,78%{opacity:1}"
        "79%,100%{opacity:0}}"
        "@keyframes b{0%,46%{opacity:1}47%,48%{opacity:0}49%,92%{opacity:1}93%,94%{opacity:0}"
        "95%,100%{opacity:1}}"
        "@keyframes h{0%,3%{transform:none}4%{transform:translateY(-4px)}6%,100%{transform:none}}"
        f".w{{animation:w {period:g}s linear infinite both}}"
        f".h{{animation:h {period:g}s steps(1) infinite both}}"
        ".b{animation:b 5s steps(1) infinite}"
        "@media (prefers-reduced-motion:reduce){.w,.h,.b{animation:none}}"
    )
    out = [f'<rect width="{width}" height="{height}" rx="26" fill="#{colors["ground"]}"/>']
    for row in range(rows):
        for column in range(columns):
            # The name lies in the middle.
            if 1 <= row <= 3 and 2 <= column <= 11:
                continue
            x, y = left + column * pitch, top + row * pitch
            beast = Beast(f"pool-{row * columns + column}")
            ground = blend(beast.body, colors["island"], 0.2)
            far = math.hypot(x + plate / 2 - 330, y + plate / 2 - height / 2)
            delay = far / 330
            style += f".d{row}_{column} *{{animation-delay:{delay:.2f}s}}"
            style += f".d{row}_{column}{{animation-delay:{delay:.2f}s}}"
            face = beast.draw(4, x + 12, y + 12, DARK, "w")
            out.append(
                f'<rect x="{x:g}" y="{y:g}" width="{plate}" height="{plate}" rx="19" fill="#{ground}"/>'
                f'<g class="h d{row}_{column}">{face}</g>'
            )
    size, mark = 104, 12
    word = BOLD.width("HiddenPool", size)
    whole = mark * SIDE + 36 + word
    x = (width - whole) / 2
    out.append(Beast().draw(mark, x, height / 2 - mark * 5, colors["text"], "b"))
    title = BOLD.path("HiddenPool", size, x + mark * SIDE + 36, height / 2 + size * 0.36)
    out.append(f'<path fill="#{colors["text"]}" d="{title}"/>')
    return document(width, height, "".join(out), "HiddenPool", style)


def letters(name):
    """A device as device.rs draws it: its rows of letters and the colour of its body."""
    source = (ASSETS.parent / "src/device.rs").read_text()
    picture, body = re.search(rf"Self::{name} => \(&(\w+), 0x(\w+)\)", source).groups()
    rows = re.search(rf"const {picture}: Drawing = \[(.*?)\];", source, re.S).group(1)
    return re.findall(r'"([^"]+)"', rows), body.replace("_", "")


def device(name, size, x, y):
    rows, body = letters(name)
    colors = {"#": body, "+": blend("000000", body, 0.18), "o": blend("FFFFFF", body, 0.8)}
    return "".join(
        f'<path fill="#{color}" d="{cells(places, size, x, y)}"/>'
        for letter, color in colors.items()
        if (places := {(c, r) for r, row in enumerate(rows) for c, at in enumerate(row) if at == letter})
    )


def button(theme, picture, title, hint):
    """The main action of the program: black, and white in the dark theme."""
    dark = theme == "dark"
    ground, text, second = ("F5F5F5", "121212", "5B5B5B") if dark else ("121212", "FFFFFF", "B4B4B4")
    height, start = 64, 74
    wide = max(SEMI.width(title, 18), MEDIUM.width(hint, 13))
    width = math.ceil((start + wide + 26) / 4) * 4
    out = [f'<path fill="#{ground}" d="{stairs(width, height)}"/>']
    out.append(device(picture, 4, 22, 14))
    out.append(f'<path fill="#{text}" d="{SEMI.path(title, 18, start, 29)}"/>')
    out.append(f'<path fill="#{second}" d="{MEDIUM.path(hint, 13, start, 48)}"/>')
    return document(width, height, "".join(out), f"{title}. {hint}")


def badge(name, value, color):
    """What something is on the left, what it says on the right in the colour of a section."""
    size, height, space = 13, 28, 12
    middle = math.ceil((SEMI.width(name, size) + 2 * space) / 4) * 4
    width = middle + math.ceil((SEMI.width(value, size) + 2 * space) / 4) * 4
    label = f"{name}: {value}"
    clip = f'<clipPath id="c"><path d="{stairs(width, height)}"/></clipPath>'
    body = (
        f'{clip}<g clip-path="url(#c)"><path fill="#2B2B2B" d="M0 0h{middle}v{height}H0z"/>'
        f'<path fill="#{color}" d="M{middle} 0H{width}v{height}H{middle}z"/></g>'
        f'<path fill="#F5F5F5" d="{SEMI.path(name, size, space, 18.5)}"/>'
        f'<path fill="#131313" d="{SEMI.path(value, size, middle + space, 18.5)}"/>'
    )
    return document(width, height, body, label)


def version():
    """The one in Cargo.toml: that of the release the buttons lead to."""
    manifest = (ASSETS.parent.parent.parent / "Cargo.toml").read_text()
    return re.search(r'^version = "(.+?)"', manifest, re.M).group(1)


TILES = {  # Colours of the sections, icons of Lucide (ISC license).
    "fingerprint": ("BDA8FF", """<path d="M12 10a2 2 0 0 0-2 2c0 1.02-.1 2.51-.26 4"/>
        <path d="M14 13.12c0 2.38 0 6.38-1 8.88"/><path d="M17.29 21.02c.12-.6.43-2.3.5-3.02"/>
        <path d="M2 12a10 10 0 0 1 18-6"/><path d="M2 16h.01"/><path d="M21.8 16c.2-2 .131-5.354 0-6"/>
        <path d="M5 19.5C5.5 18 6 15 6 12a6 6 0 0 1 .34-2"/><path d="M8.65 22c.21-.66.45-1.32.57-2"/>
        <path d="M9 6.8a6 6 0 0 1 9 5.2v2"/>"""),
    "proxy": ("75E08C", """<circle cx="12" cy="12" r="10"/>
        <path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>"""),
    "extensions": ("FF9DB5", """<path d="M15.39 4.39a1 1 0 0 0 1.68-.474 2.5 2.5 0 1 1 3.014 3.015 1 1 0
        0 0-.474 1.68l1.683 1.682a2.414 2.414 0 0 1 0 3.414L19.61 15.39a1 1 0 0 1-1.68-.474 2.5 2.5 0 1
        0-3.014 3.015 1 1 0 0 1 .474 1.68l-1.683 1.682a2.414 2.414 0 0 1-3.414 0L8.61 19.61a1 1 0 0
        0-1.68.474 2.5 2.5 0 1 1-3.014-3.015 1 1 0 0 0 .474-1.68l-1.683-1.682a2.414 2.414 0 0 1
        0-3.414L4.39 8.61a1 1 0 0 1 1.68.474 2.5 2.5 0 1 0 3.014-3.015 1 1 0 0 1-.474-1.68l1.683-1.682a2.414
        2.414 0 0 1 3.414 0z"/>"""),
    "password": ("FFB35C", """<rect width="18" height="11" x="3" y="11" rx="2"/>
        <path d="M7 11V7a5 5 0 0 1 10 0v4"/>"""),
    "agents": ("5FE3D2", """<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/>
        <path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/>"""),
    "transfer": ("7CC7FF", """<path d="M12 15V3"/><path d="m7 8 5-5 5 5"/>
        <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>"""),
}


def tile(name):
    color, icon = TILES[name]
    icon = re.sub(r"\s+", " ", icon)
    shape = stairs(40, 40)
    drawing = (
        '<svg x="10" y="10" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#131313" '
        f'stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{icon}</svg>'
    )
    return document(40, 40, f'<path fill="#{color}" d="{shape}"/>{drawing}', name)


BUTTONS = {
    "windows": ("Windows", {
        "en": ("Download for Windows", "Windows 10 22H2 or newer, 64-bit"),
        "ru": ("Скачать для Windows", "Windows 10 22H2 и новее, 64 бита"),
    }),
    "macos": ("Mac", {
        "en": ("Download for macOS", "macOS 13 or newer, M1 or newer"),
        "ru": ("Скачать для macOS", "macOS 13 и новее, M1 и новее"),
    }),
}


BADGES = {  # The name in English and in Russian, the value and the colour.
    "version": ("Version", "Версия", version(), "FFD21F"),
    "windows": ("Windows", "Windows", "10, 11", "7CC7FF"),
    "macos": ("macOS", "macOS", "13+", "BDA8FF"),
    "rust": ("Rust", "Rust", "GPUI", "FF9DB5"),
    "mcp": ("MCP", "MCP", "Claude, Cursor, Codex", "5FE3D2"),
    "license": ("License", "Лицензия", "MIT, Apache 2.0", "75E08C"),
}


def main():
    for name, (english, russian, value, color) in BADGES.items():
        (HERE / f"badge-{name}.svg").write_text(badge(english, value, color))
        if russian != english:
            (HERE / f"badge-{name}.ru.svg").write_text(badge(russian, value, color))
    for name in TILES:
        (HERE / f"tile-{name}.svg").write_text(tile(name))
    for theme in THEMES:
        (HERE / f"pool-{theme}.svg").write_text(pool(theme))
        for name, (picture, languages) in BUTTONS.items():
            for language, (title, hint) in languages.items():
                drawn = button(theme, picture, title, hint)
                (HERE / f"{name}-{language}-{theme}.svg").write_text(drawn)


if __name__ == "__main__":
    main()
