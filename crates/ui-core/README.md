# ui-core — graphics bootstrap

FR-U01 adds separate physical-input building blocks: `Set1Keyboard`, `Ps2Mouse`,
`Cursor` and `InputRouter`. They do not replace the G0 ASCII API below.
The router retains focus generations and prevents held keys, modifiers or
buttons from transferring to newly focused content. This is pure `no_std`
logic; actual device I/O, capability enforcement and native compositor
acceptance remain separate steps. Contract and reproducible checks:
[NATIVE-INPUT.md](../../docs/implementation/NATIVE-INPUT.md).

Independent, dependency-free safe Rust `no_std` code. No pointers, firmware,
MMIO, allocator, file access or app permissions. This is a software building
block for a graphical OS experiment; not a compositor, desktop, storage
interface or native M7.

`Geometry` checks 32bpp RGB/BGR, a maximum of 1920×1080, stride of at most
4096 pixels and a complete buffer. `Canvas` draws only in private RAM and
leaves scanline padding and bytes outside its validated slice untouched.
Signed rectangles are clipped before drawing. The original 5×7 debug glyphs
render lowercase as uppercase; unsupported characters become `?`. This is
not a complete Unicode, font, scaling or accessibility implementation.

`render_debug_row` uses only `width*4` bytes (maximum 7680). The hardware
adapter must first render a row in private RAM and then copy it with suitable
volatile writes to the separately validated framebuffer. Creating a RAM slice
pointing to MMIO is not a permitted substitute. `draw_material_debug` renders
the same scene on a RAM canvas. Both explicitly display **GRAFISCHE BASIS -
GEEN DESKTOP** (graphics foundation, not a desktop) and **ALLEEN RAM - NIET
OPGESLAGEN** (RAM only, not saved). There are no fictitious file actions or buttons.

`Keyboard` decodes the bounded Set1 QEMU experiment: make/break, both Shift/Ctrl/Alt,
CapsLock, E0 navigation and PrintScreen; E1/Pause consumes six bytes without text.
The host adapter checks controller status/parity/timeout/AUX and calls `reset()`
on loss. No USB, locale, input-method or hardware claim. `TextLine<N>` stores
only ASCII 32–126 in a fixed array; releases and Ctrl/Alt insert nothing.
A full buffer returns `Full`; Enter returns `Submit` without claiming storage.

Host tests check geometry, overflow rejection, guards/padding, clipping,
glyph landmarks, bounded changed screen regions, modifier/prefix sequences,
text limits and random scan bytes. They do not demonstrate hardware execution.

## Keyboard layouts

`Layout::text` turns a physical key into text on one of 32 layouts: plain, Shift,
right Alt (AltGr), Caps Lock and accents that wait for the next key. The desktop
shell types its own fields with it, and makes the text that an app gets with its key
(`with_window_text` in `sdk/input-client`). Files and Sheets still use `us_character`.

- The position in `LAYOUTS` is the number that settings will store. It never changes,
  and an unknown number gives US English.
- A held `Accent` belongs to the caller, who clears it together with the field, at a
  change of focus, layout or account, and when the screen locks. `Layout::finish` gives
  its sign before Enter or Tab leaves the field and before a password is shown, so a
  password that ends in `'` is whole.
- In a secret field the accent and the buffer of `text` hold a piece of the secret: the
  caller erases both after use. A field takes the whole text or nothing.
- Only right Alt is AltGr. A chord with Control, Super or left Alt never gives text, so
  Ctrl+Alt+Delete and Super+L stay free on every layout.
- Greek and Bulgarian have no Latin letters (`latin` is false). A password field and a
  shortcut use layout 0 there, and the page names that layout. Every other layout can type all of ASCII, and so every
  sign of a recovery key; a test covers this. On some layouts `<`, `>`, `|` or `\` is
  only on the key beside the left Shift, which a keyboard of the American form lacks.
- `Layout::letter_key` names a key by its letter, so Ctrl+Z is the key that types a z. No two
  keys have the same name: on AZERTY the M is beside the L, and the key at the place of M on
  US English is then the `;`. A test covers all 32 layouts.
- On US International the accents of `'`, `"`, `` ` ``, `^` and `~` join only the letters
  that people know from that layout, so `'s` and `"T` stay as typed, and `'c` gives ç.
- The number pad gives no text here.

`tools/gen_keyboard_layouts.py` makes `layout_table.rs`; its first lines tell how to
take a new release. A test compares every layout, key and state with what the generator
read through libxkbcommon. The generator leaves out the accents hook, horn, stroke, dot
below, comma below and the Greek breathings and iota; those keys do nothing. An accent
joins letters up to U+03FF. Caps Lock follows xkeyboard-config: on French é becomes É,
where some systems give 2. No physical keyboard has been tried.
