"""Synthetic host measurement rows only. These tests run no benchmarks."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from experiments.byuf import aggregate


def sample(suite):
    rows = []
    for op, forms in aggregate.SUITES[suite].items():
        for form in forms:
            if op in aggregate.BYTE_OPERATIONS:
                rows.append(f"{op},{form},0,,123")
            else:
                for i in range(1, 16):
                    rows.append(f"{op},{form},{i},{16 - i},")
    return ("\n".join(rows) + "\n").encode()


class AggregateTests(unittest.TestCase):
    def test_units_rank_and_missing_combinations(self):
        for suite, timings, sizes in [("everyday", 38, 9), ("recovery", 10, 0)]:
            data = aggregate.aggregate(sample(suite), suite)
            self.assertEqual(len(data["timings_ns"]), timings)
            self.assertEqual(len(data["byte_measures"]), sizes)
            for item in data["byte_measures"]:
                self.assertEqual(item["bytes"], 123)
            for item in data["timings_ns"]:
                self.assertEqual([item[k] for k in ("n", "min", "median", "p95", "max")],
                                 [15, 1, 8, 15, 15])
            self.assertIn("plain", data["unmeasured"]["open" if sizes else "recover: read only"])

    def test_reject_partial_extra_mixed_or_malformed_rows(self):
        raw = sample("everyday")
        rows = raw.splitlines(keepends=True)
        for label, broken in {
            "missing trial": b"".join(rows[1:]),
            "missing group": b"".join(rows[15:]),
            "duplicate trial": rows[0] + raw,
            "wrong order": rows[1] + rows[0] + b"".join(rows[2:]),
            "extra trial": raw + b"open,byuf,16,1,\n",
            "different suite": raw + sample("recovery"),
            "duplicate size": raw + rows[-1],
            "missing bytes": b"".join(rows[:-1]),
            "invalid units": raw.replace(b",0,,123", b",0,123,"),
            "zero time": raw.replace(b",1,15,", b",1,0,"),
            "unknown form": raw.replace(b"open,byuf,", b"open,folder,"),
        }.items():
            with self.subTest(label=label), self.assertRaises(ValueError):
                aggregate.aggregate(broken, "everyday")

    def test_cli_binds_to_hash_without_disclosing_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "private.csv"
            raw = sample("recovery")
            path.write_bytes(raw)
            argv = ["recovery", "small", "warm", "a" * 40, hashlib.sha256(raw).hexdigest(), str(path)]
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                aggregate.main(argv)
            self.assertNotIn(str(path), out.getvalue())
            self.assertEqual(json.loads(out.getvalue())["csv_sha256"], argv[4])
            path.write_bytes(raw.replace(b",1,15,", b",1,99,"))
            err = io.StringIO()
            with contextlib.redirect_stderr(err), self.assertRaises(SystemExit) as failure:
                aggregate.main(argv)
            self.assertEqual(failure.exception.code, 2)
            self.assertIn("hash mismatch", err.getvalue())
            self.assertNotIn(str(path), err.getvalue())

    @unittest.skipUnless(sys.platform.startswith("linux") and shutil.which("bash"), "Linux host runner")
    def test_only_publish_csv_after_successful_verification(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "work").mkdir()
            (root / "results").mkdir()
            runner = root / "measure.sh"
            source = Path(aggregate.__file__).with_name("measure.sh")
            runner.write_text(source.read_text().replace("/dev/shm", "work"))
            result = root / "results/recovery-small.csv"
            result.write_bytes(b"prior verified data")
            program = root / "work/compare"
            for code in (17, 0):
                rows = sample("recovery")
                program.write_bytes(b"#!/bin/bash\ncat <<'CSV'\n" + rows + b"CSV\nexit %d\n" % code)
                program.chmod(0o700)
                check = subprocess.run(["bash", runner, "recovery-small"], capture_output=True)
                self.assertEqual(check.returncode, code)
                self.assertEqual(result.read_bytes(), b"prior verified data" if code else rows)
                self.assertEqual(list((root / "work").iterdir()), [program])
                self.assertEqual(list((root / "results").iterdir()), [result])
