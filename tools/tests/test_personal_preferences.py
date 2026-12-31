"""Execute the actual PPR kernel module with the real capability Engine.

Only process pages, scheduler state and the authenticated-screen predicate are
host stubs. No kernel admission/channel/revocation implementation is copied.
Native scheduling, page mappings and the full AUTH handshake remain separate.
"""
from pathlib import Path
import hashlib
import json
import os
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[2]


class PersonalPreferencesKernel(unittest.TestCase):
    def test_actual_module_and_real_engine(self):
        folder = Path(os.environ.get("NOS_BUILD_DIR", ROOT / "build")) / "preferences/kernel/host-tests"
        folder.mkdir(parents=True, exist_ok=True)
        target = folder / "target"
        env = dict(os.environ, RUST_MIN_STACK="16777216", CARGO_PROFILE_DEV_PANIC="unwind")

        def run(name, command):
            result = subprocess.run(command, cwd=ROOT, env=env, capture_output=True,
                                    text=True, timeout=600)
            (folder / name).write_text(result.stdout + result.stderr)
            self.assertEqual(result.returncode, 0, f"exit {result.returncode}: {folder / name}")
            return result.stdout

        raw = run("engine-build.log", ["cargo", "+1.101.0", "build", "--locked", "-p",
                  "capability-core", "--target-dir", str(target), "--message-format=json"])
        library = None
        for line in raw.splitlines():
            data = json.loads(line)
            if data.get("reason") == "compiler-artifact" and data["target"]["name"] == "capability_core":
                library = next((name for name in data["filenames"] if name.endswith(".rlib")), library)
        self.assertIsNotNone(library)
        module = ROOT / "kernel/src/m2/m3/window_preferences.rs"
        source = module.read_text()
        template = (ROOT / "tools/tests/personal_preferences.rs").read_text()
        self.assertEqual(template.count("// ACTUAL_KERNEL_MODULE"), 1)
        generated = folder / "personal_preferences.rs"
        generated.write_text(template.replace("// ACTUAL_KERNEL_MODULE", source))
        (folder / "source.json").write_text(json.dumps({
            "path": str(module.relative_to(ROOT)),
            "sha256": hashlib.sha256(source.encode()).hexdigest(),
        }, indent=2) + "\n")
        binary = folder / "personal_preferences"
        run("rustc.log", ["rustc", "+1.101.0", "--edition=2021", "--test", str(generated),
                         "--extern", "capability_core=" + library,
                         "-L", "dependency=" + str(Path(library).parent), "-o", str(binary)])
        run("execution.log", [str(binary), "--test-threads=1"])


if __name__ == "__main__":
    unittest.main()
