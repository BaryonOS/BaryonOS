# U04 S3: memory and time for the tree of an application

Proposal for the Builder, who decides; nothing here changes the product. It answers condition 1 of the verdict
on [#1309](https://github.com/BaryonOS/BaryonOS/issues/1309#issuecomment-8270174605): a memory plan, and the
means to measure. The measurement has not run yet. The design is section 6 of
[U04-ACCESSIBILITY-BROKER](U04-ACCESSIBILITY-BROKER.md); its last paragraph, which names both conditions, should link here.

## Memory of the compositor

A process image has at most 2,016 pages of 4,096 bytes: `USER_QUOTA` of 2,048 (`crates/kernel-core/src/lib.rs:5`)
without 32 for the stack and the rest (`crates/kernel-core/src/user.rs:123`). Pages of the compositor, from
`readelf -lW` on builds of `5dbd3a81d` with the options of the product (`--auth-principal --sign-in --document-apps`):

| Build | Read-only | Data | Code | Entry, startup | Total | Left |
|---|---|---|---|---|---|---|
| Product | 125 | 1,726 | 142 | 2 | 1,995 | 21 |
| With `--app-trees` | 125 | 1,742 | 144 | 2 | 2,013 | 3 |
| The same, without the built-in Dutch texts (trial) | 112 | 1,742 | 144 | 2 | 2,000 | 16 |

So one buffer of 64 KiB and its code cost 18 pages, and fit, but leave only 3. A second buffer (16 pages) does not fit.
The largest parts of the product build, in bytes:

| Part | Bytes | Source |
|---|---|---|
| Pictures of the windows | 7,000,000 | `BACKING`, `sdk/examples/window-session/src/main.rs:100`; `MAX_PIXELS`, `scene.rs:59` |
| Built-in letters | 211,597 | `DATA` 197,929, `METRICS` 12,852, `CHARS` 816, `ui/graphics/src/text.rs` |
| Icons | 43,737 | `COVERAGE` 33,369, `INDEX` 10,368, `ui/graphics/src/orbital.rs` |
| Dutch texts | 51,648 | `DUTCH_TEXTS` 16,720 and the words, `ui/graphics/src/labels.rs:24`; difference of two builds |
| Input queues | 19,200 | `QUEUES`, `main.rs:134` |
| View for the reader | 16,440 | `VIEWS`, `main.rs:80` |

## Choices

| Choice | Pages | What it costs |
|---|---|---|
| **A. Dutch from the language file** | 13 (built) | Dutch then works as the other 22 languages do. `nl` is already in that file, which the kernel maps read-only for every process that draws text (`window_language.rs`). If the file is refused, Dutch becomes English. |
| B. 16,384 pixels less for pictures: 1,733,616 | 16 | Less room to enlarge windows (0.94%). The host tests of `window-session` pass with it. The source gives 1,616,648 as the need of three apps at 1920 by 1080, scale 2. Three places change together: `MAX_PIXELS`, `SWITCHER_MAX_PIXELS` and NATIVE-WINDOW-SESSION. |
| C. Letters from the language file | about 51 (from the sizes) | The set `latin` is in the file. Without the built-in set a refused file leaves no letters, also on the lock page, so the compositor would have to stop. |
| D. Icons in shared pages | about 10 (from the sizes) | A new kind of part in the file, and the same question as C. |
| E. A limit of 48 or 40 KiB | 4 or 6 | The fullest window in the tests has 499 nodes and 37,969 bytes, so 40 KiB leaves 2,991. A larger tree is refused, and the person hears nothing of that window. |
| F. One buffer for the tree and the view of the shell | 4 | A question of the reader would erase the tree of the application, which then has to come again. |
| G. Free room between the pictures | 16 | It moves and disappears when a window grows. Text and pictures of applications would share memory. |
| H. The broker holds the tree | 16 to 18 | It has 28 pages, so there is room. But unchecked data of an application would reach the process with `ASSIST_READ`, and the compositor could no longer check a tree before it answers. |
| I. A higher limit for every process | any | `USER_QUOTA`, `MAPS` (`kernel/src/m2/m3.rs:654`) and their tests change, and every process may take more memory. |

**Recommendation: one buffer of 64 KiB, as now in the TEST build, and choice A before it.** That gives 2,000 pages
with 16 left, and keeps 64 KiB, 512 nodes and the room for pictures. It also takes the read-only data from 509,046 to
457,398 bytes of the 524,288 that the linker script allows. If A takes too long, B alone gives 1,997 pages with 19
left. C is the next step when the compositor needs more.

**Consequence for security.** A adds no call, right, mapping or reader: the file is part of the kernel image and
already open in this process. One buffer means that a new, unfinished or refused tree erases the last good one (N-A2
changes, as section 6 says). There is then one place with text of applications, and it has to be erased at each loss
of focus and before the lock page. A test of a real lock still has to show that.

## Memory of Sheets

| Use | Bytes |
|---|---|
| Encoded tree, as long as the app lives | 65,536 |
| Nodes while it makes a tree: 512 of 168 bytes | 86,016 |
| Composed texts while it makes a tree | 32,768 |
| Together | 184,320 (180 KiB) |

The 116 KiB named before is only what it needs while it makes a tree; the 64 KiB come on top. The arena has
1,280 KiB, of which at most 1,232 are in use (`sdk/examples/table-editor/src/app.rs`), so 48 are free. Add 184 KiB: 46 pages. Sheets
has 508 pages now, so the limit is far away. The linker script allows data up to `0x40300000`. The TEST build adds 256 KiB (578 pages in
all). Less is possible if no tree is made during an export or a calculation, but that needs a proof in
`tests/document.rs` and saves at most 29 pages.

## Measurement

`tools/run_table_editor.py --measure` types in Sheets, 40 keys for each number, about five a second. In a TEST
build a text that begins with `full` gives each tree the size of the fullest window: 499 nodes and 37,969 bytes.
Run it with and without trees; the difference is the cost.

| Number | How |
|---|---|
| `key_to_tree_at_least_ms`, `_at_most_ms` | From the key until the whole tree is in the compositor, read from the memory of the guest about every millisecond. The true time is between the two. |
| `key_to_answer_ms`, `key_to_picture_ms` | From the key until Sheets has answered it, and until the compositor has accepted every tile of the new picture. Keys often come while a tree is on its way. |
| `processor_ms_per_key`, `processor_percent` | Time that the virtual processor ran, from the scheduler of the host, without the use at rest. Nothing reads the memory of the guest in that part. |
| `first_to_last_piece_ticks` | The count of the compositor itself, to compare. |

- The clock of the guest has ticks of 10 ms, a tenth of the limit of 100 ms, and the serial line is written
  once a tick. That is too coarse for a key that takes a few milliseconds. The times above therefore come from the monotonic clock of the host.
- They include QEMU and the reading of the memory, so they are upper limits and not times of a physical computer. This is not the time
  to the first sound either: there is no reader, speech or braille yet.
- The window on the screen is small. Only the tree has the full size: to find and compose the text of 499 real
  nodes is not in the numbers, and neither is drawing a window of 1920 by 1080.
- Without KVM the numbers say nothing about the limit. The report names the accelerator.

### To run it with KVM on a hosted machine

No workflow has to change. As with `claude/measure-theme-fixed` on 30 December 2026, a branch that is never merged
replaces a script that the job `desktop` of `desktop-nightly.yml` starts with KVM. That job calls
`tools/run_window_flashes.py` three times, so this content gives three pairs of runs:

```python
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
```

Push the branch, run `gh workflow run desktop-nightly.yml --ref <branch>`, and read the lines with `measured` in the
step "Flashes in each theme". Cancel the run after that step; only a run on `main` writes to the nightly issue.

## Not checked

- No run in a virtual machine, so none of the times exists yet.
- The trial image, the recovery image and the desktop to try have other options; their pages were not counted.
- A was built only to count pages: no run, and the tests that compare Dutch and English were not changed.
