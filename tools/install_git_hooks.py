#!/usr/bin/env python3
"""Enable the repository's pre-push privacy hook without disabling hooks a clone already has.

`git config core.hooksPath tools/git-hooks` is the simplest route, but it makes Git ignore every hook in
.git/hooks (for example locally installed post-commit or post-checkout hooks). This script instead writes
a small pre-push wrapper into the shared .git/hooks directory that runs tools/git-hooks/pre-push of the
worktree being pushed from, so existing hooks keep running. It refuses to overwrite a different pre-push.
"""

import subprocess
import sys
from pathlib import Path

MARKER = "# baryonos-privacy-pre-push"
WRAPPER = f"""#!/bin/sh
{MARKER}: installed by tools/install_git_hooks.py
exec "$(git rev-parse --show-toplevel)/tools/git-hooks/pre-push" "$@"
"""


def git(*args: str, cwd: Path) -> str:
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True).stdout.strip()


def main(cwd: Path = Path.cwd()) -> int:
    try:
        hooks_path = git("config", "--get", "core.hooksPath", cwd=cwd)
    except subprocess.CalledProcessError:
        hooks_path = ""
    if hooks_path:
        print(f"core.hooksPath is set to {hooks_path!r}: Git ignores .git/hooks; make sure that directory "
              "runs tools/git-hooks/pre-push", file=sys.stderr)
        return 0 if hooks_path.rstrip("/") == "tools/git-hooks" else 1
    hook = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir", cwd=cwd)) / "hooks" / "pre-push"
    if hook.exists() and MARKER not in hook.read_text(encoding="utf-8", errors="replace"):
        print(f"{hook} already exists and is not this hook; chain tools/git-hooks/pre-push from it by hand",
              file=sys.stderr)
        return 1
    hook.parent.mkdir(parents=True, exist_ok=True)
    hook.write_text(WRAPPER, encoding="utf-8")
    hook.chmod(0o755)
    print(f"installed the pre-push privacy hook in {hook}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
