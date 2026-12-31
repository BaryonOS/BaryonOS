# One image in four languages, and a damaged language file (issue #1625)

31 December 2026, `main` at 12c40fe7c with documentation changes only, profile `native-window-session-net`, QEMU 8.2.2 without KVM, 1280×720. Virtual machine only. Script: `languages.py`; the pictures were made with an earlier version of it that took the same keys, and this version was run again for one case.

| Acceptance in #1625 | Result | Evidence |
|---|---|---|
| One image shows Dutch, Polish, Bulgarian and Greek after a choice, light and dark, 100 and 200 % | All 16 combinations looked at, the desktop and Settings each: every text translated, no missing letter, no overlap. Long names are cut with an ellipsis. | four of the pictures here |
| A change of language keeps unsaved text and open windows | Passes in CI, with an unsaved text open | `language()` in `tools/run_window_files_projects.py`, job `window-files-projects` |
| One altered byte in each header field gives the built-in letters | Every byte of the header of the file, of a letter set and of a word list is refused in host tests. In the virtual machine one altered byte (the checksum of the header) made all six readers report `LANGUAGE_FILE:FAIL`; the desktop went on in English, and the built-in Dutch could still be chosen. | `ui/graphics/src/language.rs`, `letters.rs`, `ui/graphics/tests/language_file.rs`; `damaged-desktop.png` |
| No process can write to the pages, and processes share them | The process audit of the kernel checks at run time that the one shared table has no write or execute right and no writable alias | `audit_shared_table` in `kernel/src/m2/paging.rs` |
| Memory and start time | One copy of 2,060,288 bytes for all readers. Start in seconds until the session is ready / until the first picture that stands still: good file 4.8/15.6, 5.7/17.8, 5.1/15.9; damaged file 4.8/16.2, 4.8/15.9, 4.8/15.3. No difference beyond the spread. | three starts each, by turns |

## Limits

- The times come from a slow machine without KVM, with other work beside a part of the runs, and include 2.5 seconds of standing still. They show that the file costs no visible time, not how fast a start is.
- No comparison with an image from before the language file: the damaged file stands for "without".
- No test tries to write to the pages from a process; the audit of the page table stands for it.
- With Settings open, Calculator behind it changes its last row a few seconds later on this slow machine. It was right in each picture 15 seconds later.
- Looked at by an AI, not by a speaker of the language. No real computer.
