"""The hosted endurance series (ADR-ENDURANCE-SERIES-20261222): order, rights, the disk and the repeat rule."""
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = yaml.load((ROOT / ".github/workflows/endurance-series.yml").read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
JOBS = WORKFLOW["jobs"]


def script(name):
    return next(step["run"] for step in JOBS["endurance-1"]["steps"] if step.get("name") == name)


class EnduranceSeriesTests(unittest.TestCase):
    def execute(self, name, directory, **env):
        path = f"{directory}/bin:{os.environ['PATH']}"
        return subprocess.run(["bash", "-e", "-c", script(name)], cwd=directory, env={"PATH": path, **env},
                              capture_output=True, text=True, check=False)

    def test_ten_runs_in_a_row_by_hand_from_main_with_read_rights(self):
        self.assertEqual(set(WORKFLOW["on"]), {"workflow_dispatch"})
        self.assertEqual(WORKFLOW["concurrency"], {"group": "endurance-series", "cancel-in-progress": "false"})
        self.assertEqual(list(JOBS), [*(f"endurance-{n}" for n in range(1, 11)), "endurance-compare"])
        self.assertEqual(JOBS["endurance-1"]["if"], "github.ref == 'refs/heads/main'")
        for number, (name, job) in enumerate(list(JOBS.items())[:10], 1):
            self.assertEqual(job.get("needs"), f"endurance-{number - 1}" if number > 1 else None)
            self.assertEqual(job["env"], {"RUN": str(number), "PREVIOUS": str(number - 1)})
            self.assertEqual(job["permissions"], {"actions": "read", "contents": "read"})
            self.assertEqual(job["steps"], JOBS["endurance-1"]["steps"], name)
            self.assertLess(int(job["timeout-minutes"]), 360)
        for step in JOBS["endurance-1"]["steps"]:
            self.assertNotIn("${{", step.get("run", ""))
            self.assertNotIn("continue-on-error", step)

    def test_the_last_job_compares_the_reports_of_run_10_and_run_1(self):
        job = JOBS["endurance-compare"]
        self.assertEqual(job["needs"], "endurance-10")
        self.assertNotIn("if", job)
        self.assertEqual(job["permissions"], {"actions": "read", "contents": "read"})
        taken = {step["with"]["path"]: step["with"]["pattern"] for step in job["steps"] if "pattern" in step.get("with", {})}
        self.assertEqual(taken, {"first": "endurance-report-1-attempt-*", "last": "endurance-report-10-attempt-*"})
        self.assertEqual(job["steps"][-1]["run"], "python3 -B -u tools/run_endurance.py --compare first last")

    @unittest.skipUnless(shutil.which("jq"), "needs jq")
    def test_only_a_run_without_any_result_may_be_repeated(self):
        for steps, allowed in (([None], True), ([], True), (["skipped"], True), (["failure"], False),
                               (["success"], False), (["cancelled"], False), (["timed_out"], False),
                               (["failure", "skipped"], False), ([None, "skipped"], True)):
            with self.subTest(steps=steps), tempfile.TemporaryDirectory() as directory:
                jobs = [{"name": "endurance-3", "steps": [{"name": "Endurance run", "conclusion": c}]} for c in steps]
                jobs += [{"name": "endurance-2", "steps": [{"name": "Endurance run", "conclusion": "success"}]}]
                Path(directory, "jobs").write_text(json.dumps({"jobs": jobs}))
                Path(directory, "bin").mkdir()
                fake = Path(directory, "bin/gh")
                fake.write_text('#!/bin/bash\nexec jq -r "${@: -1}" jobs\n')
                fake.chmod(0o755)
                run = self.execute("Refuse to repeat a run that already gave a result", directory, RUN="3",
                                   GITHUB_REPOSITORY="o/r", GITHUB_RUN_ID="1")
                self.assertEqual(run.returncode == 0, allowed, run.stdout + run.stderr)

    @unittest.skipUnless(shutil.which("zstd"), "needs zstd")
    def test_a_run_hands_its_disk_on_and_a_damaged_disk_or_a_failure_stops(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tools").mkdir()
            (root / "image").mkdir()
            (root / "image/image.zip").touch()
            (root / "tools/run_endurance.py").write_text(
                "import argparse, os, pathlib, sys\n"
                "p = argparse.ArgumentParser()\n"
                "for a in ('--zip', '--expected-zip-sha256', '--run', '--disk', '--out'): p.add_argument(a)\n"
                "a = p.parse_args()\n"
                "old = pathlib.Path(a.disk).read_text() if a.disk else ''\n"
                "pathlib.Path(a.out, 'disk.img').write_text(old + a.run)\n"
                "sys.exit(int(os.environ.get('FAIL', 0)))\n")

            def run(number, **env):
                shutil.rmtree(root / "out", ignore_errors=True)
                shutil.rmtree(root / "disk", ignore_errors=True)
                return self.execute("Endurance run", directory, RUN=str(number), IMAGE_SHA256="0", **env).returncode

            self.assertEqual(run(1), 0)
            (root / "disk").rename(root / "previous")
            self.assertEqual(run(2), 0)
            packed = subprocess.run(["zstd", "-dc", root / "disk/disk.img.zst"], capture_output=True, text=True, check=True)
            self.assertEqual(packed.stdout, "12")
            shutil.rmtree(root / "previous")
            (root / "disk").rename(root / "previous")
            with (root / "previous/disk.img.zst").open("ab") as disk:
                disk.write(b"x")
            self.assertNotEqual(run(3), 0)
            self.assertNotEqual(run(1, FAIL="1"), 0)
            self.assertFalse((root / "disk").exists())


if __name__ == "__main__":
    unittest.main()
