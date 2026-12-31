#!/usr/bin/env python3
"""Generate crates/ui-core/src/layout_table.rs from a release of xkeyboard-config.

Download ``xkeyboard-config-<version>.tar.xz`` and its signature from
https://www.x.org/releases/individual/data/xkeyboard-config/ and check the signature.
``libxkbcommon`` of the build computer reads the sources; the system itself reads only
the table.

The number of a layout is stored in settings, so a layout keeps its number for good: add
new layouts at the end of ``LAYOUTS`` and remove none. Before a new release goes in, read
the difference for the existing layouts: a sign that moves changes what a person types for
a password that is already stored. This table was made with libxkbcommon 1.6.0.

Usage: ``python3 -B tools/gen_keyboard_layouts.py xkeyboard-config-2.48.tar.xz --check``
(default) or ``--write``.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import sys
import tarfile
import tempfile
import unicodedata
from ctypes import c_char_p, c_int, c_size_t, c_uint32, c_void_p
from pathlib import Path

OUTPUT = Path(__file__).resolve().parents[1] / "crates/ui-core/src/layout_table.rs"
VERSION = "2.48"
DIGEST = "b77041324f0109f77161ee43743fe04baa485866af8460d31e476ad3f7648fd5"
# Symbols of xkeyboard-config, and the name of the layout in its own words.
LAYOUTS = (
    ("us", "English (US)"),
    ("us(intl)", "English (US, international)"),
    ("gb", "English (UK)"),
    ("ie", "English, Gaeilge (Éire)"),
    ("be", "België, Belgique (AZERTY)"),
    ("fr", "Français (AZERTY)"),
    ("ch(fr)", "Français (Suisse)"),
    ("ch", "Deutsch (Schweiz)"),
    ("de", "Deutsch (QWERTZ)"),
    ("es", "Español"),
    ("pt", "Português"),
    ("it", "Italiano"),
    ("dk", "Dansk"),
    ("no", "Norsk"),
    ("se", "Svenska"),
    ("fi", "Suomi"),
    ("ee", "Eesti"),
    ("lv", "Latviešu"),
    ("lt", "Lietuvių"),
    ("pl", "Polski"),
    ("cz", "Čeština (QWERTZ)"),
    ("cz(qwerty)", "Čeština (QWERTY)"),
    ("sk", "Slovenčina (QWERTZ)"),
    ("sk(qwerty)", "Slovenčina (QWERTY)"),
    ("hu", "Magyar (QWERTZ)"),
    ("si", "Slovenščina (QWERTZ)"),
    ("hr", "Hrvatski (QWERTZ)"),
    ("ro", "Română"),
    ("mt", "Malti"),
    ("gr", "Ελληνικά"),
    ("bg", "Български (БДС)"),
    ("bg(phonetic)", "Български (фонетична)"),
)
NOT_LATIN = ("gr", "bg")
# The places of `place` in layout.rs, as evdev key codes.
KEYS = (*range(10, 22), *range(24, 36), *range(38, 50), *range(51, 62), 94, 65)
# A key that waits for the next one: its combining mark and its own sign.
ACCENTS = {
    "dead_grave": "\u0300`", "dead_acute": "\u0301´", "dead_circumflex": "\u0302^",
    "dead_tilde": "\u0303~", "dead_macron": "\u0304¯", "dead_breve": "\u0306˘",
    "dead_abovedot": "\u0307˙", "dead_diaeresis": "\u0308¨", "dead_abovering": "\u030a˚",
    "dead_doubleacute": "\u030b˝", "dead_caron": "\u030cˇ", "dead_cedilla": "\u0327¸",
    "dead_ogonek": "\u0328˛",
}
GREEK_BOTH = 0x344  # the two dots with the stroke, typed as two accents
DEAD, CAPS = 0x8000, 0x4000


def xkbcommon() -> ctypes.CDLL:
    lib = ctypes.CDLL("libxkbcommon.so.0")
    for name, result, *arguments in (
        ("context_new", c_void_p, c_int),
        ("context_include_path_append", c_int, c_void_p, c_char_p),
        ("keymap_new_from_string", c_void_p, c_void_p, c_char_p, c_int, c_int),
        ("keymap_mod_get_index", c_uint32, c_void_p, c_char_p),
        ("keymap_num_levels_for_key", c_uint32, c_void_p, c_uint32, c_uint32),
        ("state_new", c_void_p, c_void_p),
        ("state_update_mask", c_int, c_void_p, *[c_uint32] * 6),
        ("state_key_get_one_sym", c_uint32, c_void_p, c_uint32),
        ("keysym_to_utf32", c_uint32, c_uint32),
        ("keysym_get_name", c_int, c_uint32, c_char_p, c_size_t),
    ):
        function = getattr(lib, f"xkb_{name}")
        function.restype, function.argtypes = result, arguments
    return lib


def read(lib: ctypes.CDLL, context: int, symbols: str) -> list[list[int]]:
    """For each key the value with Shift (1), the third level (2) and Caps Lock (4)."""
    text = ('xkb_keymap { xkb_keycodes { include "evdev" }; xkb_types { include "complete" };'
            f' xkb_compat {{ include "complete" }}; xkb_symbols {{ include "pc+{symbols}" }}; }};')
    keymap = lib.xkb_keymap_new_from_string(context, text.encode(), 1, 0)
    if not keymap:
        raise SystemExit(f"libxkbcommon cannot read {symbols}")
    state = lib.xkb_state_new(keymap)
    masks = [1 << lib.xkb_keymap_mod_get_index(keymap, name) for name in (b"Shift", b"Mod5", b"Lock")]

    def value(key: int, held: int) -> int:
        if held & 2 and lib.xkb_keymap_num_levels_for_key(keymap, key, 0) < 3:
            return 0
        lib.xkb_state_update_mask(state, sum(mask for bit, mask in enumerate(masks) if held >> bit & 1), 0, 0, 0, 0, 0)
        symbol = lib.xkb_state_key_get_one_sym(state, key)
        name = ctypes.create_string_buffer(64)
        lib.xkb_keysym_get_name(symbol, name, 64)
        if accent := ACCENTS.get(name.value.decode()):
            return DEAD | ord(accent[0])
        code = lib.xkb_keysym_to_utf32(symbol)
        if not code and name.value.startswith(b"0x"):
            code = symbol  # libxkbcommon 1.6 gives some capitals as a bare code point
        if code in (0xA0, 0x202F):
            return 0x20  # a space that only looks like one is a trap in a password
        # Accents and signs outside the table do nothing.
        return code if 0x20 <= code < CAPS and code not in (0x7F, 0xAD) else 0

    return [[value(key, held) for held in range(8)] for key in KEYS]


def compositions() -> list[tuple[int, int, int]]:
    marks = {ord(accent[0]): ord(accent[1]) for accent in ACCENTS.values()}
    bases = [chr(code) for code in (*range(0x41, 0x7B), *range(0x391, 0x3CA)) if chr(code).isalpha()]
    pairs = [(mark, 0x20, sign) for mark, sign in marks.items()]
    pairs += [(0x301, 0x308, GREEK_BOTH), (0x308, 0x301, GREEK_BOTH), (GREEK_BOTH, 0x20, 0x385)]
    for mark in (*marks, GREEK_BOTH):
        for base in bases:
            joined = unicodedata.normalize("NFC", base + unicodedata.normalize("NFD", chr(mark)))
            if len(joined) == 1 and ord(joined) < 0x400:
                pairs.append((mark, ord(base), ord(joined)))
    return sorted(pairs)


def generate(source: Path) -> str:
    lib = xkbcommon()
    context = lib.xkb_context_new(1)  # no layouts of the build computer
    lib.xkb_context_include_path_append(context, str(source).encode())
    capitals: dict[int, int] = {}
    unchanged: set[int] = set()
    reference = 0xCBF29CE484222325
    tables = []
    for symbols, name in LAYOUTS:
        rows = []
        for key, values in zip(KEYS, read(lib, context, symbols)):
            if symbols == "us" and key == 48:
                # Right Alt with ' or " already gave accents in Files and Sheets.
                values[2:4] = values[6:8] = [DEAD | 0x301, DEAD | 0x308]
            for held in range(4):
                if values[held] == 0xB5:
                    values[held | 4] = 0xB5  # not the Greek capital, which looks like M
            for held in range(8):
                reference = (reference ^ values[held]) * 0x100000001B3 % 2**64
            row = values[:4]
            for held in range(4):
                plain, locked = values[held], values[held | 4]
                if locked == plain:
                    unchanged.add(plain)
                elif locked == values[held ^ 1]:
                    row[held] |= CAPS
                elif capitals.setdefault(plain, locked) != locked:
                    raise SystemExit(f"Caps Lock has two meanings for {plain:#x}")
            rows.append(row)
        latin = symbols.partition("(")[0] not in NOT_LATIN
        tables.append((name, latin, symbols in ("us", "us(intl)"), rows))
    if both := unchanged & capitals.keys():
        raise SystemExit(f"Caps Lock has two meanings for {both}")
    pairs = compositions()
    lines = [
        f"//! Generated by tools/gen_keyboard_layouts.py from xkeyboard-config {VERSION}. Do not edit.",
        "//! Notices: docs/third-party/licenses/xkeyboard-config.txt.",
        "use super::Layout;",
        "",
        "/// The number that settings store is the position here, so the order never changes",
        "/// and nothing is removed.",
        f"pub static LAYOUTS: [Layout; {len(tables)}] = [",
    ]
    for name, latin, quotes, rows in tables:
        lines += ["    Layout {", f"        name: {json.dumps(name, ensure_ascii=False)},",
                  f"        latin: {str(latin).lower()},", f"        quotes: {str(quotes).lower()},", "        keys: ["]
        lines += [f"            [{', '.join(f'{value:#x}' for value in row)}]," for row in rows]
        lines += ["        ],", "    },"]
    lines += [
        "];",
        "",
        "/// Capitals for Caps Lock where Shift gives another sign, such as é on the key of 2.",
        f"pub(super) static CAPITALS: [(u16, u16); {len(capitals)}] = [",
        *(f"    ({small:#x}, {capital:#x})," for small, capital in sorted(capitals.items())),
        "];",
        "",
        "/// Accent, next character, result.",
        f"pub(super) static JOINED: [(u16, u16, u16); {len(pairs)}] = [",
        *(f"    ({mark:#x}, {base:#x}, {joined:#x})," for mark, base, joined in pairs),
        "];",
        "",
        "/// FNV-1a over what the generator read for each layout, key and state.",
        "#[cfg(test)]",
        f"pub(super) const REFERENCE: u64 = {reference:#x};",
        "",
    ]
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("archive", type=Path)
    mode = parser.add_mutually_exclusive_group()
    for name in ("--check", "--write"):
        mode.add_argument(name, action="store_true")
    args = parser.parse_args()
    if hashlib.sha256(args.archive.read_bytes()).hexdigest() != DIGEST:
        raise SystemExit(f"{args.archive} is not xkeyboard-config {VERSION}")
    with tempfile.TemporaryDirectory() as directory:
        with tarfile.open(args.archive) as archive:
            archive.extractall(directory, filter="data")
        text = generate(Path(directory, f"xkeyboard-config-{VERSION}"))
    if args.write:
        OUTPUT.write_text(text, encoding="utf-8")
    elif not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != text:
        print(f"{OUTPUT.name} differs from xkeyboard-config {VERSION}; run with --write", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
