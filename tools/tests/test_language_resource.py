"""The language resource that the tool writes is the one that ui/graphics reads."""
from pathlib import Path
import re
import hashlib
import json
import struct
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import language_resource as tool

GOLDEN = ROOT / "ui/graphics/tests/data/language.bnlr"


def example() -> bytes:
    """Two languages and a letter set, small enough to store next to the reader's tests."""
    return tool.resource({
        "latin": (ROOT / "ui/graphics/assets/letters-latin.bnls").read_bytes()[:64],
        "nl": tool.words("nl", "latin", {"save": "Opslaan", "quit": "Één café"}),
        "bg": tool.words("bg", "cyrillic", {"save": "Запис", "quit": "Изход"}),
    })


class LanguageResourceTests(unittest.TestCase):
    def test_the_stored_example_is_current(self):
        self.assertEqual(GOLDEN.read_bytes(), example())

    def test_unverified_critical_and_stale_texts_are_packed_in_english(self):
        entry = lambda text, status, english="Erase": {
            "text": text, "source": tool.text.digest(english), "status": status}
        critical, plain = {"text": "Erase", "critical": True}, {"text": "Erase"}
        for source, translation, expected in (
                (critical, entry("Wissen", "machine-translated"), "Erase"),
                (critical, entry("Wissen", "ai-verified"), "Wissen"),
                (plain, entry("Wissen", "machine-translated"), "Wissen"),
                (plain, entry("Wissen", "ai-verified", "Delete"), "Erase"),
                (plain, None, "Erase")):
            with self.subTest(source=source, translation=translation):
                self.assertEqual(tool.shown(source, translation), expected)

    def test_the_repository_packs_every_language(self):
        parts = tool.repository()
        languages = len(list(tool.text.LOCALES.glob("*.json")))
        # The letter sets, the words without English, and the places with English and the local names.
        self.assertEqual(int.from_bytes(parts[6:8], "little"), 3 + languages - 1 + languages + 1)

    def test_bulgarian_reads_both_page_tables_of_the_kernel(self):
        # The desktop trial depends on this: tools/run_window_files_projects.py chooses Bulgarian.
        parts = tool.repository()
        entry = parts.index(b"cyrillic\0")
        start, length = struct.unpack_from("<II", parts, entry + 12)
        self.assertTrue(start < 2 << 20 < start + length <= 4 << 20)

    def test_the_letter_sets_are_the_recorded_ones(self):
        assets = ROOT / "ui/graphics/assets"
        recorded = json.loads((assets / "inter-atlas-provenance.json").read_text(encoding="utf-8"))["letter_sets"]
        self.assertEqual({name: entry["sha256"] for name, entry in recorded.items()},
                         {path.stem.removeprefix("letters-"): hashlib.sha256(path.read_bytes()).hexdigest()
                          for path in assets.glob("*.bnls")})

    def test_unusable_input_is_refused(self):
        for make in (lambda: tool.words("nl", "latin", {"save": ""}),
                     lambda: tool.words("NL", "latin", {"save": "x"}),
                     lambda: tool.words("nl", "a" * 13, {"save": "x"}),
                     lambda: tool.resource({chr(97 + n // 26) + chr(97 + n % 26): b"" for n in range(65)})):
            with self.assertRaises(ValueError):
                make()


class ReadersTest(unittest.TestCase):
    """The hard stop of ADR-LANGUAGE-FILE: another process can measure which shared letters the
    desktop reads, so only programs that are built into the image may have the file."""

    def test_only_the_desktop_and_the_built_in_apps_have_the_file(self):
        kernel = Path(__file__).parents[2] / "kernel/src/m2/m3"
        language = (kernel / "window_language.rs").read_text()
        self.assertIn("fn reads(slot: usize) -> bool {\n    slot == COMP || APPS.contains(&slot) || asks_for_secrets(slot)\n}",
                      language)
        self.assertEqual(re.findall(r"return slot == (.+);", language), ["ENTRY", "usize::MAX"])
        window = (kernel / "window_session.rs").read_text()
        self.assertIn("const APP_COUNT: usize = 2 + EXTRA_APPS;\n"
                      "const APPS: [usize; APP_COUNT] = {\n    let mut apps = [MATERIAL; APP_COUNT];\n    apps[1] = CALC;\n"
                      "    let mut i = 0;\n    while i < EXTRA_APPS {\n        apps[2 + i] = BASE + i;\n        i += 1;\n"
                      "    }\n    apps\n};", window)
        self.assertRegex(window, r"\)\) \{\n    3\n\} else \{\n    0\n\};")
        body = window.split("pub(super) fn process_elf(slot: usize) -> &'static [u8] {")[1].split("\n}\n")[0]
        arms = re.findall(r"^        ([^#\s].*?) => (?:\{\s*)?(.+?),?$", body, re.M)
        programs = {program for slot, program in arms if re.search(r"\b(MATERIAL|COMP|CALC|BASE|ENTRY)\b", slot)}
        elf = 'include_bytes!(env!("NOS_{}_ELF"))'.format
        self.assertEqual(programs, {"projects::PROBE_ELF", "console::ELF", *map(elf, (
            "WINDOW_COMPOSITOR", "MATERIAAL", "CALCULATOR", "IMAGE_VIEWER", "TABLE_EDITOR", "DIAGNOSTICS_HELP"))})


if __name__ == "__main__":
    unittest.main()
