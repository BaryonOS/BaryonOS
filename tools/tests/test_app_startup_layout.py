"""The kernel startup page (DATA) and every user linker script must agree.

The kernel writes the startup words of every process at DATA, and every user
image places its startup page there. The text window below it is
DATA - ENTRY (128 KiB since the move to 0x40020000, #1067); its bound must stay
a linker ASSERT. Scripts and runtime constants are discovered by glob, so a new
script or example is covered automatically.
"""
from __future__ import annotations

from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
ENTRY = 0x40000000
PAGE = 0x1000
KERNEL_FILES = ("kernel/src/m2/m3.rs", "kernel/src/m2_legacy/m3.rs")
SCRIPT_GLOBS = ("sdk/examples/*/linker.ld", "userspace/*.ld", "experiments/**/linker.ld")
CONSTANT_GLOBS = ("sdk/examples/*/src/**/*.rs", "userspace/*.rs", "experiments/**/src/**/*.rs")
# Symbols that each user image pins at its startup page.
STARTUP_SYMBOLS = ("app_startup", "probe_data", "ipc_control", "m5_startup", "m6_startup",
                   "artifact_report", "ai_startup", "qsim_startup")
# Startup data bounds that are deliberately larger than one page (offset from DATA).
DATA_BOUND_EXCEPTIONS = {
    "sdk/examples/input-service/linker.ld": 0x8000,
    "sdk/examples/volume-docs/linker.ld": 0x20000,
}

HEX = r"(0x[0-9a-fA-F_]+)"


def number(text: str) -> int:
    return int(text.replace("_", ""), 16)


def kernel_data() -> int:
    values = set()
    for name in KERNEL_FILES:
        found = re.findall(r"^const DATA: u64 = " + HEX + ";", (ROOT / name).read_text(), re.M)
        if len(found) != 1:
            raise AssertionError(f"{name}: expected one DATA constant, found {found}")
        values.add(number(found[0]))
    if len(values) != 1:
        raise AssertionError(f"kernel DATA constants disagree: {sorted(map(hex, values))}")
    return values.pop()


def scripts() -> list[Path]:
    return sorted({path for pattern in SCRIPT_GLOBS for path in ROOT.glob(pattern)})


class AppStartupLayout(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = kernel_data()

    def test_kernel_data_is_the_page_after_a_128_kib_text_window(self):
        self.assertEqual(self.data, 0x40020000)
        self.assertEqual(self.data % PAGE, 0)

    def test_discovery_covers_every_user_linker_script(self):
        # A broken glob must not turn the layout checks into an empty pass.
        self.assertGreaterEqual(len(scripts()), 34)

    def test_every_script_places_its_startup_page_at_kernel_data(self):
        for path in scripts():
            name = path.relative_to(ROOT).as_posix()
            text = path.read_text()
            with self.subTest(script=name):
                self.assertRegex(text, rf"\.\s*=\s*{self.data:#x}\s*;")
                pins = [number(value) for symbol in STARTUP_SYMBOLS
                        for value in re.findall(rf"ASSERT\(\s*{symbol}\s*==\s*" + HEX, text)]
                self.assertTrue(pins, "no startup symbol is pinned")
                self.assertEqual(set(pins), {self.data})
                if "app_startup" in text:
                    self.assertRegex(text, rf"ASSERT\(\s*app_startup\s*==\s*{self.data:#x}\b")

    def test_entry_code_cannot_reach_the_startup_page(self):
        window = self.data - ENTRY
        for path in scripts():
            name = path.relative_to(ROOT).as_posix()
            text = path.read_text()
            with self.subTest(script=name):
                whole = [number(v) for v in re.findall(
                    r"SIZEOF\(\.text\)\s*>\s*0\s*&&\s*SIZEOF\(\.text\)\s*<=\s*" + HEX, text)]
                entry_page = re.search(
                    r"SIZEOF\(\.text\.entry\)\s*<=\s*0x1000\b", text)
                below = [number(v) for v in re.findall(
                    r"ASSERT\(\s*\.\s*<=\s*" + HEX + r"\s*,\s*\"[^\"]*text[^\"]*\"", text)]
                self.assertTrue(whole or entry_page or below, "no text bound below DATA")
                for bound in whole:
                    self.assertEqual(bound, window)
                for bound in below:
                    self.assertEqual(bound, self.data)

    def test_startup_data_bound_is_one_page(self):
        for path in scripts():
            name = path.relative_to(ROOT).as_posix()
            text = path.read_text()
            start = re.search(rf"\.\s*=\s*{self.data:#x}\s*;", text)
            if start is None:
                continue  # reported by the placement test
            following = text[start.end():]
            # The first location assignment after DATA ends the startup region.
            region = re.split(r"\n\s*\.\s*=\s*0x", following, maxsplit=1)[0]
            bounds = [number(v) for v in re.findall(r"ASSERT\(\s*\.\s*<=\s*" + HEX, region)]
            with self.subTest(script=name):
                expected = self.data + DATA_BOUND_EXCEPTIONS.get(name, PAGE)
                for bound in bounds:
                    self.assertEqual(bound, expected)
                fixed_size = re.search(r"SIZEOF\(\.(?:app\.)?startup\)\s*==\s*1024", text)
                if "app_startup" in text and not fixed_size:
                    self.assertEqual(bounds, [expected])

    def test_runtime_startup_constants_match_kernel_data(self):
        seen = 0
        for pattern in CONSTANT_GLOBS:
            for path in sorted(ROOT.glob(pattern)):
                for value in re.findall(r"\bconst (?:STARTUP|DATA): (?:u64|usize) = " + HEX + ";",
                                        path.read_text()):
                    seen += 1
                    with self.subTest(source=path.relative_to(ROOT).as_posix()):
                        self.assertEqual(number(value), self.data)
        self.assertGreater(seen, 0)

    def test_user_image_inspector_requires_the_startup_page(self):
        source = (ROOT / "tools/build_users.py").read_text()
        self.assertIn(f's["address"] == {self.data:#x}', source)


if __name__ == "__main__":
    unittest.main()
