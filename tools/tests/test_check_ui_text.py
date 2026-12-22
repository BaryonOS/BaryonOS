"""Interface text must be readable by the catalogue parser and drawable by the atlas."""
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
'''
ATLAS = "pub static CHARS: [u32; GLYPH_COUNT] = [\n%s,\n];" % ",".join(
    str(n) for n in [*range(32, 127), *range(160, 256)])


def entry(text, english="Save", status="machine-translated"):
    return {"text": text, "source": checker.digest(english), "status": status}


class UiTextTests(unittest.TestCase):
    def run_check(self, labels=LABELS, **files):
        with tempfile.TemporaryDirectory() as folder:
            for name, messages in files.items():
                Path(folder, f"{name}.json").write_text(json.dumps(
                    {"locale": name, "name": name, "messages": messages}), encoding="utf-8")
            return checker.check(labels, ATLAS, Path(folder))

    def test_repository_text_passes(self):
        errors, report = checker.check(checker.LABELS.read_text(encoding="utf-8"),
                                       checker.ATLAS.read_text(encoding="utf-8"),
                                       checker.LOCALES)
        self.assertEqual(errors, [])
        self.assertRegex(report[0], r"^en, nl: [1-9]\d* messages")

    def test_catalogue_is_read_without_the_language_tag(self):
        errors, report = self.run_check()
        self.assertEqual((errors, report), ([], ["en, nl: 2 messages in the catalogue"]))

    def test_unreadable_duplicate_and_undrawable_catalogue_lines_fail(self):
        for line, expected in (('    quote: "Say \\"hi\\"", "Zeg hoi";', "cannot read"),
                               ('    save: "Save", "Bewaar";', "duplicate key save"),
                               ('    name: "Name", "Naam…";', "no glyph for '…'")):
            with self.subTest(line=line):
                errors, _ = self.run_check(LABELS[:-2] + line + "\n}\n")
                self.assertTrue(any(expected in error for error in errors), errors)
        errors, _ = self.run_check(LABELS.replace("pub fn power", "pub fn off"))
        self.assertIn("labels.rs: cannot read power()", errors)

    def test_translation_is_counted_and_long_text_is_reported_only(self):
        errors, report = self.run_check(de={"save": entry("Speichern"), "power": entry("Ein/Aus", "Power")})
        self.assertEqual(errors, [])
        self.assertEqual(report[1:], ["de: 2/2 current, 0 stale, 0 missing, 1 over the "
                                      "expansion allowance", "  long: save"])

    def test_stale_and_missing_translations_do_not_fail(self):
        errors, report = self.run_check(fi={"save": entry("Tallenna", "Store")})
        self.assertEqual(errors, [])
        self.assertIn("fi: 0/2 current, 1 stale, 1 missing", report[1])

    def test_broken_translations_fail(self):
        cases = {
            "no glyph for": {"save": entry("Αποθήκευση")},
            "not in the catalogue": {"gone": entry("Weg")},
            "known status": {"save": entry("Speichern", status="reviewed")},
            "needs text": {"save": {"text": "", "source": "0" * 8, "status": "machine-translated"}},
            "not in Unicode NFC": {"save": entry("Sa\u0308ve")},
            "spaces at the ends differ": {"save": entry("Speichern ")},
        }
        for expected, messages in cases.items():
            with self.subTest(expected=expected):
                errors, _ = self.run_check(de=messages)
                self.assertTrue(any(expected in error for error in errors), errors)
        days = LABELS[:-2] + '    short_weekdays: "Mon Tue", "ma di";\n}\n'
        errors, _ = self.run_check(days, de={"short_weekdays": entry("Montag", "Mon Tue")})
        self.assertTrue(any("needs 2 words" in error for error in errors), errors)
        errors, _ = self.run_check(nl={"save": entry("Opslaan")})
        self.assertTrue(any("supported tag" in error for error in errors), errors)


if __name__ == "__main__":
    unittest.main()
