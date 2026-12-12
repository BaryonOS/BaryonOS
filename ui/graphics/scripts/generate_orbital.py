"""Compile Orbital v2 coverage masks from the design system, without executing JS.

Reference export uses librsvg 2.61.3 and Cairo 1.18.4. The checked-in A8
atlas keeps host and no_std builds independent of the exporter.
"""
import argparse
from pathlib import Path
import re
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


def mask(markup, stroke):
    # Only permit the primitive local geometry used by icons.js.
    doc = ET.fromstring(f"<g>{markup}</g>")
    for node in doc.iter():
        if node.tag not in ("g", "path", "circle", "rect", "ellipse"):
            raise ValueError(node.tag)
        if set(node.attrib) - set("cx cy r rx ry x y width height d transform class fill stroke".split()):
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
    for row in rows:
        first, *aliases = row.split()
        if any(icons[alias] != icons[first] for alias in aliases):
            raise ValueError(f"Alias geometry changed: {row}")
        masks.append(mask(icons[first], "1.6"))
    masks.append(mask(icons["nofiles"], "1.2"))
    if any(max(m) != 255 or not any(0 < a < 255 for a in m) for m in masks):
        raise ValueError("Empty or unfiltered mask")
    data = b"".join(masks)
    if args.check:
        if OUT.read_bytes() != data:
            raise ValueError("Stale Orbital atlas")
    else:
        OUT.write_bytes(data)
    print(f"{len(icons)} identifiers, {len(rows)} glyphs, one empty state, {len(data)} bytes")


if __name__ == "__main__":
    main()
