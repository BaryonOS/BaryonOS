"""The language resource that the tool writes is the one that ui/graphics reads."""
from pathlib import Path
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

    def test_unusable_input_is_refused(self):
        for make in (lambda: tool.words("nl", "latin", {"save": ""}),
                     lambda: tool.words("NL", "latin", {"save": "x"}),
                     lambda: tool.words("nl", "a" * 13, {"save": "x"}),
                     lambda: tool.resource({chr(97 + n // 26) + chr(97 + n % 26): b"" for n in range(65)})):
            with self.assertRaises(ValueError):
                make()


if __name__ == "__main__":
    unittest.main()
