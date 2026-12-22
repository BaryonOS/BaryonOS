"""Interface text: the JSON sources, the table generated into labels.rs and the glyph atlas agree."""
from pathlib import Path
import json
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_ui_text as checker

LABELS = '''impl Labels {
    pub fn power(&self) -> &'static str {
        match self.language_tag {
            "nl" => "Aan/uit",
            _ => "Power",
        }
    }
}
catalog! {
    language_tag: "en", "nl";
    save: "Save", "Opslaan";
}
keyboard_labels! {
    space: "Space", "Spatie";
}
'''
ENGLISH = {"save": {"text": "Save"}, "space": {"text": "Space"}, "power": {"text": "Power"}}
ATLAS = "pub static CHARS: [u32; GLYPH_COUNT] = [\n%s,\n];" % ",".join(
    str(n) for n in [*range(32, 127), *range(160, 256)])


def entry(text, english="Save", status="machine-translated"):
    return {"text": text, "source": checker.digest(english), "status": status}


DUTCH = {"save": entry("Opslaan", status="imported"), "space": entry("Spatie", "Space", "imported"),
         "power": entry("Aan/uit", "Power", "imported")}


class UiTextTests(unittest.TestCase):
    def run_check(self, labels=LABELS, en=ENGLISH, nl=DUTCH, **files):
        with tempfile.TemporaryDirectory() as folder:
            for name, messages in {"en": en, "nl": nl, **files}.items():
                if messages is not None:
                    Path(folder, f"{name}.json").write_text(json.dumps(
                        {"locale": name, "name": name, "messages": messages}), encoding="utf-8")
            return checker.check(labels, ATLAS, Path(folder))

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
        self.assertEqual(report, ["en: 3 messages, 0 critical", "nl: 3/3 current, 0 stale, 0 missing, 0 obsolete, 0 over the expansion allowance; "
                                  "critical independently reviewed 0/0"])

    def test_labels_are_generated_from_the_sources(self):
        english = {**ENGLISH, "save": {"text": "Store"}, "open": {"text": "Open", "context": "Button", "critical": True}}
        english.pop("space")
        dutch = {**DUTCH, "power": entry("Uit", "Power", "imported")}
        errors, _, generated = self.run_check(en=english, nl=dutch)
        self.assert_error("labels.rs differs from ui/locales", errors)
        # Changed English makes the Dutch stale, so English stands in; a key without source goes.
        self.assertIn('    save: "Store", "Store";\n    open: "Open", "Open";\n}', generated)
        self.assertIn('"nl" => "Uit",\n            _ => "Power",', generated)
        self.assertIn('    language_tag: "en", "nl";', generated)
        self.assertNotIn("space", generated)
        self.assertEqual(self.run_check(generated, en=english, nl=dutch)[0], [])

    def test_unreadable_labels_fail(self):
        for line, expected in (("    Bad Line", "cannot read this catalogue line"),
                               ('    save: "Save", "Opslaan";', "duplicate key save")):
            with self.subTest(line=line):
                broken = LABELS.replace("keyboard_labels! {\n", f"keyboard_labels! {{\n{line}\n")
                self.assert_error(expected, self.run_check(broken)[0])
        self.assert_error("cannot read power()", self.run_check(LABELS.split("catalog!")[1])[0])

    def test_broken_source_fails(self):
        cases = {
            "no glyph for 'ő'": {"text": "Save ő"},
            "cannot hold a quote": {"text": 'Save "all"'},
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
        for status, reviewed in (("machine-translated", 0), ("independently-reviewed", 1)):
            errors, report, _ = self.run_check(en=english, de={"save": entry("Speichern", status=status)})
            self.assertEqual(errors, [])
            self.assertEqual(report[:3], [
                "en: 3 messages, 1 critical",
                "de: 1/3 current, 0 stale, 2 missing, 0 obsolete, 1 over the expansion allowance; "
                f"critical independently reviewed {reviewed}/1",
                "  long: save"])

    def test_stale_missing_and_obsolete_translations_do_not_fail(self):
        errors, report, _ = self.run_check(de={"save": entry("Speichern ő", english="Store"), "gone": entry("Weg")})
        self.assertEqual(errors, [])
        self.assertIn("de: 0/3 current, 1 stale, 2 missing, 1 obsolete", report[1])

    def test_broken_translation_fails(self):
        cases = {
            "no glyph for 'ő'": {"save": entry("Mentő")},
            "known status": {"save": entry("Speichern", status="reviewed")},
            "needs text": {"save": entry("")},
            "not in Unicode NFC": {"save": entry("Sa\u0308ve")},
            "spaces at the ends differ": {"save": entry("Speichern ")},
        }
        for expected, messages in cases.items():
            with self.subTest(expected=expected):
                self.assert_error(expected, self.run_check(de=messages)[0])
        self.assert_error("known status", self.run_check(de={"save": entry("Speichern", status="imported")})[0])
        self.assert_error("longer than max", self.run_check(
            en={**ENGLISH, "save": {"text": "Save", "max": 6}}, de={"save": entry("Speichern")})[0])
        self.assert_error("supported language", self.run_check(xx={"save": entry("Opslaan")})[0])
        days = {**ENGLISH, "short_weekdays": {"text": "Mon Tue"}}
        errors = self.run_check(en=days, de={"short_weekdays": entry("Montag", "Mon Tue")})[0]
        self.assert_error("needs 2 words", errors)


if __name__ == "__main__":
    unittest.main()
