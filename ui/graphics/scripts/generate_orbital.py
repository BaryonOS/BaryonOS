"""Compile Orbital v2 coverage masks from the design system, without executing JS.

Reference export uses librsvg 2.61.3 and Cairo 1.18.4. The checked-in A8
atlas keeps host and no_std builds independent of the exporter.
"""
import argparse
from math import exp
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET

import cairo
import gi

gi.require_version("Rsvg", "2.0")
from gi.repository import Rsvg

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "assets/orbital-icons.a8"
SIDE = 48
SAMPLES = 4


def sources():
    text = (ROOT.parent / "design/system/icons.js").read_text(encoding="utf-8")
    icons = {}
    for line in text.splitlines():
        if not re.match(r"^\s*\w+:", line):
            continue
        match = re.fullmatch(r"  (\w+): (?:'([^']+)'|ICONS\.(\w+)),?", line)
        if not match:
            raise ValueError(f"Unexpected icon declaration: {line[:32]}")
        name, markup, alias = match.groups()
        if name in icons:
            raise ValueError(name)
        icons[name] = markup or icons[alias]
    return icons


def mask(markup, stroke, *, name=None):
    # Only permit the primitive local geometry used by icons.js.
    doc = ET.fromstring(f"<g>{markup}</g>")
    allowed = set("cx cy r rx ry x y width height d transform class fill stroke".split())
    if name == "bestanden":
        # Horizon 1.2 ink-files is a single unfilled path with a wider stroke.
        if (len(doc) != 1 or doc[0].tag != "path" or len(doc[0])
                or not doc[0].get("d") or doc[0].get("stroke-width") != "2"):
            raise ValueError("Expected the Horizon Files path with stroke width 2")
        allowed = {"d", "stroke-width"}
    for node in doc.iter():
        if node.tag not in ("g", "path", "circle", "rect", "ellipse"):
            raise ValueError(node.tag)
        if set(node.attrib) - allowed:
            raise ValueError(node.tag)
        if node.get("fill", "none") not in ("none", "currentColor") or node.get("stroke", "none") != "none":
            raise ValueError("Unexpected paint")
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" '
           f'stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" '
           f'stroke-linejoin="round">{markup}</svg>')
    side = SIDE * SAMPLES
    surface = cairo.ImageSurface(cairo.FORMAT_A8, side, side)
    viewport = Rsvg.Rectangle()
    viewport.width = viewport.height = side
    handle = Rsvg.Handle.new_from_data(svg.encode())
    if not handle.render_document(cairo.Context(surface), viewport):
        raise ValueError("SVG rasterization failed")
    surface.flush()
    pixels = surface.get_data()
    stride = surface.get_stride()
    count = SAMPLES * SAMPLES
    return bytes(
        (sum(pixels[(y + j) * stride + x + i] for j in range(SAMPLES) for i in range(SAMPLES))
         + count // 2) // count
        for y in range(0, side, SAMPLES) for x in range(0, side, SAMPLES)
    )


def particle(markup):
    # Store only the occupied crop. A full second atlas would cost 115200 bytes.
    doc = ET.fromstring(f"<g>{markup}</g>")
    dots = doc.findall(".//*[@class='pc']")
    if not dots:
        return bytes(146)
    if len(dots) != 1 or dots[0].tag != "circle" or doc[-1] is not dots[0]:
        raise ValueError("Expected one topmost particle")
    layer = mask(ET.tostring(dots[0], encoding="unicode"), "1.6")
    points = [(i % SIDE, i // SIDE, a) for i, a in enumerate(layer) if a]
    left = min(x for x, _, _ in points)
    top = min(y for _, y, _ in points)
    crop = bytearray(144)
    for x, y, a in points:
        if x - left >= 12 or y - top >= 12:
            raise ValueError("Particle exceeds 12px crop")
        crop[(y - top) * 12 + x - left] = a
    return bytes((left, top)) + crop


def shadow(size, radius):
    # MF9: a black 28% shadow, 10px blur (sigma 5px). Store one quadrant
    # at 2x, including a three-sigma margin. The renderer applies the offset.
    edge = size - 2 * radius
    weights = [exp(-i * i / 200) for i in range(-30, 31)]
    norm = sum(weights)
    def line(y):
        dy = max(0, abs(y + 0.5) - edge)
        row = [max(0, abs(x + 0.5) - edge)**2 + dy**2 <= (2 * radius)**2
               for x in range(-size, size)]
        return [sum(weights[i - x + 30] for i in range(max(-size, x - 30),
                    min(size, x + 31)) if row[i + size]) / norm for x in range(size + 30)]
    rows = [line(y) for y in range(size)]
    return bytes(round(255 * 0.28 * sum(
        weights[i - y + 30] * rows[i if i >= 0 else -i - 1][x]
        for i in range(max(-size, y - 30), min(size, y + 31))) / norm)
        for y in range(size + 30) for x in range(size + 30))


def brand_mark(size):
    # The compact mark has its own silver gradient and coloured charges.
    source = ROOT.parent / "design/brand/mark-compact.svg"
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, size, size)
    viewport = Rsvg.Rectangle()
    viewport.width = viewport.height = size
    handle = Rsvg.Handle.new_from_data(source.read_bytes())
    if not handle.render_document(cairo.Context(surface), viewport):
        raise ValueError("Brand export failed")
    surface.flush()
    pixels = surface.get_data()
    result = bytearray()
    for i in range(0, len(pixels), 4):
        value = int.from_bytes(pixels[i:i + 4], sys.byteorder)
        alpha = value >> 24
        for shift in (16, 8, 0):
            channel = (value >> shift) & 255
            result.append((channel * 255 + alpha // 2) // max(1, alpha))
        result.append(alpha)
    return bytes(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    icons = sources()
    # Read the ordinal order directly from the Rust enum. Aliases share a mask.
    rust = (ROOT / "src/orbital.rs").read_text(encoding="utf-8")
    rows = re.findall(r"^    \w+, // ([\w ]+)$", rust, re.MULTILINE)
    names = [name for row in rows for name in row.split()]
    if sorted(names) != sorted(icons) or len(rows) != len(set(icons.values())):
        raise ValueError("Update the Symbol mapping for the complete SVG inventory")
    masks = []
    particles = []
    for row in rows:
        first, *aliases = row.split()
        if any(icons[alias] != icons[first] for alias in aliases):
            raise ValueError(f"Alias geometry changed: {row}")
        masks.append(mask(icons[first], "1.6", name=first))
        particles.append(particle(icons[first]))
    particles.append(particle(icons["nofiles"]))
    masks.append(mask(icons["nofiles"], "1.2"))
    if any(max(m) != 255 or not any(0 < a < 255 for a in m) for m in masks):
        raise ValueError("Empty or unfiltered mask")
    data = b"".join(masks)
    mark = brand_mark(31) + brand_mark(62)
    dest = OUT.with_name("orbital-mark.rgba")
    shadows = b"".join(shadow(n, r) for n, r in [(28, 8), (32, 9), (40, 12)])
    for path, content in [(OUT, data), (dest, mark),
                          (OUT.with_name("orbital-particles.a8"), b"".join(particles)),
                          (OUT.with_name("orbital-shadow.a8"), shadows)]:
        if not args.check:
            path.write_bytes(content)
        elif path.read_bytes() != content:
            raise ValueError(f"Stale Orbital atlas: {path.name}")
    print(f"{len(icons)} identifiers, {len(rows)} glyphs, one empty state, {len(data)} bytes")


if __name__ == "__main__":
    main()
