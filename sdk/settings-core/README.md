# Settings core

This allocator-free `no_std` crate forbids unsafe code. It provides typed,
versioned appearance, accessibility and language settings and A/B storage
through a media trait. It has no UI, native service, account settings,
permission or security-policy fields. It does not grant access to files, users or devices.

## Typed values and acknowledgement

`Settings::new` accepts a theme (System, Light or Dark), text scale from 75
to 300 percent inclusive and a reduced-motion flag. The flag selects Normal
when false or Reduced when true. `with_motion` also accepts `Motion::None`
for immediate state changes. Use `motion()` to preserve the full profile.
The compatibility accessor `reduced_motion()` returns true for both Reduced
and None. Contrast defaults to
Standard, pointer size to Standard, keep-visible to off, the primary mouse
button to left, automatic lock to 5 minutes and screen blanking to never.
`with_right_primary`, `with_timers`, `with_pointer` and `with_contrast` each
leave the other choices unchanged.

`SettingsStore::new` has no usable current state. Explicit `initialize(media,
settings)` first reads both complete slots and permits initialization only when
all 192 bytes are zero. Nonblank/corrupt storage is never silently reformatted.
A failed partial initialization may need separate owner-directed repair;
this core provides no destructive reset or migration operation.

`recover` reads both slots and selects the highest valid nonzero generation.
A bad checksum or invalid known-schema record may fall back to the other valid
slot, as in `sdk/app-management/src/journal.rs`. Both-corrupt storage and equal
valid generations are rejected. An I/O error aborts recovery; it cannot make an
unreadable newer slot look like an older current value. A checksum-valid record
with the recognized magic but an unknown schema version aborts recovery even
when the other slot is valid. No downgrade/migration is attempted.

`set` commits the supplied validated bundle atomically in this host model;
even an unchanged value gets a new generation. The record includes the previous
committed bundle. `revert` restores that bundle through a **new** commit and
retains the former current bundle as its previous value. Thus one-level revert
survives reload and repeated revert toggles the last two committed values;
it never returns an old generation acknowledgement. No previous value returns
`NoPrevious`. Generation increment is checked and never wraps.

For initialize/set/revert, the order is:

1. Retire in-memory current state before attempting the operation.
2. Write the complete canonical record to the inactive slot (slot 0 on initialize).
3. Flush, then read back that slot and compare every byte with the intended record.
4. Only on complete success publish current state and return its generation.

Any failed initialize/recover/set/revert, including no previous value or exhausted
counter, leaves `get`, `generation`, `set` and `revert` requiring recovery. Earlier
returned values are historical observations after an error. A full write followed
by an error may have persisted the new generation; the core confirms neither the
old nor new value until successful recovery. No failed attempt returns a committed
acknowledgement. Readback mismatch also retires state. Recovery after a torn write
can select the older valid generation; this is intentional integrity recovery,
not authentication or rollback resistance.

## Canonical media layout and trust boundary

A media adapter supplies exactly two 96-byte logical slots. Reads fill a slot
or return an error. A write may fail after any number of bytes, including after
the complete write. Successful flush promises durability of previous writes;
a real adapter must establish that promise separately. The caller owns media
identity, exclusive single-writer serialization, user scope, authorization and
revocation. Use the same medium throughout recovery and subsequent operations;
this core does not bind an untrusted media adapter to a user or capability.

Each slot has the following fixed little-endian encoding:

| Bytes | Meaning |
|---|---|
| 0–7 | Magic `BOSSET01` |
| 8–11 | Schema version 1–12 (`u32`) |
| 12 | Previous-value-present flag, bit 0 only |
| 13 | Correction of the clock in quarter hours (`i8`, −56 to 56); zero before schema 11 |
| 14 | Number of the keyboard layout; zero before schema 12 |
| 15 | Zero reserved byte |
| 16–23 | Nonzero generation (`u64`) |
| 24–31 | Current settings |
| 32–39 | Previous settings, or all zero when absent |
| 40–63 | Zero reserved bytes |
| 64–95 | SHA-256 of bytes 0–63 |

Each eight-byte value contains the theme (0/1/2), the reduced-motion bit and
`u16` text scale in bytes 0–3. Schema 2 adds contrast (0 Standard, 1 High)
in byte 4. Schema 3 adds pointer size (0 Standard, 1 Large, 2 ExtraLarge)
in byte 5 and keep-visible in bit 0 of byte 6. Schema 4 adds right primary
in bit 1 of byte 6. Schema 5 adds two idle timers as list positions: screen
blanking in bits 2–4 (never, 1, 5, 15 or 60 minutes) and automatic lock in
bits 5–7 (5, 15, 60 or 1 minutes). Schema 6 adds the language in byte 7: 0 when
nobody chose one, else its position in `LANGUAGES` plus one. Schema 7 adds sticky
keys in bit 7 of byte 7. Schema 8 adds the time zone in byte 1, with 0 for
the default and 1–5 for an explicit `Zone`. Schema 9 keeps this code in
bits 1–6. Bits 7 and 0 together select the motion profile. With the zone
masked out, 0x00 means Normal, 0x01 means Reduced and 0x81 means None.
A high bit without the reduced-motion bit is invalid. Schema 10 adds the places of the
table in `zones` after the first five: byte 1 keeps the low six bits of the number, and
bits 1–3 of byte 4 hold the rest. Schema 11 changes only byte 13 of the record,
and schema 12 only byte 14. Schema 13 adds bit 7 of byte 4: the desktop shows no
names of documents. All bits undefined
by the selected schema must be zero.
Absent fields decode to their defaults.
Invalid values and zero generations are rejected even with a matching checksum.

Each write uses the oldest schema that holds both the current and previous
values. The writer selects 13 when the names of documents are off, else 12 for a keyboard layout other than 0, else 11 for a correction of the clock, else 10 for a place after the first five, else 9 for `Motion::None`, else 8 for a chosen time zone,
else 7 for sticky keys, else 6 for a chosen language, else 5 for a changed
timer, else 4 for right as primary, else 3. Restoring
a default does not guarantee a safe downgrade. Older readers reject recovery
while either slot contains a checksum-valid record of a newer schema.

The correction is for a computer whose clock keeps local time. It describes the computer
and is no part of `Settings`: `set` and `revert` keep it, and only `set_correction`
changes it. It is for display only, as the zone is. `Correction::between` gives none when
the nearest quarter hour is over fourteen hours away, because that is a wrong date.

The keyboard layout is the position in `LAYOUTS` of `ui-core`, where 0 is US English. It
stays outside `Settings` for the same reason, and only `set_keyboard` changes it. This
crate does not know the list: a number from a later system stays stored, and
`Layout::numbered` gives US English for it. A damaged record would instead count as
absent, and the next save would write over it.

**Fixed for every later schema:** the magic, the schema version, the generation, the
checksum, bytes 13 and 14 and the eight bytes of the current value keep their place and
meaning. After a return to an older version of the system, that version refuses the newer
record, but a person must still type the password on the same keys, read text of the same
size and find the computer locked after the same time. `later` therefore reads those
bytes, and nothing else, from a whole record that `recover` refused for its version. The
newer record stays as it is: the older system does not write over it, so no change is kept
until the newer version is back.

- Each value counts by itself, with the limits of this version. A value that this version
  does not know becomes the default that the caller gives. An unknown place becomes UTC,
  and an unknown language counts as no choice.
- The lists behind stored positions only grow at the end: `LANGUAGES`, `LOCK_MINUTES`,
  `BLANK_MINUTES`, the places in `zones` and `LAYOUTS` of `ui-core`. A test holds the order
  of each. A longer list also needs a new schema: in a known one, an older version takes a new
  position for damage and writes over the record. Only `LAYOUTS` may grow without it, because
  this crate keeps an unknown layout as it is.
- That schema, and any other with a new value for one of these choices, stores the new value
  in another byte and puts the nearest value that schema 13 knows in the old place. For the
  time to the lock, the nearest is never a longer one.
- `later` takes the newest whole record. It gives nothing when neither slot holds one, or when
  both claim the same generation. Only then does the settings service call the store of a later
  version damaged. After a failed read it says that the store cannot be read, as for any other.

`Zone::offset` takes its rule from `zones`, a generated table of the IANA Time Zone
Database. The numbers 1–5 are also the first five places of that table. To take a new
release, follow the text at the top of `tools/gen_time_zones.py`.

SHA-256 detects ordinary corruption and incomplete writes; it is **not a MAC,
authentication, encryption or rollback protection**. An attacker can replace or
recompute records, including an older complete image. A malicious/incorrect
adapter can misreport durability or media identity. Per-user encrypted storage,
monotonic anchoring, native crash/power-loss evidence and UI integration remain
separate work. The dependency reuses the existing app journal's maintained pin:
`sha2 = 0.10.9`, default features disabled, `force-soft` enabled.

## Verification

Use Rust 1.101.0 with `sdk/settings-core/Cargo.toml` for `test --locked`,
`clippy --locked --all-targets -- -D warnings`, `fmt -- --check`, and
`build --locked --release --lib --target x86_64-unknown-none`.

Synthetic-media tests exercise typed limits, reload/revert, canonical records,
every torn-write prefix when overwriting an existing slot, full-write-but-error,
full/flush/read errors, readback mismatch, both-corrupt copies, unknown valid
versions, strict padding/value checks, fallback versus I/O failure, and generation
exhaustion. The media is host memory; tests establish no native service, per-user
encryption, real flush durability, physical power-loss resilience or human UI
acceptance.
