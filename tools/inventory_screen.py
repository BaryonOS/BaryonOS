"""Read the text of the HW-INV inventory back from a picture of the screen (issue 2286).

The kernel draws with `ui_core::transcript`. This reader knows its places and the letter
shapes, and nothing about what should stand there. Small letters come back as capitals,
because the shapes are the same.
"""
from __future__ import annotations

import re

from common import ROOT

COLUMN, HEADER, CELL, LINE, MARGIN, INDENT = 48, 3, 6, 9, 8, 2
WIDTH = (COLUMN + 2) * CELL
TITLE = "BARYON OS HARDWARE INVENTORY"


def glyphs() -> dict[tuple[int, ...], str]:
    source = (ROOT / "crates/ui-core/src/font.rs").read_text(encoding="utf-8")
    found = {(0,) * 7: " "}
    for name, bits in re.findall(r"b'(\\?.)' => \[([\d, ]+)\],", source):
        found[tuple(int(value) for value in bits.split(","))] = name[-1]
    return found


def screen_text(width: int, height: int, pixels: bytes, title: str = TITLE) -> tuple[list[str], list[str]] | None:
    """(header, log) of a picture with three bytes for each pixel, or None without the title."""
    shapes = glyphs()

    def read(x: int, y: int, scale: int, count: int) -> str:
        text = ""
        for at in range(count):
            bits = tuple(sum((pixels[((y + row * scale) * width + x + (at * CELL + column) * scale) * 3] > 127)
                             << (4 - column) for column in range(5)) for row in range(7))
            text += shapes.get(bits, "?")
        return text.rstrip()

    for scale in range(1, 9):
        across = (width - 2 * MARGIN) // (CELL * scale)
        rows = (height - 2 * MARGIN) // (LINE * scale) - HEADER
        if across < len(title) or rows < 1:
            break
        header = [read(MARGIN, MARGIN + line * LINE * scale, scale, across) for line in range(HEADER)]
        if header[0] != title:
            continue
        log: list[str] = []
        for index in range((width - 2 * MARGIN) // (WIDTH * scale) * rows):
            column, line = divmod(index, rows)
            text = read(MARGIN + column * WIDTH * scale, MARGIN + (HEADER + line) * LINE * scale, scale, COLUMN)
            if text.startswith(" " * INDENT) and log:
                log[-1] = log[-1].ljust(COLUMN) + text[INDENT:]
            elif text:
                log.append(text)
        return header, log
    return None
