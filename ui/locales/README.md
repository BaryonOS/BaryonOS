# Interface translations

This directory holds translations of the native interface text. They are
resources for later integration. No build reads them yet, so their presence does
not make a language available in Baryon OS.

## Current state

| Item | State |
|---|---|
| English and Dutch text | Compiled in from `ui/graphics/src/labels.rs`, which remains the source |
| Dutch in a built image | Not built: the `locale-nl` feature is not selected by `tools/build.py` or any workflow |
| Language choice by the user | Not implemented; the language is fixed when the image is built |
| German and Finnish | 435 of 435 messages each, machine-translated, without human review and without a rendering check |
| Other languages | Not started |

## Format

One file per language, named after its two-letter code:

```json
{"locale": "de", "name": "Deutsch",
 "messages": {"sign_in": {"text": "Anmelden", "source": "1a2b3c4d", "status": "machine-translated"}}}
```

- The key is the field name in `labels.rs`.
- `source` is the first eight hexadecimal digits of the SHA-256 of the English
  text that was translated. When the English text changes, the translation is
  stale until it is renewed.
- `status` is `machine-translated`, `linguistically-reviewed` or
  `independently-reviewed`. Machine translation is never described as reviewed.
  `independently-reviewed` requires approval by a qualified person who did not
  write the translation.

## Check

`python3 -B tools/check_ui_text.py` reads the catalogue and these files. Add
`--long` to list translations that exceed the 35 % expansion allowance of
[Naming and IA](../../docs/design/NAMING-AND-IA.md).

It fails when:

- a catalogue line cannot be read;
- a message contains a character without a glyph in the default atlas
  (`ui/graphics/src/atlas.rs`), which the renderer would draw as the replacement
  mark;
- a translation file is malformed or names a key that is not in the catalogue;
- a current translation changes the spaces at the ends of a message that code
  joins with a value, or the number of words in a weekday or month list.

It reports missing, stale and long translations without failing, so new English
text does not block unrelated work. The unit tests in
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

- `power()` and the on-screen keyboard labels in `labels.rs` choose between Dutch
  and English only; any other language would receive English there.
- Some applications hold their own English and Dutch text outside the catalogue.
  The check does not read those.
- The English source uses American spellings in a few messages, such as
  "Organize" and "Minimize".
