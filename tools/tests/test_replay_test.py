import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import replay_test as r  # noqa: E402


class Replay(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.root = pathlib.Path(self.dir.name)
        self.git("init", "-q")
        (self.root / ".lesson-check").touch()

    def git(self, *args):
        ident = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"]
        return subprocess.run(["git", "-C", self.dir.name, *ident, *args], check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, **files):
        for name, text in files.items():
            path = self.root / "tools" / "tests" / f"{name}.py" if name.startswith("test_") else self.root / "tools" / f"{name}.py"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.git("add", "tools")
        self.git("commit", "-qm", "x")
        return self.git("rev-parse", "HEAD")

    def replay(self, test, before, after="VALUE = 2\n", name="test_value"):
        self.commit(mod=before)
        merge = self.commit(mod=after, test_mod="import unittest\nfrom tools import mod\nclass T(unittest.TestCase):\n    def test_value(self):\n" + test)
        return r.main(self.dir.name, merge, "tools/tests/test_mod.py", name)["outcome"]

    def test_only_an_assertion_that_the_change_repairs_is_red_green(self):
        self.assertEqual(self.replay("        self.assertEqual(mod.VALUE, 2)\n", "VALUE = 1\n"), "red-green")

    def test_a_test_that_always_passed_shows_nothing(self):
        self.assertEqual(self.replay("        self.assertTrue(mod.VALUE)\n", "VALUE = 1\n"), "not-red")

    def test_a_missing_interface_is_not_a_failure(self):
        self.assertEqual(self.replay("        self.assertEqual(mod.VALUE, 2)\n", "OTHER = 1\n"), "unbuildable")

    def test_a_skipped_test_did_not_run(self):
        self.assertEqual(self.replay("        self.skipTest('x')\n", "VALUE = 1\n"), "not-green")

    def test_a_failing_change_and_an_unknown_name(self):
        self.assertEqual(self.replay("        self.assertEqual(mod.VALUE, 3)\n", "VALUE = 1\n"), "not-green")
        self.assertEqual(self.replay("        pass\n", "VALUE = 0\n", name="test_other"), "absent")

    def test_a_part_of_a_name_is_not_the_test(self):
        body = "        self.check_value()\n    def check_value(self):\n        self.assertEqual(mod.VALUE, 2)\n    def test_check_value_other(self):\n        self.assertEqual(mod.VALUE, 2)\n"
        self.assertEqual(self.replay(body, "VALUE = 1\n", name="check_value"), "not-green")
        self.assertEqual(self.replay(body, "VALUE = 1\n"), "red-green")

    def test_several_failed_subtests_are_one_failed_test(self):
        body = "        for i in range(3):\n            with self.subTest(i=i):\n                self.assertEqual(mod.VALUE, 2)\n"
        self.assertEqual(self.replay(body, "VALUE = 1\n"), "red-green")

    @unittest.skipUnless(shutil.which("cargo"), "no cargo")
    def test_rust_counts_an_assertion_and_not_a_missing_fixture(self):
        def change(value, **files):
            files = {"Cargo.toml": '[package]\nname = "x"\nversion = "0.0.0"\nedition = "2024"\n[workspace]\n',
                     "Cargo.lock": 'version = 4\n\n[[package]]\nname = "x"\nversion = "0.0.0"\n',
                     "src/lib.rs": f"pub const VALUE: u8 = {value};\n#[test]\nfn value_in_the_crate() {{}}\n",
                     **{name.replace("__", "/", 1).replace("__", "."): text for name, text in files.items()}}
            for name, text in files.items():
                path = self.root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text)
            self.git("add", "Cargo.toml", "Cargo.lock", "src", *(["tests"] if (self.root / "tests").exists() else []))
            self.git("commit", "-qm", "x")
            return self.git("rev-parse", "HEAD")

        change(1)
        merge = change(2, tests__t__rs='#[test]\nfn asserts() { assert_eq!(x::VALUE, 2); }\n#[test]\nfn reads() { std::fs::read("tests/f.txt").unwrap(); }\n'
                       "fn value_in_the() -> u8 { x::VALUE }\n#[test]\nfn value_in_the_test() { assert_eq!(value_in_the(), 2); }\n", tests__f__txt="x")
        for name, want in (("asserts", "red-green"), ("reads", "unbuildable"), ("value_in_the", "not-green")):
            self.git("checkout", "-q", "-f", merge)  # a replay ends on the parent
            with self.subTest(name=name):
                self.assertEqual(r.main(self.dir.name, merge, "tests/t.rs", name)["outcome"], want)

    def test_refuses_a_checkout_that_is_not_disposable(self):
        (self.root / ".lesson-check").unlink()
        with self.assertRaises(SystemExit):
            r.main(self.dir.name, "a" * 40, "tools/tests/test_mod.py", "test_value")

    def test_refuses_a_commit_outside_the_branch_and_odd_input(self):
        base = self.commit(mod="VALUE = 1\n")
        side = self.commit(mod="VALUE = 2\n")
        self.git("checkout", "-q", "--detach", base)
        for args in ((side, "tools/tests/test_mod.py", "test_value"), (base, "../test_mod.py", "test_value"),
                     (base, "tools/tests/test_mod.py", "test_value; id"), (base[:9], "tools/tests/test_mod.py", "test_value")):
            with self.subTest(args=args), self.assertRaises(SystemExit):
                r.main(self.dir.name, *args)

    def test_rust_output(self):
        line = "test result: {}. {} passed; {} failed; {} ignored; 0 measured; 9 filtered out\n"
        good, bad = "test tests::value ... ok\n" + line.format("ok", 1, 0, 0), "test tests::value ... FAILED\n" + line.format("FAILED", 0, 1, 0)
        panic = "thread 'tests::value' (7) panicked at src/a.rs:1:2:\n"
        for want, code, text, *module in (
            ("pass", 0, good + line.format("ok", 0, 0, 0)), ("pass", 0, good, "tests"), ("unbuildable", 0, good, "other"),
            ("unbuildable", 0, good.replace("::value", "::value_other")),
            ("fail", 101, bad + panic + "assertion `left == right` failed\n"),
            ("fail", 101, bad.replace(" ...", " - should panic ...") + "note: test did not panic as expected at src/a.rs:1:2\n"),
            ("unbuildable", 101, bad + panic + "called `Result::unwrap()` on an `Err` value: assertion file missing\n"),
            ("unbuildable", 101, "error[E0425]: cannot find function\n"),
            ("unbuildable", 0, "test tests::value ... ignored\n" + line.format("ok", 0, 0, 1)),
        ):
            with self.subTest(text=text, module=module):
                self.assertEqual(r.classify_rust(code, text, "value", *module), want)


if __name__ == "__main__":
    unittest.main()
