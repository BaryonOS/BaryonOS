import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_product_name as check

OLD = "Nieuw" + " OS"  # In two parts: check_orbital_integrity.py counts the written name in this file too.

class ProductName(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.git("init", "-q")
        self.write("sdk/a.rs", f"use nieuw_os_sdk::x; // {OLD}\n")
        self.write("tools/b.py", "os.environ['NOS_BUILD_DIR']\n")
        self.base = self.commit()

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args], cwd=self.root,
                              check=True, capture_output=True, text=True).stdout.strip()

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-qm", "x", "--no-verify")
        return self.git("rev-parse", "HEAD")

    def found(self, base=None):
        return check.findings(check.names(base or self.base, self.root), check.names(self.commit(), self.root))

    def test_existing_names_may_be_used_and_moved(self):
        self.write("sdk/c.rs", "use nieuw_os_sdk::y;\n")
        self.write("sdk/a.rs", "use nieuw_os_sdk::x;\n")
        self.write("docs/d.md", f"{OLD}, NOS_BUILD_DIR\n")
        self.assertEqual(self.found(), [])

    def test_new_names_are_refused(self):
        self.write("sdk/c.rs", "use nieuw_os_other::y;\nenv!(\"NOS_NEW\");\nconst X: &str = \"NieuwOsThing\";\n")
        self.assertEqual([line.rsplit(" ", 1)[1] for line in self.found()], ["NOS_NEW", "NieuwOsThing", "nieuw_os_other"])

    def test_the_first_rust_use_of_an_existing_package_is_accepted(self):
        self.write("sdk/Cargo.toml", 'name = "nieuw-os-probe"\n')
        base = self.commit()
        self.write("sdk/c.rs", "use nieuw_os_probe::y;\n")
        self.assertEqual(self.found(base), [])

    def test_a_composed_program_name_is_accepted_until_the_rename(self):
        self.write("kernel/k.rs", 'include_bytes!(env!("NOS_CLOCK_ELF"))')
        self.assertEqual(len(self.found()), 1)
        self.write("tools/b.py", "NOS_BUILD_DIR NOS_FILES_ELF\n")
        self.write("kernel/k.rs", "")
        base = self.commit()
        self.write("kernel/k.rs", 'include_bytes!(env!("NOS_CLOCK_ELF"))')
        self.assertEqual(self.found(base), [])

    def test_one_more_written_name_is_refused(self):
        self.write("docs/d.md", f"{OLD}\n")
        self.assertEqual(self.found(), [f"docs/d.md: the product is called Baryon OS, not {OLD}"])

    def test_records_and_the_former_repository_are_kept(self):
        self.write("docs/history/e.md", f"{OLD}, nieuw-os-old\n")
        self.write("docs/f.md", "https://github.com/simonvanieperen/nieuw-os\n")
        self.assertEqual(self.found(), [])

    def test_after_the_rename_every_use_is_refused(self):
        self.write("sdk/a.rs", "use baryon_os_sdk::x;\n")
        self.write("tools/b.py", "\n")
        renamed = self.commit()
        self.write("sdk/c.rs", "use nieuw_os_sdk::y;\n")
        self.assertEqual(len(self.found(renamed)), 1)


if __name__ == "__main__":
    unittest.main()
