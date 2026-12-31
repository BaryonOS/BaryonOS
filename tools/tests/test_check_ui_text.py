"""Interface text: the JSON sources, the table generated into labels.rs and the glyph atlas agree."""
from pathlib import Path
import contextlib
import io
import itertools
import json
import re
import struct
import sys
import tempfile
import unittest
import unittest.mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_ui_text as checker

LABELS = '''catalog! {
    language_tag: "en", "nl";
    save: "Save", "Opslaan";
    space: "Space", "Spatie";
    power: "Power", "Aan/uit";
}
'''
ENGLISH = {"save": {"text": "Save"}, "space": {"text": "Space"}, "power": {"text": "Power"}}
ATLAS = "pub static CHARS: [u32; GLYPH_COUNT] = [\n%s,\n];" % ",".join(
    str(n) for n in [*range(32, 127), *range(160, 256), 0xFFFD])


def entry(text, english="Save", status="machine-translated"):
    return {"text": text, "source": checker.digest(english), "status": status}


DUTCH = {"save": entry("Opslaan", status="machine-translated"), "space": entry("Spatie", "Space", "machine-translated"),
         "power": entry("Aan/uit", "Power", "machine-translated")}


def write_locales(folder, en=ENGLISH, nl=DUTCH, top=None, **files):
    for name, messages in {"en": en, "nl": nl, **files}.items():
        if messages is not None:
            data = {"format": 1, "locale": name, "name": name, "messages": messages}
            Path(folder, f"{name}.json").write_text(
                json.dumps(data | (top or {}) if name == "de" else data), encoding="utf-8")


class UiTextTests(unittest.TestCase):
    def run_check(self, labels=LABELS, **files):
        with tempfile.TemporaryDirectory() as folder:
            write_locales(folder, **files)
            return checker.check(labels, ATLAS, Path(folder))

    def run_main(self, *arguments, labels=LABELS, **files):
        """Run the command on copies; return (exit code, output, errors, labels.rs afterwards)."""
        with tempfile.TemporaryDirectory() as folder:
            write_locales(folder, **files)
            target, glyphs = Path(folder, "labels.rs"), Path(folder, "atlas.rs")
            target.write_text(labels, encoding="utf-8")
            glyphs.write_text(ATLAS, encoding="utf-8")
            with unittest.mock.patch.multiple(checker, LABELS=target, ATLAS=glyphs, LOCALES=Path(folder)), \
                    unittest.mock.patch.object(sys, "argv", ["check_ui_text.py", *arguments]), \
                    contextlib.redirect_stdout(io.StringIO()) as output, \
                    contextlib.redirect_stderr(io.StringIO()) as errors:
                code = checker.main()
            return code, output.getvalue(), errors.getvalue(), target.read_text(encoding="utf-8")

    def assert_error(self, expected, errors):
        self.assertTrue(any(expected in error for error in errors), (expected, errors))

    def test_repository_sources_generate_the_committed_labels(self):
        labels = checker.LABELS.read_text(encoding="utf-8")
        errors, report, generated = checker.check(labels, checker.ATLAS.read_text(encoding="utf-8"), checker.LOCALES)
        self.assertEqual(errors, [])
        self.assertEqual(generated, labels)
        self.assertRegex(report[0], r"^en: [1-9]\d* messages")
        print("\n".join(line for line in report if not line.startswith("  ")))  # coverage, for the CI log

    def test_matching_sources_pass_and_the_language_tag_is_not_a_message(self):
        errors, report, generated = self.run_check()
        self.assertEqual((errors, generated), ([], LABELS))
        self.assertEqual(report, ["en: 3 messages, 0 critical", ("nl: 3/3 current, 0 stale, 0 missing, 0 obsolete, 0 over the expansion allowance; "
                                  "critical verified by a model 0, reviewed by a person 0 of 0")])

    def test_labels_are_generated_from_the_sources(self):
        english = {**ENGLISH, "save": {"text": "Store"}, "open": {"text": "Open", "context": "Button", "critical": True}}
        dutch = {**DUTCH, "power": entry("Uit", "Power", "machine-translated")}
        errors, _, generated = self.run_check(en=english, nl=dutch)
        self.assert_error("labels.rs differs from ui/locales", errors)
        # Changed English makes the Dutch stale, so English stands in.
        self.assertIn('    save: "Store", "Store";\n', generated)
        self.assertIn('    open: "Open", "Open";\n}', generated)
        self.assertIn('    power: "Power", "Uit";', generated)
        self.assertIn('    language_tag: "en", "nl";', generated)
        self.assertIn('    space: "Space", "Spatie";', generated)
        self.assertEqual(self.run_check(generated, en=english, nl=dutch)[0], [])

    def test_command_reports_and_writes_only_when_asked(self):
        changed = {**ENGLISH, "open": {"text": "Open"}}
        code, output, errors, labels = self.run_main()
        self.assertEqual((code, errors, labels), (0, "", LABELS))
        self.assertIn("nl: 3/3 current", output)
        code, _, errors, labels = self.run_main(en=changed)
        self.assertEqual((code, labels), (1, LABELS))
        self.assertIn("run python3 -B tools/check_ui_text.py --write", errors)
        code, _, errors, labels = self.run_main("--write", en=changed)
        self.assertEqual((code, errors), (0, ""))
        self.assertIn('    open: "Open", "Open";\n}', labels)
        long = {"save": entry("Speichern")}
        self.assertNotIn("long: save", self.run_main(de=long)[1])
        self.assertIn("long: save", self.run_main("--long", de=long)[1])

    def test_nothing_is_written_while_there_is_another_error(self):
        changed = {**ENGLISH, "open": {"text": "Open"}}
        cases = {
            "nl.json: missing": {"nl": None, "en": changed},
            "nl.json: save: needs text": {"nl": {**DUTCH, "save": {"text": "Opslaan"}}, "en": changed},
            "en.json: space: needs a lower-case key": {"en": {**changed, "space": {"text": ""}}},
            "cannot hold a quote": {"en": {**changed, "save": {"text": 'Save "all"'}}},
            "labels.rs: space is not in en.json": {"en": {k: v for k, v in changed.items() if k != "space"}},
            "labels.rs: power is not in en.json": {"en": {k: v for k, v in changed.items() if k != "power"}},
        }
        for expected, files in cases.items():
            with self.subTest(expected=expected):
                code, _, errors, labels = self.run_main("--write", **files)
                self.assertEqual((code, labels), (1, LABELS))
                self.assertIn(expected, errors)

    def test_unreadable_labels_fail(self):
        for line, expected in (("    Bad Line", "cannot read this catalogue line"),
                               ('    save: "Save", "Opslaan";', "duplicate key save")):
            with self.subTest(line=line):
                broken = LABELS.replace("catalog! {\n", f"catalog! {{\n{line}\n")
                self.assert_error(expected, self.run_check(broken)[0])
        self.assert_error("cannot find the catalogue", self.run_check("")[0])

    def test_broken_source_fails(self):
        cases = {
            "no glyph for 'ő'": {"text": "Save ő"},
            "cannot hold a quote": {"text": 'Save "all"'},
            "no glyph for '\ufffd'": {"text": "Save \ufffd"},
            "longer than max": {"text": "Save", "max": 3},
            "needs a lower-case key": {"text": "Save", "note": "x"},
        }
        for expected, source in cases.items():
            with self.subTest(expected=expected):
                self.assert_error(expected, self.run_check(en={**ENGLISH, "save": source})[0])
        self.assert_error("needs a lower-case key", self.run_check(en={**ENGLISH, "language_tag": {"text": "en"}})[0])
        self.assert_error("en.json", self.run_check(en=None)[0])

    def test_translation_is_counted_and_long_text_is_only_reported(self):
        english = {**ENGLISH, "save": {"text": "Save", "critical": True}}
        errors, report, _ = self.run_check(labels=LABELS.replace('"Opslaan"', '"Save"'), en=english, de={"save": entry("Speichern")})
        self.assertEqual(errors, [])
        self.assertEqual(report[:3], [
            "en: 3 messages, 1 critical",
            ("de: 1/3 current, 0 stale, 2 missing, 0 obsolete, 1 over the expansion allowance; "
             "critical verified by a model 0, reviewed by a person 0 of 1"),
            "  long: save"])

    def test_a_critical_text_without_the_stricter_check_is_built_in_as_english(self):
        english = {**ENGLISH, "save": {"text": "Save", "critical": True}}
        _, _, generated = self.run_check(en=english)
        self.assertEqual(generated, LABELS.replace('"Opslaan"', '"Save"'))

    def test_a_verified_status_holds_only_for_the_listed_text(self):
        for status, listed in itertools.product(checker.PINNED, ("Speichern", "Sichern", None)):
            with tempfile.TemporaryDirectory() as folder:
                write_locales(folder, de={"save": entry("Speichern", status=status)})
                if listed:
                    Path(folder, f"{status}.txt").write_text(
                        checker.verified_digest("de", "save", {"text": "Save"}, listed) + "\n", encoding="utf-8")
                errors = checker.check(LABELS, ATLAS, Path(folder))[0]
            if listed == "Speichern":
                self.assertEqual(errors, [])
            else:
                self.assert_error("is only for a text listed", errors)

    def test_stale_missing_and_obsolete_translations_do_not_fail(self):
        errors, report, _ = self.run_check(de={"save": entry("Speichern ő", english="Store"), "gone": entry("Weg")})
        self.assertEqual(errors, [])
        self.assertIn("de: 0/3 current, 1 stale, 2 missing, 1 obsolete", report[1])

    def test_broken_translation_fails(self):
        cases = {
            "no glyph for 'ж'": {"save": entry("Sж")},
            "known status": {"save": entry("Speichern", status="reviewed")},
            "needs text": {"save": entry(" ")},
            "a known status": {"save": entry("Speichern", status=[])},
            "not in Unicode NFC": {"save": entry("Sa\u0308ve")},
            "spaces at the ends differ": {"save": entry("Speichern ")},
        }
        for expected, messages in cases.items():
            with self.subTest(expected=expected):
                self.assert_error(expected, self.run_check(de=messages)[0])
        for expected, top in {"format must be 1": {"format": 2}, "needs exactly format": {"note": "x"},
                              "locale must match": {"locale": "fi"}}.items():
            with self.subTest(expected=expected):
                self.assert_error(expected, self.run_check(de={}, top=top)[0])
        with self.assertRaisesRegex(ValueError, "duplicate key"):
            json.loads('{"save": 1, "save": 2}', object_pairs_hook=checker.unique)
        self.assert_error("known status", self.run_check(de={"save": entry("Speichern", status="approved")})[0])
        self.assert_error("longer than max", self.run_check(
            en={**ENGLISH, "save": {"text": "Save", "max": 6}}, de={"save": entry("Speichern")})[0])
        self.assert_error("supported language", self.run_check(xx={"save": entry("Opslaan")})[0])
        self.assert_error("spaces at the ends differ", self.run_check(de={"save": entry(" Speichern")})[0])
        self.assert_error("cannot hold a quote", self.run_check(nl={**DUTCH, "save": entry('"Op"', status="machine-translated")})[0])

    def test_each_language_is_drawn_with_its_own_letters(self):
        for tag, good, bad in (("bg", "Запис", "Mentő"), ("el", "Άνοιγμα", "Запис"), ("hu", "Mentő", "Запис"),
                               ("nl", "Één", "Mentő")):
            others = {} if tag == "nl" else {"nl": DUTCH}
            for text, expected in ((good, None), (bad, "no glyph for")):
                files = {**others, tag: {**(DUTCH if tag == "nl" else {}), "save": entry(text)}}
                errors = [error for error in self.run_check(**files)[0] if "labels.rs differs" not in error]
                with self.subTest(tag=tag, text=text):
                    self.assert_error(expected, errors) if expected else self.assertEqual(errors, [])

    def test_short_status_texts_fit_a_narrow_screen_in_every_language(self):
        """A status line has 272 points on a screen of 320, the warning of a save conflict 264 on one of 400.

        On a screen of 320 points that warning has 184 points and ends in "..." in every language.

        The button for recently deleted files has 88 points for text on a narrow screen. A longer text ends
        in "...", which can hide what a button erases. A key of two names is one line, "first: second".
        The widths are those of the letter sets, at 100 % and 200 %, as Font::measure rounds them.
        """
        source = (checker.ROOT / "ui/native/src/render.rs").read_text(encoding="utf-8")
        body = source[source.index("fn status_labels("):source.index("pub fn status_label(")]
        pairs = [re.findall(r"Key::(\w+)", pair) for pair in re.findall(r"\[(\s*Key::[^\]]*)\]", body)]
        self.assertGreater(len(pairs), 40, "status_labels in render.rs has another form")
        self.assertEqual(sum(map(len, pairs)), body.count("Key::"), "a status text is not measured")
        # Letter-set records: Body regular at 100 % and 200 %, then Body semibold.
        room = {pair[-1]: (272, 1, 6) for pair in pairs} | {"conflict_compact": (264, 2, 7),
                                                                "fs_recent_short": (88, 2, 7)}
        # Sheets in a window of 320 points: buttons without a symbol, and the line below the table.
        room |= dict.fromkeys(["sheets_use_newer", "sheets_use_version", "sheets_save_mine", "not_now"], (228, 2, 7))
        # In a low window two choices stand beside each other; a long word takes the room of its symbol.
        room |= dict.fromkeys(["editor_save", "editor_cancel"], (102, 2, 7))
        lines = ["sheets_no_undo", "sheets_add_row", "sheets_too_wide", "sheets_out_of_memory"]
        lines += [f"sheets_refused sheets_{reason}" for reason in (
            "header_in_use", "not_a_number", "number_too_large", "row_limit", "column_limit", "cell_too_long",
            "text_limit", "last_column", "out_of_memory", "not_allowed")]
        # The reason that a formula fails, without the address of another cell.
        lines += ["sheets_cycle", "sheets_unknown_name", "sheets_bad_reference", "sheets_gone_reference",
                  "sheets_unclear_comma", "sheets_text_in_sum", "sheets_no_numbers", "sheets_too_much_work"]
        room |= dict.fromkeys(lines, (270, 0, 5))
        # In the menu of Sheets.
        room |= dict.fromkeys(["undo", "redo", "sheets_insert_row", "sheets_insert_column",
                               "sheets_delete_row", "sheets_delete_column"], (122, 0, 5))
        # The first account: notes of one line and the lines about the recovery key.
        room |= dict.fromkeys(["recovery_making", "recovery_no_u", "accounts_unread"], (488, 0, 5))
        room |= dict.fromkeys(["recovery_key_why", "recovery_key_once", "recovery_copy_why"], (512, 1, 6))
        # Why a sign-in or a first use is refused: the notice line of the panel.
        room |= dict.fromkeys(["sign_in_chip_locked", "sign_in_chip_wait", "sign_in_start_changed", "sign_in_damaged", "sign_in_newer", "drive_silent",
                               "sign_in_no_chip", "setup_after_restart", "setup_restart_first"],
                              (488, 0, 5))
        # Files: the button that erases all, and half a row of the document menu. A wait and more time
        # in the first use, and the row and the header line for windows.
        room |= {"fs_purge_all": (104, 2, 7), "fs_duplicate": (94, 2, 7),
                 "windows_swap": (260, 1, 6), "windows_choose": (260, 1, 6),
                 "divider_hint_short": (252, 0, 5)}
        room |= dict.fromkeys(["setup_slow", "setup_unknown", "recovery_extended", "recovery_retry"], (488, 0, 5))
        english = json.loads((checker.LOCALES / "en.json").read_text(encoding="utf-8"))["messages"]
        self.assertLessEqual(set(" ".join(room).split()), english.keys())
        advances = {name: self.advances(name) for name in ("latin", *set(checker.LETTER_SETS.values()))}
        wide = []
        for path in sorted(checker.LOCALES.glob("*.json")):
            sizes = advances[checker.LETTER_SETS.get(path.stem, "latin")]
            messages = json.loads(path.read_text(encoding="utf-8"))["messages"]
            for key, (limit, single, double) in room.items():
                if not messages.keys() >= set(key.split()):
                    continue
                text = ": ".join(messages[part]["text"] for part in key.split())
                width = max(-(-sum(sizes[size][letter] for letter in text) // (64 * scale))
                            for scale, size in ((1, single), (2, double)))
                if width > limit:
                    wide.append(f"{path.stem}: {key} is {width} of {limit} points wide: {text}")
            # The short state in the title of Sheets, beside the buttons to save and for the menu.
            for scale, small, body in ((1, 0, 2), (2, 5, 7)):
                texts = ((small, "editor_unsaved_compact"), (body, "editor_save"))
                width = sum(-(-sum(sizes[size][letter] for letter in messages[key]["text"]) // (64 * scale))
                            for size, key in texts)
                width += -(-3 * sizes[body]["·"] // (64 * scale))
                # Greek ends in "..." after "not sav", which says enough.
                if width > (223 if path.stem == "el" else 192):
                    wide.append(f"{path.stem}: the short state and the buttons are {width} points wide")
            # Three buttons beside each other on a desktop of 800 points at 200 %; else only one remains.
            keys = ("search", "files", "restore_windows")
            if messages.keys() >= set(keys):
                width = sum(-(-sum(sizes[7][letter] for letter in messages[key]["text"]) // 64) for key in keys)
                if width > 556:
                    wide.append(f"{path.stem}: the desktop buttons are {width} of 556 points wide")
        self.assertFalse(wide, "\n" + "\n".join(wide))

    @staticmethod
    def advances(name):
        """Per size of a letter set, the advance of each character in 1/64 pixel."""
        data = (checker.LETTERS / f"letters-{name}.bnls").read_bytes()
        count, = struct.unpack_from("<I", data, 12)
        letters = [chr(code) for code in struct.unpack_from(f"<{count}I", data, 36)]
        sizes, = struct.unpack_from("<H", data, 6)
        start = 36 + 4 * count + 4 * sizes
        return [{letter: struct.unpack_from("<H", data, start + 12 * (size * count + at) + 10)[0]
                 for at, letter in enumerate(letters)} for size in range(sizes)]

    def test_a_letter_key_reaches_every_entry_of_the_document_menu(self):
        """The menu finds an entry by its first letter, folded to a key when that is no ASCII letter."""
        source = checker.ROOT / "ui/native/src"
        code = (source / "controller.rs").read_text(encoding="utf-8")
        code = code[code.index("fn menu_initial("):]
        folded = set(re.findall(r"\('(.)', '[A-Z]'\)", code[:code.index("];")]))
        body = (source / "render.rs").read_text(encoding="utf-8")
        body = body[body.index("fn menu_label("):]
        keys = re.findall(r"UI\.(\w+)", body[:body.index("\n}\n")])
        self.assertEqual(len(keys), 8)
        for path in sorted(checker.LOCALES.glob("*.json")):
            messages = json.loads(path.read_text(encoding="utf-8"))["messages"]
            for key in keys:
                initial = messages[key]["text"][0]
                self.assertTrue("A" <= initial <= "Z" or initial in folded, f"{path.stem} {key}: {initial}")

    def test_a_translation_keeps_every_name_in_braces(self):
        order = "{weekday} {day}"
        english = {**ENGLISH, "date": {"text": order}}
        for text, wrong in {"{day}., {weekday}": False, "{day}.": True, "{day} {day} {weekday}": True, "{Tag} {weekday}": True,
                            "{day}. {weekday} {note": True}.items():
            errors = "\n".join(self.run_check(en=english, de={"date": entry(text, order)})[0])
            self.assertEqual("names in braces" in errors, wrong, text)

    def test_word_lists_keep_their_length_in_every_language(self):
        for key, count in {"short_weekdays": 7, "long_weekdays": 7, "short_months": 12, "long_months": 12}.items():
            words = " ".join(["Day"] * count)
            english = {**ENGLISH, key: {"text": words}}
            expected = f"{key}: needs {count} words"
            self.assert_error("labels.rs differs", self.run_check(en=english, de={key: entry(words, words)})[0])
            self.assert_error("de.json: " + expected, self.run_check(en=english, de={key: entry("Tag", words)})[0])
            self.assert_error("de.json: " + expected, self.run_check(
                en=english, de={key: entry(words.replace("Day ", " ", 1), words)})[0])
            self.assert_error("en.json: " + expected, self.run_check(en={**ENGLISH, key: {"text": "Day"}})[0])


if __name__ == "__main__":
    unittest.main()
