#!/usr/bin/env python3
"""Copy compact, hash-bound M6e gate evidence (no disk images) into docs/verification."""
from __future__ import annotations
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
from common import BUILD, ROOT, sha256
from evidence_paths import capture_source, report as scrub_report, scrub_tree


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--destination", type=Path, default=ROOT / "docs/verification/m6e")
    args = parser.parse_args()
    destination = args.destination.resolve()
    destination.relative_to((ROOT / "docs/verification").resolve())
    if destination.exists():
        raise FileExistsError(f"{destination} exists; use a new destination")
    summary_path = capture_source(BUILD / "volume-gate.json", BUILD)
    summary = json.loads(summary_path.read_text())
    if summary.get("status") != "completed" or summary.get("passed") is not True:
        raise ValueError("only a completed, passing M6e gate can be captured")
    with tempfile.TemporaryDirectory(prefix="capture-", dir=BUILD) as temporary:
        staged = Path(temporary)
        _stage(staged, summary_path, summary)
        shutil.copytree(staged, destination)
    print(f"captured {len(summary['stages'])} stages into {destination}")
    return 0


def _stage(destination: Path, summary_path: Path, summary: dict) -> None:
    shutil.copy2(summary_path, destination / "volume-gate.json")
    sums = []
    for index, stage in enumerate(summary["stages"]):
        run = Path(stage["run_directory"])
        report = json.loads(capture_source(run / "result.json", BUILD / "run").read_text())
        if report.get("passed") is not True or report["source_sha256"] != summary["source_sha256"]:
            raise ValueError(f"stage {index} is not a passing run of the frozen source")
        if sha256(capture_source(run / "volume.after.img", BUILD / "run")) != report["after_sha256"]:
            raise ValueError(f"stage {index} image hash no longer matches its report")
        target = destination / f"{index}-{stage['case']}"
        if target.parent != destination or "\\" in target.name:
            raise ValueError("invalid stage name")
        target.mkdir()
        for name in ("result.json", "serial.txt", "stderr.txt"):
            shutil.copy2(capture_source(run / name, BUILD / "run"), target / name)
    # Publish without host paths (#713); the raw run directories stay local.
    print(scrub_report(scrub_tree(destination)))
    for path in sorted(destination.rglob("*")):
        if path.is_file():
            sums.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.relative_to(destination).as_posix()}")
    (destination / "SHA256SUMS").write_text("\n".join(sums) + "\n", encoding="utf-8")


if __name__ == "__main__":
    raise SystemExit(main())
