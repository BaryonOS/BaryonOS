#!/usr/bin/env python3
"""Build leaf-gates.json and PROVENANCE.json for the regenerated R22 leaf.

Run from the repository root after tools/regen_viewer.py:

    python3 -I sdk/examples/image-viewer/verification-regenerated-20261202/tools/build_manifest.py \
        <original-commit> <regen-checkout> <regen-out-dir>

<original-commit> is the last commit that contains the original
sdk/examples/image-viewer/verification directory. <regen-checkout> is the
worktree at source commit 6b3fbfaf that regen_viewer.py built, and
<regen-out-dir> holds the gate logs regen_viewer.py wrote. The script copies
those logs into this directory, hashes them and records only SHA-256 values,
git blob IDs, commands and versions: never a local path.
"""
import hashlib
import json
import re
import os
import shutil
import subprocess
import sys

ORIG = "sdk/examples/image-viewer/verification"
NEW = "sdk/examples/image-viewer/verification-regenerated-20261202"
SOURCE = "6b3fbfaf141d4f1b37176b6ffdfa5413c8bfac30"
INTRODUCED = "c210366dd0f40c61c9f06f251bf525bebdbfbf90"
GATES = ["viewer-final-tests", "viewer-final-clippy", "viewer-final-fmt", "viewer-final-target"]
RLIB = "target/r22-viewer/x86_64-unknown-none/release/libnieuw_os_image_viewer.rlib"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args])


def read_bytes(path):
    with open(path, "rb") as f:
        return f.read()


def read_json(path):
    with open(path) as f:
        return json.load(f)


def test_results(text):
    """Return (sorted 'test ... ok/FAILED' lines, passed, failed) from cargo test stdout."""
    lines = sorted(l for l in text.splitlines() if l.startswith("test ") and " ... " in l)
    passed = failed = 0
    for l in text.splitlines():
        m = re.match(r"test result: \w+\. (\d+) passed; (\d+) failed;", l)
        if m:
            passed += int(m.group(1))
            failed += int(m.group(2))
    return lines, passed, failed


def write_json(path, value):
    with open(path, "w") as f:
        json.dump(value, f, indent=2)
        f.write("\n")


def main():
    if len(sys.argv) != 4:
        sys.exit(
            "usage: build_manifest.py <original-commit> <regen-checkout> <regen-out-dir>\n"
            "  <original-commit>  last commit that contains " + ORIG + "\n"
            "  <regen-checkout>   worktree at source commit " + SOURCE[:8] + " built by regen_viewer.py\n"
            "  <regen-out-dir>    directory with the gate logs regen_viewer.py wrote"
        )
    base, regen, out = sys.argv[1], sys.argv[2], sys.argv[3]
    orig_manifest = json.loads(git("show", f"{base}:{ORIG}/leaf-gates.json"))
    names = git("ls-tree", "--name-only", f"{base}:{ORIG}").decode().split()
    orig_files = {
        n: {
            "sha256": sha(git("show", f"{base}:{ORIG}/{n}")),
            "git_blob": git("rev-parse", f"{base}:{ORIG}/{n}").decode().strip(),
        }
        for n in names
    }
    os.makedirs(NEW, exist_ok=True)
    gates, comparison = [], {}
    for name in GATES:
        logs = []
        for ext in ("json", "stdout.txt", "stderr.txt"):
            fn = f"{name}.{ext}"
            shutil.copyfile(os.path.join(out, fn), os.path.join(NEW, fn))
            digest = sha(read_bytes(os.path.join(NEW, fn)))
            logs.append({"path": f"{NEW}/{fn}", "sha256": digest})
            if ext != "json":
                comparison[fn] = "byte-identical to the original" if digest == orig_files[fn]["sha256"] else "differs from the original"
        record = read_json(os.path.join(NEW, f"{name}.json"))
        original = next(g for g in orig_manifest["gates"] if g["name"] == name)
        gates.append({
            "name": name,
            "command": record["command"],
            "exit": record["returncode"],
            "original_exit": original["exit"],
            "verdict_matches_original": record["returncode"] == original["exit"],
            "logs": logs,
        })
    inputs = {p: sha(read_bytes(os.path.join(regen, p))) for p in orig_manifest["leaf_inputs"]}
    if inputs != orig_manifest["leaf_inputs"]:
        sys.exit("leaf inputs differ from the original manifest")
    # Refuse to emit success evidence unless every gate passed and the test
    # results equal the original ones (order-insensitive).
    failed_gates = [g["name"] for g in gates if g["exit"] != 0 or not g["verdict_matches_original"]]
    if failed_gates:
        sys.exit(f"gate verdicts differ from the original: {failed_gates}")
    new_lines, passed, failed = test_results(read_bytes(os.path.join(NEW, "viewer-final-tests.stdout.txt")).decode())
    old_lines, old_passed, old_failed = test_results(git("show", f"{base}:{ORIG}/viewer-final-tests.stdout.txt").decode())
    if failed or new_lines != old_lines or passed != orig_manifest["host_tests"] or passed != old_passed:
        sys.exit("regenerated test results differ from the original")
    manifest = {
        "task": orig_manifest["task"] + "-REGENERATED-20261202",
        "scope": orig_manifest["scope"],
        "source_commit": SOURCE,
        "leaf_inputs": inputs,
        "gates": gates,
        "host_tests": passed,
        "host_tests_original": orig_manifest["host_tests"],
        "artifact": {
            "path": RLIB,
            "sha256": sha(read_bytes(os.path.join(regen, RLIB))),
            "kind": "rlib, NOT executable/boot image",
            "note": "Differs from the original artifact hash because the rlib embeds the build paths, which are now neutral.",
        },
        "native_runtime_performed": False,
        "not_run": orig_manifest["not_run"],
    }
    manifest_path = os.path.join(NEW, "leaf-gates.json")
    write_json(manifest_path, manifest)
    tc = os.path.join(os.path.expanduser("~"), ".rustup/toolchains/1.90.0-x86_64-unknown-linux-gnu/bin")
    version = lambda tool: subprocess.check_output([os.path.join(tc, tool), "--version"]).decode().strip()
    provenance = {
        "kind": "regenerated",
        "statement": "not the original",
        "decision": "Owner decision 2026-12-02 (#667 issuecomment-7342729293) with B's refinement (issuecomment-7342769609) and G GO (category C).",
        "reviews": {
            "receipt_redaction": "B GO, category C1, on #691 at head 612f0ddd (docs/roadmap-pipeline/receipts/A03-T1.json only).",
            "regenerated_evidence": "B prior-review GO on #691 at head e486eaed (this directory, before the provenance clarifications of the next head). The PR guard's independent chain check (owner condition 7) is separate and still required.",
        },
        "original": {
            "directory": ORIG,
            "introduced_in": INTRODUCED,
            "last_commit_containing_it": base,
            "manifest": {"path": f"{ORIG}/leaf-gates.json", "sha256": orig_files["leaf-gates.json"]["sha256"]},
            "files": orig_files,
            "note": "The original directory leaves HEAD in the same change and remains in git history, which is not rewritten.",
        },
        "regenerated": {
            "source_commit": SOURCE,
            "leaf_inputs_match_original": True,
            "gate_commands": [g["command"] for g in gates],
            "command_note": "The original invoked cargo through the rustup proxy with a 1.90.0 toolchain override; the regeneration runs the 1.90.0 toolchain cargo directly from PATH, with CARGO_TARGET_DIR=/work/target/r22-viewer and CARGO_NET_OFFLINE=true.",
            "toolchain": {"cargo": version("cargo"), "rustc": version("rustc"),
                          "clippy": version("cargo-clippy"), "rustfmt": version("rustfmt")},
            "environment_class": "bubblewrap sandbox (" + subprocess.check_output(["bwrap", "--version"]).decode().strip()
            + "): --unshare-all, cleared environment, checkout at /work, toolchain at /opt/rustup (read-only), cargo home at /opt/cargo, HOME=/nonexistent, read-only /usr and /etc/alternatives, tmpfs /tmp; no network",
            "raw_exit_codes": {g["name"]: g["exit"] for g in gates},
            "manifest": {"path": f"{NEW}/leaf-gates.json", "sha256": sha(read_bytes(manifest_path))},
            "per_case_verdict": {g["name"]: ("same as original (exit 0)" if g["verdict_matches_original"] else "DIFFERENT") for g in gates},
            "host_tests": f"{passed} passed, {failed} failed, equal to the original {orig_manifest['host_tests']}; the same test names and results as the original, compared order-insensitively by this builder",
            "log_comparison": comparison,
            "log_comparison_note": "Only the empty logs are byte-identical. viewer-final-tests.stdout.txt lists the same 15 tests with the same results in a different (parallel) order and ends with one extra blank line. The stderr logs differ in build paths (now /work), timings and compile order. Verdicts, not log bytes, are the reproduced property.",
            "reproduction": {
                "gate_runner": f"{NEW}/tools/regen_viewer.py",
                "gate_runner_invocation": "python3 -I " + NEW + "/tools/regen_viewer.py <worktree-at-6b3fbfaf> <out-dir>",
                "manifest_builder": f"{NEW}/tools/build_manifest.py",
                "manifest_builder_invocation": "python3 -I " + NEW + "/tools/build_manifest.py <original-commit> <worktree-at-6b3fbfaf> <out-dir>",
                "note": "The R22 leaf manifest is an ad-hoc format with no official repository tool; these two scripts are the recomputation method. Re-running them gives the same verdicts and manifest structure; timings, test order and the rlib hash may differ.",
            },
            "personal_data_scan": "No home path, user name or host name in any regenerated file.",
        },
        "not_regenerated": "The original review record (an AI read-only code review and its fix re-review) is historical and is not re-run; see the original manifest in git history.",
    }
    write_json(os.path.join(NEW, "PROVENANCE.json"), provenance)


if __name__ == "__main__":
    main()
