# Keyboard layouts

One file per language for the on-screen keyboard and for naming the layout of a
connected keyboard. The files hold the place of each letter, not its look or size.
No program reads them yet.

| Field | Meaning |
|---|---|
| `format`, `locale` | Version of this format (1) and the language code |
| `name` | The language in its own words, with the layout where it has a name of its own |
| `source` | The national standard, where the source names one, and the layout consulted |
| `rows` | The three letter rows in their usual order, in lower case |
| `hold` | The letters behind a held key: first those of the language, most used first, then letters of names and of other languages in the European Union |
| `upper` | Capitals that differ from the default Unicode mapping |
| `quotes` | Four quotation marks: the outer pair, then the inner pair |
| `currency`, `decimal` | The first currency sign and the decimal sign |
| `latin` | The layout for addresses and passwords, where the letters are not Latin |
| `number_keys` | The top row of a connected keyboard without Shift, where it differs from the digits or holds letters |
| `other_keys` | Letters with a key of their own on a connected keyboard that `rows` leaves out |
| `also_used` | Other layouts in common use in the language |

Every letter used in the interface texts of a language is on a key or behind a held key. A letter with an
accent that has its own key is also behind the held key of its base letter, except
й, which is a letter of its own.
`tools/tests/test_keyboards.py` checks this, and that the letter sets in
`ui/graphics/assets` can draw every character.

The order behind a held key follows the letter counts in the translated interface
texts of this repository and of Autoference, which is a small sample.

## Sources

The places of the letters are facts read from xkeyboard-config 2.46; no file of
that project is included. Dutch, French and Spanish quotation marks follow national
custom. The other quotation marks, the letters of each language and the decimal
signs come from the Unicode CLDR data in ICU 78, copyright 2016-2025
Unicode, Inc., under the Unicode License v3
(<https://www.unicode.org/license.txt>).
