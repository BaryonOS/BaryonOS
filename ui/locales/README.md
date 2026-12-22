# Interface text and translations

This directory holds the text of the native interface: the English source and
its translations. English and Dutch are compiled into the image through
`ui/graphics/src/labels.rs`. The other files are resources for later
integration: no build reads them yet, so their presence does not make a
language available in Baryon OS.

## Current state

| Item | State |
|---|---|
| English | Source, `en.json`; compiled in and the default |
| Dutch | `nl.json`, the text that predates these files (status `imported`, no recorded review); compiled in |
| Dutch in a built image | Not built: the `locale-nl` feature is not selected by `tools/build.py` or any workflow |
| Language choice by the user | Not implemented; the language is fixed when the image is built |
| German and Finnish | 435 of 435 messages each, machine-translated, without human review and without a rendering check |
| Other languages | Not started |

Sign-in, recovery, installation and system errors must never depend on a
language that is loaded later: English and its glyphs stay built into the base
image.

## Format

`en.json` is the source:

```json
{"locale": "en", "name": "English",
 "messages": {"fs_purge_title": {"text": "Delete permanently?", "critical": true}}}
```

- The key is the field name in `labels.rs`.
- `context` (optional) says where the text appears when the text alone is ambiguous.
- `critical: true` (optional) marks text about data loss, recovery, protected
  files, sign-in and permissions. Such text needs human review in every
  language before a public release.
- `max` (optional) is the largest number of characters that fits.

Every other language has one file, named after its two-letter code:

```json
{"locale": "de", "name": "Deutsch",
 "messages": {"sign_in": {"text": "Anmelden", "source": "1a2b3c4d", "status": "machine-translated"}}}
```

- `source` is the first eight hexadecimal digits of the SHA-256 of the English
  text that was translated. When the English text changes, the translation is
  stale until it is renewed.
- `status` is `machine-translated`, `linguistically-reviewed` or
  `independently-reviewed`; `imported` is reserved for the existing Dutch text.
  Machine translation is never described as reviewed. `independently-reviewed`
  requires approval by a qualified person who did not write the translation.

## Changing text

1. Change or add the message in `en.json`. Keep the key when the meaning is the
   same; use a new key when the meaning changes.
2. Update `nl.json` where possible. A Dutch text that is missing or stale is
   compiled in as English.
3. Run `python3 -B tools/check_ui_text.py --write`. It rewrites the catalogue
   lines of `labels.rs`; do not edit those lines by hand.
4. Commit the JSON files and `labels.rs` together.

Translations into other languages may follow in a later change.

## Check

`python3 -B tools/check_ui_text.py` reads these files, `labels.rs` and the
glyph atlas. Add `--long` to list translations that exceed the 35 % expansion
allowance of [Naming and IA](../../docs/design/NAMING-AND-IA.md).

It fails when:

- a file is malformed, or `labels.rs` differs from what the sources generate;
- a message contains a character without a glyph in the default atlas
  (`ui/graphics/src/atlas.rs`), which the renderer would draw as the replacement
  mark;
- a current translation changes the spaces at the ends of a message that code
  joins with a value, the number of words in a weekday or month list, or
  exceeds `max`.

It reports missing, stale, obsolete and long translations without failing, so
a change to the English text does not block unrelated work. The unit tests in
`tools/tests/test_check_ui_text.py` run the check on the repository.

The check reads files. It does not establish that text fits its control, that a
language is legible on a screen, or that a translation is correct.

## Glyph coverage

The default atlas holds Basic Latin, Latin-1, the ellipsis, the euro sign and the
replacement mark. Tested against the additional letters of each alphabet, not
against translated text:

| Coverage | Languages |
|---|---|
| Complete | Danish, Dutch, English, Finnish, German, Irish, Italian, Portuguese, Spanish, Swedish |
| One or two letters missing | Estonian (š, ž), French (œ, Ÿ) |
| Not covered | Bulgarian, Croatian, Czech, Greek, Hungarian, Latvian, Lithuanian, Maltese, Polish, Romanian, Slovak, Slovenian |

German low quotation marks and typographic dashes are also absent from the
default atlas. Extending the atlas is bounded by the read-only segment limit
described in [Typography](../../docs/design/TYPOGRAPHY.md) and is an open
decision.

## Wording

- `Baryon OS`, `Orbit` and `Haven` are not translated. Functional names such as
  Files, Settings and Search are translated, as the Dutch text already does.
- Key names follow the keyboards of the language, for example `Strg` and `Entf`
  in German.
- German and Finnish address the user informally, as the Dutch text does.

## Known gaps

- `labels.rs` holds two languages. `power()` and the on-screen keyboard labels
  choose between Dutch and English only; a third built-in language needs a
  change there.
- Some applications hold their own English and Dutch text outside the catalogue.
  The check does not read those.
- The English source uses American spellings in a few messages, such as
  "Organize" and "Minimize".
