#!/usr/bin/env python3
"""Not for main: the measurement of U04 S3 in the place of the flashes."""
import os
import subprocess
import sys
from pathlib import Path

build = Path(os.environ["NOS_BUILD_DIR"])
code = 0
for trees in ("0", "1"):
    env = {**os.environ, "NOS_BUILD_DIR": str(build / ("trees-" + trees)), "NOS_FORMAT_APP": "table-editor",
           "BARYON_OS_APP_TREES": trees}
    for command in (["tools/build.py", "--kernel-feature", "native-window-session-probe"],
                    ["tools/run_table_editor.py", "--smoke", "--measure", *["--trees"] * int(trees)]):
        code |= subprocess.run([sys.executable, "-B", "-u", *command], env=env).returncode
sys.exit(code != 0)
