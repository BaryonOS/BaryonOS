#!/usr/bin/env python3
"""Canonical vector source of the Orbital v2 cursors.

Every role is a closed polygon in units of 1/16 logical pixel at 100 % scale,
with its hotspot at the origin. The native renderer
(ui/graphics/src/cursor.rs) rasterises the generated constants at any
fixed-point scale; there is no SVG or browser runtime. The design rationale,
the role inventory and the evidence limits are in docs/design/CURSOR-SYSTEM.md.

Usage: python3 -B ui/design/cursor/generate_cursor.py [--check]
"""
from __future__ import annotations

import math
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parents[2] / "graphics" / "src" / "cursor_geometry.rs"
UNIT = 16  # geometry units per logical pixel

# Halo (contrast outline) width around every role, in logical pixels.
HALO = 1.5

# Hotspot classes. A tip role's hotspot is the shape's origin, which lands on
# the top-left corner of the hotspot pixel. A centre role is symmetric about its
# origin; the rasteriser moves the origin to the hotspot pixel's centre after
# scaling, so the shape stays centred at every scale.
TIP, CENTRE = False, True

# Default: a recognisable left-leaning arrow. The tip is the hotspot; the
# left edge is vertical so the tip sits exactly on the pointed-at pixel.
DEFAULT = [
    (0, 0),
    (0, 17),
    (4.25, 13),
    (7.25, 19.25),
    (9.75, 18.25),
    (6.875, 12),
    (12, 12),
]


def rect(x0, y0, x1, y1):
    return [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]


def rotate(points, quarter_turns=0, degrees=None):
    """Rotate about the origin; 45-degree turns round to the 1/16 px grid."""
    if degrees is None:
        return [{0: (x, y), 1: (-y, x), 2: (-x, -y), 3: (y, -x)}[quarter_turns % 4] for x, y in points]
    c, s = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
    return [(grid(x * c - y * s), grid(x * s + y * c)) for x, y in points]


def grid(value):
    """Round half away from zero, so a point-symmetric shape stays symmetric."""
    return math.copysign(math.floor(abs(value) * UNIT + 0.5), value) / UNIT


def arc(radius, start, end, steps):
    """Points on a circle from `start` to `end` degrees (0 = east, clockwise on screen)."""
    return [(grid(radius * math.cos(math.radians(start + (end - start) * k / steps))),
             grid(radius * math.sin(math.radians(start + (end - start) * k / steps))))
            for k in range(steps + 1)]


def circle(radius, steps=32):
    return arc(radius, 0, 360, steps)[:-1]


# Double-headed arrow along x: 21 px long, 9 px heads, 3 px shaft. Odd widths
# put every straight edge on a pixel boundary at 100 % once centred.
DOUBLE = [(-10.5, 0), (-5.5, -4.5), (-5.5, -1.5), (5.5, -1.5), (5.5, -4.5), (10.5, 0),
          (5.5, 4.5), (5.5, 1.5), (-5.5, 1.5), (-5.5, 4.5)]
HEAD = [(10.5, 0), (6.5, -4), (6.5, 4)]
# Move: a slimmer four-way cross, so the heads keep a gap between them.
MOVE_ARM = [(-10.5, 0), (-6.5, -3.5), (-6.5, -0.5), (6.5, -0.5), (6.5, -3.5), (10.5, 0),
            (6.5, 3.5), (6.5, 0.5), (-6.5, 0.5), (-6.5, 3.5)]
TEXT = [rect(-2.5, -8.5, 2.5, -7.5), rect(-0.5, -8.5, 0.5, 8.5), rect(-2.5, 7.5, 2.5, 8.5)]
# Splitter: two arrows pointing away from a pair of bars.
SPLIT_ARROW = [(-10.5, 0), (-6.5, -4), (-6.5, -1.5), (-3.5, -1.5), (-3.5, 1.5), (-6.5, 1.5),
               (-6.5, 4)]
SPLIT = [SPLIT_ARROW, rotate(SPLIT_ARROW, 2), rect(-2.5, -6.5, -1.5, 6.5), rect(1.5, -6.5, 2.5, 6.5)]
# Ring with a slash from top left to bottom right; the inner circle is a hole.
RING = (8.5, 6)
SLASH = rotate(rect(-7.25, -1.25, 7.25, 1.25), degrees=45)
# Busy: a 300-degree ring segment, open at the top right (animated in slice 5).
BUSY = arc(8, -30, 270, 20) + list(reversed(arc(5.5, -30, 270, 20)))
# Background progress: the default arrow with a small ring segment below right.
PROGRESS_BADGE = [(x + 14, y + 17) for x, y in arc(4.5, -30, 270, 16) + list(reversed(arc(2.5, -30, 270, 16)))]

# name: (hotspot class, contours, holes). Holes take the opposite orientation;
# every other contour is filled and overlaps join (nonzero winding).
ROLES = {
    "DEFAULT": (TIP, [DEFAULT], []),
    "TEXT": (CENTRE, TEXT, []),
    "VERTICAL_TEXT": (CENTRE, [rotate(c, 1) for c in TEXT], []),
    "CROSSHAIR": (CENTRE, [rect(-8.5, -0.5, 8.5, 0.5), rect(-0.5, -8.5, 0.5, 8.5)], []),
    "CELL": (CENTRE, [rect(-6.5, -1.5, 6.5, 1.5), rect(-1.5, -6.5, 1.5, 6.5)], []),
    "RESIZE_EW": (CENTRE, [DOUBLE], []),
    "RESIZE_NS": (CENTRE, [rotate(DOUBLE, 1)], []),
    "RESIZE_NWSE": (CENTRE, [rotate(DOUBLE, degrees=45)], []),
    "RESIZE_NESW": (CENTRE, [rotate(DOUBLE, degrees=-45)], []),
    "RESIZE_COLUMN": (CENTRE, SPLIT, []),
    "RESIZE_ROW": (CENTRE, [rotate(c, 1) for c in SPLIT], []),
    "MOVE": (CENTRE, [MOVE_ARM, rotate(MOVE_ARM, 1)], []),
    "ALL_SCROLL": (CENTRE, [rotate(HEAD, k) for k in range(4)] + [circle(2.5, 16)], []),
    "NOT_ALLOWED": (CENTRE, [circle(RING[0]), SLASH], [circle(RING[1])]),
    "BUSY": (CENTRE, [BUSY], []),
    "BACKGROUND_PROGRESS": (TIP, [DEFAULT, PROGRESS_BADGE], []),
}


def units(value: float) -> int:
    scaled = value * UNIT
    if scaled != int(scaled):
        raise ValueError(f"{value} is not a multiple of 1/{UNIT} px")
    return int(scaled)


def area(points):
    return sum(x0 * y1 - x1 * y0 for (x0, y0), (x1, y1) in zip(points, points[1:] + points[:1]))


def oriented(points, positive):
    return points if (area(points) > 0) == positive else list(reversed(points))


def render() -> str:
    lines = [
        "// Generated by ui/design/cursor/generate_cursor.py; do not edit by hand.",
        f"// Units: 1/{UNIT} logical pixel at 100 % scale, hotspot at the origin.",
        f"pub(crate) const UNIT: i64 = {UNIT};",
        f"pub(crate) const HALO: i64 = {units(HALO)};",
        "",
        "/// One role: filled contours (holes run the other way) and its hotspot class.",
        "pub(crate) struct Shape {",
        "    pub(crate) centre: bool,",
        "    pub(crate) contours: &'static [&'static [(i64, i64)]],",
        "}",
    ]
    for name, (centre, filled, holes) in ROLES.items():
        contours = [oriented(c, True) for c in filled] + [oriented(c, False) for c in holes]
        names = []
        for k, points in enumerate(contours):
            names.append(f"{name}_{k}")
            # rustfmt's layout, so `cargo fmt --check` passes: one line up to
            # its 60-character array width, otherwise one point per line.
            head = f"const {name}_{k}: [(i64, i64); {len(points)}] = "
            single = "[" + ", ".join(f"({units(x)}, {units(y)})" for x, y in points) + "]"
            if len(single) <= 60 and len(head + single) < 100:
                lines.append(head + single + ";")
            else:
                lines.append(head + "[")
                lines += [f"    ({units(x)}, {units(y)})," for x, y in points]
                lines.append("];")
        refs = ", ".join(f"&{n}" for n in names)
        lines.append(f"pub(crate) const {name}: Shape = Shape {{")
        lines.append(f"    centre: {'true' if centre else 'false'},")
        if len(f"[{refs}]") <= 60:
            lines.append(f"    contours: &[{refs}],")
        else:
            lines.append("    contours: &[")
            lines += [f"        &{n}," for n in names]
            lines.append("    ],")
        lines.append("};")
    return "\n".join(lines) + "\n"


def main() -> int:
    text = render()
    if "--check" in sys.argv[1:]:
        if OUT.read_bytes() != text.encode("utf-8"):
            print(f"{OUT.name} is stale; run generate_cursor.py", file=sys.stderr)
            return 1
        return 0
    OUT.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
