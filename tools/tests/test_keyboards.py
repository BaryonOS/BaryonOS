import json
import unicodedata
import unittest
from pathlib import Path

from tools import check_ui_text as text

ROOT = Path(__file__).resolve().parents[2]
KEYBOARDS = {path.stem: json.loads(path.read_text(encoding="utf-8"))
             for path in sorted((ROOT / "ui/keyboards").glob("*.json"))}


class KeyboardTests(unittest.TestCase):
    def test_every_language_has_a_keyboard(self):
        locales = {path.stem for path in (ROOT / "ui/locales").glob("*.json")}
        self.assertEqual(set(KEYBOARDS), locales)

    def test_every_letter_of_the_interface_can_be_typed(self):
        for name, board in KEYBOARDS.items():
            typed = set("".join(board["rows"]) + "".join(board["hold"].values()))
            if "latin" in board:
                latin = KEYBOARDS[board["latin"]]
                typed |= set("".join(latin["rows"]) + "".join(latin["hold"].values()))
            messages = json.loads((ROOT / f"ui/locales/{name}.json").read_text(encoding="utf-8"))["messages"]
            used = {c for m in messages.values() for c in m["text"].lower() if c.isalpha()}
            with self.subTest(name):
                self.assertEqual(used - typed, set())

    def test_keys_are_unique_and_fit_the_design(self):
        for name, board in KEYBOARDS.items():
            keys = "".join(board["rows"])
            with self.subTest(name):
                self.assertEqual((board["format"], board["locale"], len(board["rows"])), (1, name, 3))
                self.assertEqual(len(keys), len(set(keys)))
                self.assertEqual(keys, keys.lower())
                self.assertLessEqual(max(map(len, board["rows"])), 12)
                self.assertEqual(len(board["quotes"]), 4)
                self.assertLessEqual(set(board["hold"]), set(keys))
                for held in board["hold"].values():
                    self.assertLessEqual(len(held), 12)
                    self.assertEqual(len(held), len(set(held)))

    def test_a_letter_with_an_accent_is_also_behind_its_base_letter(self):
        for name, board in KEYBOARDS.items():
            keys = set("".join(board["rows"])) - {"й"}
            for key in keys:
                base = unicodedata.normalize("NFD", key)[0]
                if base != key and base in keys:
                    with self.subTest(name, key=key):
                        self.assertIn(key, board["hold"].get(base, ""))

    def test_every_character_can_be_drawn(self):
        for name, board in KEYBOARDS.items():
            letters = "".join(board["rows"]) + "".join(board["hold"].values())
            shown = letters + "".join(board["upper"].get(c, c.upper()) for c in letters)
            shown += board["name"] + board["quotes"] + board["currency"] + board["decimal"]
            shown += board.get("number_keys", "") + board.get("other_keys", "")
            script = {"bg": "cyrillic", "el": "greek"}.get(name, "latin")
            with self.subTest(name):
                self.assertEqual(text.missing_glyphs(shown, text.letters(script)), "")


if __name__ == "__main__":
    unittest.main()
