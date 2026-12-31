# Interface text and translations

This directory holds the text of the native interface: the English source and
its translations. `ui/graphics/src/labels.rs` holds the English and the Dutch
text, generated from these files; both are in every image. The names of places and
countries in `places.tsv` are not translations of this project: they come from the
Unicode CLDR through `tools/gen_place_names.py`, under
[Unicode-3.0](LICENSE-Unicode-3.0.txt). An image with the
settings service also holds one file with the 23 translations, their
letters and the names of places, which `tools/language_resource.py` makes from this directory.

## Current state

| Item | State |
|---|---|
| English | Source, `en.json`; the first language of every built image |
| Dutch | `nl.json`, every message. It is in `labels.rs` and the user can choose it; the `locale-nl` feature only makes it the first language |
| Language choice by the user | In Settings under Time and language: English and Dutch, and the other languages where the image holds that file; see `docs/implementation/DESKTOP-SHELL.md` |
| The other 22 official languages of the European Union | Every message; one that is added later shows in English until it is translated. `python3 -B tools/check_ui_text.py` prints the current counts for each language. The windows of Calculator, Photos, Sheets and Help and diagnostics, and the pages of the shell and Settings in the dark theme at five screen sizes, were drawn once in every language, on 24 December 2026: no text was cut off or hard to read. The automatic check of those windows draws English and Dutch only, that of the pages English only. A unit test adds up letter widths at normal and double text size: in every language the short status texts, the messages, the short state in the title (in Greek only without the symbol before it) and the two longest buttons of Sheets, with its undo and redo names, fit a screen of 320 points and the save-conflict warning one of 400. A formula reason was measured without the address of another cell, which can cut off its end, and the reasons for an arithmetic error were not measured. On a screen of 320 points that warning is cut off in every language, in Dutch inside the verb, and so are the Dutch names of its three choice buttons at normal text size and of two of them at double size. By the same letter widths, at normal text size and at a width of 504 points, no sentence of the installer takes more than one line more than its English or Dutch form. Every screen of the installer was drawn once in every language and theme at the same five sizes, on the same day, with no text cut off. On the smallest surface that it accepts, 600 by 440 points, the button that names the drive is too narrow in Bulgarian, German, Greek, Estonian and Finnish for the widest possible name of a drive. The texts added up to 30 December 2026 were measured or drawn on that day: Settings with its quick controls, pins, time zones and motion, the proposal for the screen timer, the installer pages that say why it cannot start, a stopped window, and the windows of Calculator, Photos, Sheets and Help and diagnostics fit in every language. The ten texts added on 31 December 2026 were measured on that day; the desktop to try from a USB drive was drawn once in every language, at up to double text size, and fits. Automatic checks draw four things in every language and find every text whole: the question about unsaved text in Files, the page of the recovery copy, the screen that says that no keyboard or mouse works, and the reasons why USB is off. The hint for moving the divider is always the short one on a screen of 800 points. The warning about unconfirmed writes is longer in Bulgarian and Greek than the 96 bytes that the session menu holds |
| Checks so far | Every current text in the 23 languages has status `ai-verified`. The critical texts also went through a back-translation and a comparison. No text has been reviewed by a person |
| Letters | English and Dutch fit the built-in atlas. The other languages are checked against the letter set they use: Bulgarian against `cyrillic`, Greek against `greek`, the rest against `latin` |

Sign-in, recovery, installation and system errors must never depend on a
language that is loaded later: English and its glyphs stay built into the base
image.

## Format

`en.json` is the source:

```json
{"format": 1, "locale": "en", "name": "English",
 "messages": {"fs_purge_title": {"text": "Delete permanently?", "critical": true}}}
```

- `format` is `1`. Unknown fields and any other value are errors.
- The key is the field name in `labels.rs`.
- `context` (optional) says where the text appears when the text alone is ambiguous.
- `critical: true` (optional) marks text about data loss, recovery, protected
  files, unsaved work, sign-in and permissions. A translation of such text is
  shown only with the status `ai-verified` or `human-reviewed`; until then the
  English text is built in. Adding or removing the mark ends the verified status
  of its translations: verify them again or set them to `machine-translated`.
- `max` (optional) is the largest number of characters that fits.

Every other language has one file, named after its two-letter code:

```json
{"format": 1, "locale": "de", "name": "Deutsch",
 "messages": {"sign_in": {"text": "Anmelden", "source": "bfd402b2", "status": "machine-translated"}}}
```

- `source` is the first eight hexadecimal digits of the SHA-256 of the UTF-8
  bytes of the English text that was translated. When the English text changes, the translation is
  stale until it is renewed.
- `status` is `machine-translated`, `ai-verified` or `human-reviewed`.

## Verification

`ai-verified` marks text that a language model other than the author of its final
wording has assessed against the English in a separate run: meaning, negations,
numbers, units, conditions, warnings and terms. A critical text is also translated
back into English by a run that sees neither the source nor the key, and a third run
compares the result with the source. A corrected text goes through all steps again. A
critical text whose meaning remains disputed does not receive the status; it does not
hold back the rest of the language.

The status holds for one exact text: `ai-verified.txt` lists the first eight
hexadecimal digits of the SHA-256 of the JSON array
`[language code, key, English text, whether the message is critical, translated text]`,
and the check refuses the status for any other text. Models of one family can share an error, so the status is not
evidence of legal or linguistic equivalence and never stands for a review by a person.
`human-reviewed` requires approval by a qualified person who did not write the
translation, and is pinned in the same way in `human-reviewed.txt`; no text has it.

## Changing text

1. Change or add the message in `en.json`. Keep the key when the meaning is the
   same; use a new key when the meaning changes.
   Use British spelling. When only the spelling of the English changes, the
   translations and their status stay valid: renew `source` and the pins.
2. Update `nl.json` where possible. A Dutch text that is missing or stale, or
   critical and not verified, is compiled in as English.
3. Run `python3 -B tools/check_ui_text.py --write`. It rewrites the catalogue
   lines of `labels.rs`; do not edit those lines by hand. It writes nothing
   while there is any other error.
4. Commit the JSON files and `labels.rs` together.

To remove a message, delete it from `en.json` and its line from `labels.rs`; the
tool never removes a line. Translations into other languages may follow in a
later change.

## Check

`python3 -B tools/check_ui_text.py` reads these files, `labels.rs` and the
glyph atlas. Add `--long` to list translations that exceed the 35 % expansion
allowance of [Naming and IA](../../docs/design/NAMING-AND-IA.md).

It fails when:

- a file is malformed, or `labels.rs` differs from what the sources generate;
- a message contains a character that its letter set lacks, or for English and
  Dutch the built-in atlas (`ui/graphics/src/atlas.rs`); the renderer would draw
  the replacement mark;
- a current translation changes the spaces at the ends of a message that code
  joins with a value, the names in braces that code replaces with a value, the
  number of words in a weekday or month list, or exceeds `max`.

It reports missing, stale, obsolete and long translations without failing, so
a change to the English text does not block unrelated work. The unit tests in
`tools/tests/test_check_ui_text.py` run the check on the repository.

The check reads files. It does not establish that text fits its control, that a
language is legible on a screen, or that a translation is correct.

## Glyph coverage

The default atlas holds Basic Latin, Latin-1, the ellipsis, the euro sign and the
replacement mark. `atlas.rs` lacks these additional letters of each alphabet.
The table was made by hand and is not checked by a tool; the check looks only at
the characters that a message uses:

| Coverage | Languages |
|---|---|
| Complete | Danish, Dutch, English, Finnish, German, Irish, Italian, Portuguese, Spanish, Swedish. Finnish loanwords can need š and ž, which are absent |
| One or two letters missing | Estonian (š, ž), French (œ, Ÿ) |
| Not covered | Bulgarian, Croatian, Czech, Greek, Hungarian, Latvian, Lithuanian, Maltese, Polish, Romanian, Slovak, Slovenian |

The letter sets in `ui/graphics/assets` hold the missing letters, so the atlas
does not have to grow; its size is bounded as described in
[Typography](../../docs/design/TYPOGRAPHY.md). When a language from the file is
chosen, its text is drawn from its letter set.

## Wording

- `Baryon OS`, `Orbit` and `Haven` are not translated. Functional names such as
  Files, Settings and Search are translated, as the Dutch text already does.
- Key names follow the keyboards of the language, for example `Strg` and `Entf`
  in German.
- Danish, Dutch, Estonian, Finnish, German, Irish, Italian, Maltese, Polish, Spanish and
  Swedish address the user informally. Portuguese uses the implicit formal third person.
  The other translations are formal.
- `date_short` and `date_long` hold the order of a date. The short one has a narrow
  place beside the clock, which leaves out a date that does not fit; the test
  `date_languages` of `window-session` draws every date of a year in every language.

## Known gaps

- `labels.rs` holds two languages. `session_text()` in `ui/native` holds sign-in
  text outside these files and chooses between Dutch and English only; a third
  built-in language needs a change there.
- Some applications hold their own English and Dutch text outside the catalogue.
  The check does not read those.
