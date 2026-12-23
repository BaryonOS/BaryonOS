# ADR-LANGUAGE-FILE-20261223 — One language file in the kernel image, read by every app

**Status:** Accepted. Technical decision of the Builder workstream of 23 December 2026, for issue #1625.

**Decision:** The words of all languages and their letter sets are one file inside the kernel image. The kernel maps its pages into the processes that draw text: read-only, never executable, at the fixed address `0x5000_0000`.

## Why

An app holds English, Dutch and one letter set. The other languages and the letters for Greek and Cyrillic take 1.6 MB, which does not fit in each app. A copy for each process would take that memory seven times. A service that hands out texts would add a dependency to every app.

## Rules

1. **Authenticity.** The file is part of the kernel image and is checked together with it. It is not read from a volume or a network.
2. **Whole pages.** The build fills the last page with zeros. The kernel stops the build when the file is not in whole pages or does not match the length in its header, so no other kernel data is on a mapped page.
3. **One shared page table.** It is made before the first reader starts and is never freed. No process owns it, so the end of a process frees neither the table nor the pages. It has room for 2 MiB; a larger file stops the build.
4. **Readers.** The compositor and the apps in the window session: Files, Calculator, Photos, Sheets and Diagnostics. The volume, key, sign-in, settings, network, input and project services do not get the file. The settings service draws no text.
5. **No new authority.** There is no new system call or right. The kernel does not accept an address in the file as a buffer of a system call, because those pages do not belong to the process.
6. **Length.** Word 992 of the startup page is the length of the file without the zeros, or 0 without a file.
7. **Damage.** The reader checks the table, bounds and checksums. An app that refuses the file goes on in English and sets word 992 to 0. The kernel then logs `LANGUAGE_FILE:FAIL:` with the slot of the app, which also fails every native test that sees it.
8. **Audit.** The process audit of the kernel checks that the table holds exactly the pages of the file, read-only and not executable, that no other alias of them can be written or executed, and that a process has either this table or nothing at that address.

## Limits

A new translation needs a new system image. The file makes the kernel image 1.6 MB larger.

**Rollback:** Remove the step in `tools/build.py`, `kernel/src/m2/m3/window_language.rs` and its calls. Without a length in word 992 the apps offer English and Dutch with the letters that they hold.
