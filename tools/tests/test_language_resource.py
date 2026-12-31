"""The language resource that the tool writes is the one that ui/graphics reads."""
from pathlib import Path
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


if __name__ == "__main__":
    unittest.main()
