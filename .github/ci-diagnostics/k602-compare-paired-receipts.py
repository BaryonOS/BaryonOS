"""Validate paired H1 diagnostic receipts and summarize timings for review."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import re

SOURCES = {
    "A": "e265fc6f2e204f5da1ebf4049fca0dabdd6395f6",
    "B": "2448b2afc46ec668f13bb98103b46583a9913c54",
}
PHASE_COUNTS = {"native-scale2": 66, "switcher-scale2": 18}
DIGEST = re.compile(r"^[0-9a-f]{64}\s{2}\S.*$", re.MULTILINE)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def duration(value):
    require(isinstance(value, (float, int)) and math.isfinite(value) and value >= 0,
            f"invalid duration: {value!r}")
    return value


def read_arm(root, arm, leg, host):
    folder = root / arm
    report = json.loads((folder / "report.json").read_text())
    require(report["source_commit"] == SOURCES[arm], f"{folder}: source mismatch")
    require(report["passed"] is True and report["raw_qemu_exit"] == 33, f"{folder}: guest failed")
    require(report["scale"] == 2 and report["kernel_feature"] == "native-window-session-hidpi-probe",
            f"{folder}: wrong scale or feature")
    mode_flag = "native_scale200_gate" if leg == "native-scale2" else "switcher_gate"
    require(report[mode_flag] is True, f"{folder}: wrong gate mode")
    command = report["command"]
    require(command[command.index("-machine") + 1] == "pc-q35-8.2", f"{folder}: wrong machine type")
    require(command[command.index("-accel") + 1] == "tcg,thread=single", f"{folder}: wrong accelerator")
    with (folder / "serial.txt").open("rb") as serial:
        serial_digest = hashlib.file_digest(serial, "sha256").hexdigest()
    require(serial_digest == report["serial_sha256"], f"{folder}: serial digest mismatch")
    if leg == "native-scale2":
        require(len(DIGEST.findall((folder / "volume.sha256").read_text())) == 1,
                f"{folder}: volume digest missing")
    hosted_timings = {}
    if host:
        require(report["qemu_sha256"] == host["pins"][0], f"{folder}: QEMU receipt digest mismatch")
        require((folder / "source.txt").read_text().strip() == SOURCES[arm],
                f"{folder}: source receipt mismatch")
        status = dict(item.split("=", 1) for item in (folder / "status.txt").read_text().split())
        require(all(status[key] == "0" for key in ("build_exit", "gate_exit", "report_exit")),
                f"{folder}: build, gate or report receipt failed")
        require(len(DIGEST.findall((folder / "build.sha256").read_text())) == 2,
                f"{folder}: build digests missing")
        hosted_timings = {
            "build_s": duration(int(status["build_seconds"])),
            "gate_command_s": duration(int(status["gate_seconds"])),
        }
    phases = {name: duration(entry["seconds"]) for name, entry in report["phases"].items()}
    require(len(phases) == PHASE_COUNTS[leg], f"{folder}: unexpected phase count")
    require(list(phases.values()) == sorted(phases.values()), f"{folder}: phase timing order")
    cpu = report["qemu_host_cpu"]
    return {
        "wall_s": duration(report["duration_s"]),
        "qemu_user_s": duration(cpu["user_seconds"]),
        "qemu_system_s": duration(cpu["system_seconds"]),
        **hosted_timings,
        "phases": phases,
    }


def compare(root, leg, order, run, attempt):
    hosted = run is not None
    host = None
    if hosted:
        receipt = (root / "runner.txt").read_text()
        header, = re.findall(r"^order=.*$", receipt, re.MULTILINE)
        metadata = dict(item.split("=", 1) for item in header.split())
        require(
            (metadata["leg"], metadata["order"], metadata["run"], metadata["attempt"])
            == (leg, order, run, attempt) and metadata["image"] and metadata["job"],
            f"{root}: runner metadata mismatch",
        )
        model, = re.findall(r"^Model name:\s*(\S.*)$", receipt, re.MULTILINE)
        pins = [line.split()[0] for line in DIGEST.findall(receipt)]
        require(len(pins) == 5, f"{root}: unexpected runner digest count")
        host = {"cpu_model": model, "image": metadata["image"], "pins": pins}
    control = read_arm(root, "A", leg, host)
    candidate = read_arm(root, "B", leg, host)
    require(tuple(control["phases"]) == tuple(candidate["phases"]), f"{root}: phase names differ")
    require(control["wall_s"] > 0 and candidate["wall_s"] > 0, f"{root}: missing wall time")
    return {
        "leg": leg,
        "order": order,
        "runner": host,
        "control": control,
        "candidate": candidate,
        "wall_ratio": candidate["wall_s"] / control["wall_s"],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", type=Path, help="directory containing the downloaded artifacts")
    parser.add_argument("--run", help="GitHub Actions run ID")
    parser.add_argument("--attempt", help="expected GitHub Actions run attempt")
    parser.add_argument("--local", action="store_true", help="check the two retained local A/B receipts")
    arguments = parser.parse_args()
    if arguments.local and not (arguments.run or arguments.attempt):
        pairs = [
            compare(arguments.path / "native-existing-receipt", "native-scale2", "AB", None, None),
            compare(arguments.path / "local-switcher-ab", "switcher-scale2", "AB", None, None),
        ]
    elif arguments.run and arguments.attempt and not arguments.local:
        pairs = [
            compare(arguments.path / f"k-h1-{leg}-{order}", leg, order,
                    arguments.run, arguments.attempt)
            for leg in PHASE_COUNTS
            for order in ("AB", "BA")
        ]
        require(all(pair["runner"]["pins"] == pairs[0]["runner"]["pins"] for pair in pairs),
                "hosted runner executable or firmware pins differ")
    else:
        parser.error("specify --local or both --run and --attempt")
    print(json.dumps({"kind": "diagnostic only", "pairs": pairs}, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, TypeError, KeyError, ValueError) as error:
        raise SystemExit(f"Receipt verification failed: {error}") from None
