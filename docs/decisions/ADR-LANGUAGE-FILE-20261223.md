# ADR-LANGUAGE-FILE-20261223 — One language file in the kernel image, read by every app

**Status:** Accepted. Technical decision of the Builder workstream of 23 December 2026, for issue #1625.

**Decision:** The words of all languages and their letter sets are one file inside the kernel image. The kernel maps its pages into the processes that draw text: read-only, never executable, at the fixed address `0x5000_0000`.

## Why

An app holds English, Dutch and one letter set. The other languages and the letters for Greek and Cyrillic take 1.6 MB, which does not fit in each app. A copy for each process would take that memory seven times. A service that hands out texts would add a dependency to every app.

## Rules

1. **Authenticity.** The file is part of the kernel image and is checked together with it. It is not read from a volume or a network.
2. **Whole pages.** The build fills the last page with zeros. The kernel stops the build when the file is not in whole pages or does not match the length in its header, so no other kernel data is on a mapped page.
3. **One shared page table.** It is made before the first reader starts and is never freed. No process owns it, so the end of a process frees neither the table nor the pages. It has room for 2 MiB. Since the amendment of 31 December 2026 there are at most two of these tables, with room for 4 MiB; a larger file stops the build.
4. **Readers.** The compositor, Files, Calculator, Photos, Sheets and Diagnostics. The volume, key, sign-in, settings, network, input and project services do not get the file. The settings service draws no text.
5. **No new authority.** There is no new system call or right. The kernel does not accept an address in the file as a buffer of a system call, because those pages do not belong to the process.
6. **Length.** Word 992 of the startup page is the length of the file without the zeros, or 0 without a file.
7. **Damage.** The reader checks the table and the bounds when an app opens the file, and the checksum of a language and its letters when that language is chosen. An app that refuses the file goes on in English and sets word 992 to 0. The kernel then logs `LANGUAGE_FILE:FAIL:` with the slot of the app, and the runners of the window session and the installer fail on that line. A damaged language or letter set falls back to English without a log line.
8. **Audit.** The process audit of the kernel checks that the table holds exactly the pages of the file, read-only and not executable, that no other alias of them can be written or executed, and that a process has either this table or nothing at that address.

## Limits

- A new translation needs a new system image. The file made the kernel image 1.6 MB larger at first, and 2.3 MB with the names of places.
- **Shared letters show what another app draws.** The readers use the same physical pages. An app can measure how fast it reads a page and so learn which Greek or Cyrillic letters another app has just drawn. This follows from the design and was not measured. It is acceptable while every reader is an app of the system itself. Before an app of someone else runs, this must be solved, for example with a copy of the letter set for each process. The same holds for the names of places: an app could learn which names another app reads, and so guess where a person is.

**Rollback:** Remove the step in `tools/build.py`, `kernel/src/m2/m3/window_language.rs` and its calls. Without a length in word 992 the apps offer English and Dutch with the letters that they hold.

## Amendment of 31 December 2026: room for 4 MiB and the names of places

Technical decision of the Builder role of 31 December 2026. For issue #2378 the file also holds the names of 419 places and 247 countries in 24 languages, one part per language, and one part with local names for the search. That takes 235 KB; 37 KB was left of the 2 MiB in rule 3.

The window at `0x5000_0000` is now at most 4 MiB, with one shared page table for every 2 MiB. Every rule above holds for each table: made before the first reader starts, never freed, only the pages of the file, read-only and not executable. The audit checks each of them, and a larger file still stops the build. A process that does not read the file has nothing at either address. A second file was rejected: it needs its own address, length, audit and damage log for the same readers. A reader gets no new right or system call.

The names have the protection of a language. The bounds are checked when an app opens the file, and the checksum of a part when it is chosen, also for the part with local names. Damaged names fall back to English, and without those to the names of the time zone database.

**Rollback:** Take the names out of `tools/language_resource.py`. The file then fits in one table again.

## Second amendment of 31 December 2026: the desktop draws with the letters of the file

Technical decision of the Builder role of 31 December 2026. The desktop program held its own copy of the Latin letters. The part `latin` of the file has the same letters, glyph for glyph, and the desktop could take only a few more pages. The desktop now draws English and Dutch from `latin` too and keeps an emergency set. The file, its address and its readers stay the same. The apps keep their own copy for now.

**The emergency set** holds the 95 characters of basic Latin, the two other signs of the English texts (the middle dot and the ellipsis) and the replacement sign at 15, 30 and 48 pixels. It is taken from `latin` when the desktop is compiled, so the two cannot differ. Other sizes are scaled from it.

**Rule 4 (readers)** also covers the images of the window session without a network, which are test images: they now have the file.

**Rule 7 (damage)** is stricter for the desktop. It checks `latin` before the first picture and refuses the whole file when that part is damaged. It then goes on in English with the emergency set and sets word 992 to 0, so the kernel logs `LANGUAGE_FILE:FAIL:`. Sign-in, the recovery key, the installer, unlocking and shutting down keep working. A character outside the set shows the replacement sign; a stored name does not change.

**A secret is never drawn from the file.** Other processes can measure which letters on a shared page were read. A shown password, a typed recovery key and a new recovery key use the emergency set in every language: the search for a character, its width and its drawing (`Font::private`, chosen in one place, `Shell::body_for`). A test compares the reads of the file for two different secrets. A password holds only basic Latin today. Before it can hold another character, the emergency set must have that character. The emergency set belongs to the program that draws and never goes into the file or on another shared page. The program for the pages before a session (`window-entry`, issue #1717) draws with the same code, so the same rule holds there.

**What this does not solve.** The desktop now also reads shared letters for English and Dutch, so an app can measure letters of a name at the sign-in page, a search or the title of a document. Apps go on running behind the lock. That is acceptable only while every reader is part of the system. Processes also share the caches of the processor, so an app can still measure without shared pages, with more noise. When a character of a secret appears, and how many there are, can be measured as well.

**Hard stop.** No app of someone else runs before each process has its own letters, or drawing no longer depends on shared pages. `ReadersTest` in `tools/tests/test_language_resource.py` fails when the kernel maps the file for another process than the desktop, the pages before a session and the built-in apps.

**Rollback:** Give the desktop its own letters again in `ui/graphics/src/text.rs`. The file and the kernel stay as they are.
