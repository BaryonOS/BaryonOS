"""Replay one named test before and after a merged change, in a disposable clone.

A statement such as "this test failed before the change" can be checked by running it.
The result states only what was observed. It proves no wider statement and approves nothing.

  replay_test.py CLONE MERGE_SHA TEST_FILE TEST_NAME

Prints one JSON line and exits with 0 only for red-green. outcome:
  red-green   the test ran and failed on the parent, and passed on the change
  not-red     it passes on the parent as well, so it does not show the change
  unbuildable on the parent it cannot run, or stops on something other than an assertion
              (missing interface or fixture), or it was not the only test that ran
  not-green   it does not pass on the change
  absent      the change has no such test, or no separate test file to carry back
"""

import json
import os
import pathlib
import re
import subprocess
import sys

TOOLCHAIN = "+1.100.0"
LIMIT = 1200  # seconds per run; the workflow allows both runs and the setup
SHA = re.compile(r"[0-9a-f]{40}")
FILE = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*(/[A-Za-z0-9_-][A-Za-z0-9_.-]*)+\.(py|rs)")
NAME = re.compile(r"[a-z_][a-z0-9_]{3,120}")


def classify_python(code, text):
    ran = re.search(r"^Ran ([0-9]+) tests? in", text, re.M)
    if not ran or int(ran[1]) != 1 or "skipped=" in text:
        return "unbuildable"
    if code == 0:
        return "pass"
    # Only a failed assertion counts: an ERROR is a missing name or file as often as a defect.
    # One test can have several failures, one for each subTest.
    return "fail" if re.search(r"^FAILED \(failures=[0-9]+\)$", text, re.M) else "unbuildable"


def classify_rust(code, text, name, module=""):
    done = re.findall(r"^test result: \w+\. ([0-9]+) passed; ([0-9]+) failed; ([0-9]+) ignored", text, re.M)
    passed, failed, ignored = (sum(int(row[i]) for row in done) for i in range(3))
    # cargo selects by part of a name, so the output must say that this test ran.
    ran = [path.split("::") for path in re.findall(r"^test (\S+)(?: - should panic)? \.\.\. ", text, re.M)]
    if passed + failed != 1 or ignored or len(ran) != 1 or ran[0][-1] != name or module and module not in ran[0][:-1]:
        return "unbuildable"
    if failed:
        # Any panic fails a Rust test, also a missing fixture. An assert! with its own message is missed.
        shown = re.search(r"panicked at [^\n]*:\nassertion |^note: test did not panic as expected", text, re.M)
        return "fail" if shown else "unbuildable"
    return "pass" if code == 0 else "unbuildable"


def outcome(before, after):
    if after != "pass":
        return "not-green"
    return {"fail": "red-green", "pass": "not-red"}.get(before, "unbuildable")


def main(clone, merge, file, name):
    clone = pathlib.Path(clone).resolve()
    if not (SHA.fullmatch(merge) and FILE.fullmatch(file) and ".." not in file and NAME.fullmatch(name)):
        raise SystemExit("invalid argument")
    if not (clone / ".lesson-check").exists():  # checkout -f below discards changes
        raise SystemExit("not a disposable clone: it has no .lesson-check file")

    def git(*args, **kw):
        return subprocess.run(["git", "-C", str(clone), *args], capture_output=True, text=True, **kw)

    if git("merge-base", "--is-ancestor", merge, "HEAD").returncode:  # the clone starts at main
        raise SystemExit("not a commit on this branch")
    result = {"merge": merge, "file": file, "test": name}
    source = git("show", f"{merge}:{file}").stdout
    rust = file.endswith(".rs")
    defines = re.search(rf"^[ \t]*(?:async )?{'fn' if rust else 'def'} {name}\(", source, re.M)
    separate = "tests" in pathlib.PurePath(file).with_suffix("").parts or pathlib.PurePath(file).name.startswith("test_")
    if not defines or not separate:
        return {**result, "outcome": "absent"}

    env = {k: os.environ[k] for k in ("PATH", "HOME", "LANG", "RUSTUP_HOME", "CARGO_HOME") if k in os.environ}
    env |= {"CARGO_TARGET_DIR": str(clone / "target"), "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONPATH": os.pathsep.join(map(str, (clone, (clone / file).parent, clone / "tools")))}  # tests import siblings by bare name

    def run(commit):
        git("checkout", "-q", "-f", "--detach", commit, check=True)
        git("checkout", merge, "--", file, check=True)
        if rust:
            root = (clone / file).parent
            while not (root / "Cargo.toml").exists():
                root = root.parent
            path = pathlib.PurePath((clone / file).relative_to(root))
            target = path.parts[0] == "tests" and len(path.parts) == 2  # else a module inside the crate
            module = "" if target else path.parent.name if path.stem == "mod" else path.stem
            command = ["cargo", TOOLCHAIN, "test", "--locked", "--manifest-path", str(root / "Cargo.toml"),
                       *(["--test", path.stem] if target else []), name]
        else:
            command = [sys.executable, "-B", "-m", "unittest", file[:-3].replace("/", "."), "-k", f"*.{name}"]  # with a * the whole last part must match
        try:
            done = subprocess.run(["nice", "-n", "15", *command], cwd=clone, env=env, capture_output=True, text=True, timeout=LIMIT)
        except subprocess.TimeoutExpired:
            return "unbuildable", "timeout"
        text = done.stdout + done.stderr
        state = classify_rust(done.returncode, text, name, module) if rust else classify_python(done.returncode, text)
        lines = [line for line in text.splitlines() if re.search(r"^error|Error:|panicked at|assert|^FAILED|^test result: FAILED", line)]
        return state, (lines or text.splitlines()[-1:] or [""])[0][:200]

    after, detail = run(merge)
    before = ""
    if after == "pass":
        before, detail = run(f"{merge}^")
    return {**result, "outcome": outcome(before, after), "before": before, "after": after, "detail": detail}


if __name__ == "__main__":
    if len(sys.argv) != 5:
        raise SystemExit(__doc__)
    report = main(*sys.argv[1:])
    print(json.dumps(report))
    sys.exit(report["outcome"] != "red-green")
