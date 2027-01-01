# U04 S3: memory and time for the tree of an application

Proposal for the Builder, who decides; nothing here changes the product. It answers condition 1 of the verdict
on [#1309](https://github.com/BaryonOS/BaryonOS/issues/1309#issuecomment-8270174605): a memory plan, and the
measurement of the time. The design is section 6 of
[U04-ACCESSIBILITY-BROKER](U04-ACCESSIBILITY-BROKER.md).

## Memory of the compositor

A process image has at most 2,016 pages of 4,096 bytes: `USER_QUOTA` of 2,048 (`crates/kernel-core/src/lib.rs:5`)
without 32 for the stack and the rest (`crates/kernel-core/src/user.rs:123`). Pages of the compositor, from
`readelf -lW` on builds of `b20b90ef8` with the options of the product (`--auth-principal --sign-in --document-apps`):

| Build | Read-only | Data | Code | Entry, startup | Total | Left |
|---|---|---|---|---|---|---|
| Product | 84 | 1,726 | 148 | 2 | 1,960 | 56 |
| With `--app-trees` | 84 | 1,742 | 151 | 2 | 1,979 | 37 |

So one buffer of 64 KiB and its code cost 19 pages and leave 37. Before #2516 and #2525 that was 3: the
desktop now draws with the letters of the language file. The largest parts of the product build, in bytes:

| Part | Bytes | Source |
|---|---|---|
| Pictures of the windows | 7,000,000 | `BACKING` in `sdk/examples/window-session/src/main.rs`; `MAX_PIXELS` in `scene.rs` |
| Icons | 43,737 | `COVERAGE` 33,369, `INDEX` 10,368, `ui/graphics/src/orbital.rs` |
| Letters for when the file is refused | 34,493 | `DATA`, `ui/graphics/src/emergency.rs` |
| Dutch texts | about 51,600 | `DUTCH_TEXTS` and the words, `ui/graphics/src/labels.rs`; difference of two builds of `5dbd3a81d` |
| Input queues | 19,200 | `QUEUES`, `main.rs` |
| View for the reader | 16,440 | `VIEWS`, `main.rs` |

## Choices

| Choice | Pages | What it costs |
|---|---|---|
| **A. One buffer of 64 KiB, nothing else** | -19 | 37 pages stay free for everything else that the desktop still needs. |
| B. A second buffer | -16 more | The last good tree stays while a new one comes (N-A2), so a reading is never cut short by a new tree. 21 pages stay free. There are then two places with text of applications to erase. |
| C. Dutch from the language file | 13 (built on `5dbd3a81d`) | Dutch then works as the other 22 languages do. If the file is refused, Dutch becomes English. |
| D. 16,384 pixels less for pictures | 16 | Less room to enlarge windows (0.94%). Three places change together: `MAX_PIXELS`, `SWITCHER_MAX_PIXELS` and NATIVE-WINDOW-SESSION. |
| E. A limit of 48 or 40 KiB | 4 or 6 | The fullest window in the tests has 499 nodes and 37,969 bytes, so 40 KiB leaves 2,991. A larger tree is refused, and the person hears nothing of that window. |
| F. One buffer for the tree and the view of the shell | 4 | A question of the reader would erase the tree of the application, which then has to come again. |
| G. Free room between the pictures | 16 | It moves and disappears when a window grows. Text and pictures of applications would share memory. |
| H. The broker holds the tree | 16 to 19 | Unchecked data of an application would reach the process with `ASSIST_READ`, and the compositor could no longer check a tree before it answers. |
| I. A higher limit for every process | any | `USER_QUOTA`, `MAPS` in `kernel/src/m2/m3.rs` and their tests change, and every process may take more memory. |

**Recommendation: A, as now in the TEST build.** It keeps 64 KiB, 512 nodes and the room for pictures, and needs
no saving first. B is only worth 16 pages if readings are often cut short
([U04-S3-CHANGES](U04-S3-CHANGES.md), decision 1). C is the first saving when the desktop needs more room.

**Consequence for security.** A adds no call, right, mapping or reader. One buffer means that a new, unfinished or refused tree erases the last good one (N-A2
changes, as section 6 says). There is then one place with text of applications, and it has to be erased at each loss
of focus and before the lock page. The trial `reader-window` of
`tools/run_window_sign_in.py` shows that for one lock halfway a tree.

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

`tools/run_table_editor.py --measure` types in Sheets, 40 keys for each number. The next key comes 150 to 250 ms after the last one
was answered and drawn, 450 to 550 ms after a tree was whole, and about five times a second for the processor time. In a TEST
build a text that begins with `full` gives each tree the size of the fullest window: 499 nodes and 37,969 bytes.
Run it with and without trees; the difference is the cost.

| Number | How |
|---|---|
| `key_to_tree_at_least_ms`, `_at_most_ms` | From the key until the whole tree is in the compositor, read from the memory of the guest about every millisecond. The true time is between the two. |
| `key_to_answer_ms`, `key_to_picture_ms` | From the key until Sheets has answered it, and until Sheets says that the compositor has every tile of the new picture. Sheets says that after the work of that turn on the tree, so with trees the second time includes some of it. |
| `processor_ms_per_key`, `processor_percent` | Time that the virtual processor ran, from the scheduler of the host, without the use at rest. Nothing reads the memory of the guest in that part. |
| `first_to_last_piece_ticks` | The count of the compositor itself, to compare. |

- The clock of the guest has ticks of 10 ms, a tenth of the limit of 100 ms, and the serial line is written
  once a tick. That is too coarse for a key that takes a few milliseconds. The times above therefore come from the monotonic clock of the host.
- They include QEMU and the reading of the memory, so they are upper limits and not times of a physical computer. This is not the time
  to the first sound either: there is no reader, speech or braille yet.
- The window on the screen is small. Only the tree has the full size: to find and compose the text of 499 real
  nodes is not in the numbers, and neither is drawing a window of 1920 by 1080.
- Without KVM the numbers say nothing about the limit. The report names the accelerator.

### Result

Three pairs of runs with KVM on a hosted machine, 1 January 2027, run
[53149246583](https://github.com/BaryonOS/BaryonOS/actions/runs/53149246583) on `ecfd1a9b1` (the code of this page on
`43cefd970`). The run was cancelled after this step. Each number is the lowest and highest of the three runs, 40 keys each.

| Number | Without trees | With a tree of 37,969 bytes |
|---|---|---|
| Key to answer of Sheets, median | 12.1 to 13.6 ms | 13.5 to 15.6 ms |
| Key to picture, median | 87.1 to 87.8 ms | 93.1 to 94.4 ms |
| Key to picture, 95th percentile | 96.3 to 97.3 ms | 100.6 to 116.7 ms |
| Key to the whole tree, median | | 133 to 138 ms |
| Key to the whole tree, 95th percentile | | 144 to 149 ms |
| First to last piece | | 50 ms (5 ticks; once 6) |
| Processor time for a key | 107 to 108 ms | 116 to 121 ms |

- **The 100 ms of section 7 is out of reach for the fullest window.** Section 7 counts from the semantic event, which is
  later than the key, and the numbers above count from the key. But the way of the pieces takes 50 ms by itself, and section 7
  gives the whole compositor 5. The tree is whole some 135 ms after the key, before the reader has asked for it and before any speech. Most of the
  rest is the picture, which Sheets sends first.
- So "the focused node first" for the reader is not enough by itself: the way from the application has to become
  shorter too. Candidates: the tree before the picture, more pieces in a turn, or only what changed (`UPDATE`).
- A tree costs 8 to 14 ms of processor time for each key. Whether it also delays the picture is not
  clear from these numbers: the 5 to 7 ms of difference include work on the tree after it. Only a TEST build pays that.
- The way from the compositor to the reader is not measured yet.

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

- A smaller tree, such as that of an ordinary window, and a physical computer.
- The trial image, the recovery image and the desktop to try have other options; their pages were not counted.
- A was built only to count pages: no run, and the tests that compare Dutch and English were not changed.

## Reader wake trial in the TEST image

At `1ad686c83785`, `tools/run_window_sign_in.py --trees --case reader-window`
ran twice with the same signed desktop ELF and source fingerprint
`9aa3ead038abfb28fd8289432e93d67e71a5034455527ad500e3f4b7cd78520d`.
Both starts per run exited with status 0. Each key required a wake and a newer
complete Sheets tree matching the window, length and digest on the screen.

| QEMU | Quiet interval | Focus moves | Ordinary edits | 37,969-byte tree |
|---|---:|---|---|---|
| KVM | 32 s | 0, 0, 0, 0 | 0, 0, 0, 0 | 2, 2, 1, 1 |
| TCG | 33 s | 1, 0, 1, 1 | 1, 0, 0, 1 | 16, 16, 14, 16 |

Each quiet interval contained three wait registrations, zero reader queries
and zero wakes. The last three columns count 10 ms guest ticks from the
reader's first request to completion. Zero means both samples fell in one
tick. These measurements exclude time before that request and cannot
establish key-to-speech latency. The 65,536-byte limit and late final pieces
were tested separately on the host. Speech and physical devices remain open.

After integration with the 20-message queue and keyboard changes at
`fd5b00c6a81c`, the same KVM trial passed both starts with source fingerprint
`e3603d6b98285620005aeeff77872d7e13638832d7c08b812e5b4ddfe090a33e`.
In 32 quiet seconds there were three wait registrations and no queries or
wakes. The four focus moves and four ordinary edits each took zero guest
ticks by the measure above. Each of the four largest edits took one tick.
