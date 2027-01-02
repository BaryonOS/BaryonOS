# Battery, charger and lid through the tables of the maker

The ACPI tables of a computer hold small programs (AML) that read battery, charger and lid. This
library runs them within fixed limits and returns numbers. It is a library with host tests only:
no image contains it, and nothing has been read from a physical computer with it.

- `src/lib.rs`: the questions and the limits. `src/guard.rs`: counts, refuses, keeps writes.
- `vendor/rust-osdev-acpi/`: the interpreter, with its origin and changes.
- A table can only read. A write to ordinary firmware memory goes to a private copy in the process,
  until the firmware itself changes that byte. A write to a port, to the embedded controller or to
  a device register is refused, and that answer with it. A progress code to ports `0x80` to `0x83`
  is forgotten instead.
- Names and serial numbers of a battery are never returned.
- An answer with `started: false` comes from a device of which a start method failed or never ran.
  It may be shown but never acted on, except that closing the lid may lock the screen.
- When the firmware changes only some bytes of a number that a table also wrote, the answer mixes
  both, and a change that is undone between two questions is not seen. Never act on one reading.
- "No battery" is certain only when `incomplete` and `skipped` are both 0.
- `_PTS`, events, and switching the computer to ACPI mode are not here.

## Tests

`cargo +1.101.0 test --locked --manifest-path drivers/aml/Cargo.toml`. The tables in `tests/tables`
are our own; `iasl -oa <name>.asl` makes the `.aml` beside each. `acpiexec` of ACPICA gives the same
result for `language.asl`. `AML_ROUNDS` and `AML_SEED` make the test with damaged tables longer.
Real tables hold serial numbers and belong to their makers: never add one.

## Measured on 1 January 2027

Tables of 60 notebooks from the public collection linuxhw/ACPI, on a host, with made-up values for
memory and controller. No table of it is in this repository. All 60 load. The same values were used
twice: with this library, and with every write carried out in a model. The table is for one of the
four sets of values.

| | Answer | Of these with all start methods | Answer if all writes were allowed |
|---|---|---|---|
| Battery | 33 of 60 | 5 of 7 | 54 of 60 |
| Charger | 44 of 60 | 8 of 42 | 58 of 60 |
| Lid | 46 of 60 | 10 of 44 | 59 of 60 |

An answer can also be "none"; the third column leaves those out. Most of the missing answers need a
write to port `0xb2`, which calls the firmware in system management mode, or to a bank register of
the controller. Of the answers of this library at most two per set differed from the model, all with
`started: false`; without the private copy, in an earlier version, up to six. Forgetting the
progress codes added up to three chargers and changed no answer. The values never changed by
themselves, so this does not show what happens then. It says nothing about the real values on those
computers.

## Interpreter corrections for review #2572

The local interpreter resolves named `Match` elements lazily and propagates lookup failures.
Methods retain their defining namespace path through alias chains and internal calls. Each method
invocation journals only new namespace bindings and levels; normal return, EOF and error unwind
remove those bindings even outside the method subtree, while pre-existing bindings survive.
Implicit stores into integers use the DSDT-selected four- or eight-byte width.
`tests/tables/review2572.asl` is synthetic regression input for these four corrections; it contains
no device tables. These changes do not relax host access permissions or add native/hardware evidence.
The applicable semantics are ACPI 6.6 sections 5.3 (namespace and method lifetime) and 19.6 (ASL
Alias, Match and Store): https://uefi.org/specs/ACPI/6.6/05_ACPI_Software_Programming_Model.html
and https://uefi.org/specs/ACPI/6.6/19_ASL_Reference.html.

Additional review corrections apply ancestor-scope search to the source of `Alias` while resolving
its destination directly. Implicit String-to-Integer stores follow the ACPI conversion table:
hexadecimal digits, at most eight or sixteen characters according to DSDT width, stopping at the
first non-hexadecimal character; an empty string is rejected. This deliberately replaces the
unsourced byte-copy compatibility comment for that conversion, without changing explicit
`ToInteger` or stores into non-integer destinations. `Buffer` now keeps the complete initializer
and bounds the larger of its evaluated size and initializer length before allocation.

Further review corrections rebind ordinary `ArgX` slots on direct `Store`, while retaining
write-through for actual references and shared buffer/package element operations. Existing named
package elements now keep an object reference without executing methods or reading fields; missing
names retain deferred resolution, including across tables. `Scope` searches ancestor levels for
single names, resolves qualified/root/parent paths exactly, and refuses missing levels instead of
creating them. The argument distinction follows ACPI 6.6 section 19.3.5.8.1 and the object storing
and copying tables; this change does not revise the interpreter's separate local-variable rules.

The five explicit data-type converters (`ToBuffer`, `ToInteger`, `ToString`, `ToDecimalString`,
`ToHexString`) now store their already-converted result without an implicit recast into the old
supported data target type. They share the existing target/reference traversal and guarded field
writes; null/debug handling and unsupported namespace target refusals remain. Numeric-format BCD
operators keep their existing storage path. Implicit Integer-to-String stores replace the string
with exactly eight or sixteen hexadecimal ASCII characters according to DSDT integer width.
These distinctions follow ACPI 6.6 sections 19.3.5.2, 19.3.5.5 and 19.3.5.7; the source conversion
algorithms themselves are not broadened by this change.

Native-method scalar integer results now pass through the DSDT-width rule at both public and AML
call entry points. Package construction copies existing Integer, String, Buffer and Package data
into independent storage, using the existing `MAX_COPY` allowance shared across all named-data
copies in that package. Non-data and deliberate AML references remain references; missing names
keep deferred resolution. Field and buffer-field descriptors retain the existing deferred access
policy, without eager reads or writes. This is a bounded correction for data isolation and local
object lifetime, not a claim of complete Package/field compliance with ACPI 6.6 section 19.6.102.

`Wait` evaluates transparent local/argument timeout values while preserving its existing 65535 ms
cap and handler-controlled sleep refusal. Implicit Buffer-to-String stores format every byte as
hexadecimal pairs separated by spaces, including zero and non-ASCII bytes. Expanded output length
is checked before output allocation or destination mutation. The same final-length guard applies
to the terminator added by `ToBuffer(String)` and to buffer decimal/hex strings; exact-limit
outputs are accepted without charging a temporary trailing separator. Existing String-to-String
and explicit `ToString` text behavior, byte formats and all size limits remain unchanged.

Implicit numeric operands now reuse the Store hexadecimal-string conversion, including arithmetic,
logical integer operators, integer concatenation and BCD inputs. Explicit `ToInteger` keeps its
separate decimal/`0x` syntax. Resource concatenation evaluates transparent local/argument buffer
references before applying the existing end-tag/checksum policy and size bound. Buffer relational
comparison uses unsigned byte lexicographic ordering, with length breaking equal-prefix ties.
Strict timeout, sleep, index and length operand rules remain outside these corrections.

Relational Source1-driven conversion also uses the existing Store string conversion for Integer or
Buffer operands compared against a String. String/String comparison keeps its original values.
When Source1 is a Buffer, a nonempty String Source2 includes its NUL terminator, with the final
length bounded before allocation; an empty String becomes an empty Buffer. This correction is
local to relational harmonization and does not change `to_buffer` or field-write behavior.

Argument value reads now consume exactly one ArgX-carried AML ObjectReference at the existing
TermArg resolution seam. Targets and reference-aware operands retain their slots, including
`RefOf(ArgX)`. `DerefOf(ArgX)` uses the same one-reference result, preserving a further true
reference held in the target's contents. Ordinary Local and Named true-reference values gain no
automatic dereference. The private read uses the unchanged reference-count limit and refuses
unresolved or cyclic transparent chains. No implicit field-handler calls are added; existing
unsupported field-descriptor cases and package-element access policy remain bounded limitations.

Concatenation reuses the established implicit hexadecimal string conversions for Integer/Buffer
data and the bounded nonempty String-to-Buffer terminator rule shared with relational operands.
Descriptive names for other objects and raw field conversion remain separate. Combined result
sizes are checked before result allocation. BankField selection unwraps transparent local/argument
values when capturing the integer, without adding field access. String literals retain the raw
length guard and require valid UTF-8 before allocating an AML String.

Shared object storage uses checked `RefCell` borrows across every cloned or nested handle.
`try_read` returns a live guard; only the interpreter's internal `try_write` can mutate the
same backing, and conflicts propagate as `BorrowConflict`. The previous unguarded `Deref`
and unsafe mutable-reference escape are removed. Buffer/string/package readers retain their
read guards; only the scalar `as_integer` convenience method returns an owned value.
Field I/O and native/mutex/sleep callbacks receive detached descriptors or bounded data with
backing guards dropped. The existing per-node copy-budget `step` callback intentionally runs
under the source read guard: reentrant mutation is refused and its error propagates, without
an extra unbudgeted deep copy. Source reads finish before destination writes, including
self-store and overlapping buffer fields. This is host-library evidence, not native acceptance.

Malformed UTF-8 string literals now fail with `Malformed` before decoded allocation; the raw
size guard bounds valid UTF-8 because its encoded length is unchanged. This intentionally
replaces lossy decoding, including the earlier bounded-publication-only B9 behavior.

Indexed fields align their initial selector byte offset to the declared AccessType boundary
before applying the existing within-access bit offset. Read and write keep the same access
width, selector increments, field locking, update rules and handler permission checks. Synthetic
register-model tests cover Byte/Word/DWord/QWord accesses, upper bytes and boundary crossings;
they grant no access to real operation regions.

Match keeps its existing Integer MatchObject scope and implicitly converts plain Integer,
String and Buffer package data using the DSDT width. Empty/nonconvertible data do not match;
name-resolution and checked-borrow errors still propagate. No field access is added.
Store alone accepts String sources for operation-region fields: bounded detached encoded bytes
are written successively to the same field under one existing field lock, with a step-budget
check per byte. A later error stops the operation and attempts to release the lock, but earlier
character writes may remain. If unlock also fails, the existing unlock-error priority is retained. CopyObject separately permits only Integer/Buffer sources for fields,
including BufferFields; explicit converters and ordinary Store do not use that restriction.

Resource concatenation checks bounded descriptor framing before removing the final EndTag:
small and large item lengths must stay inside the buffer, and the EndTag must occur on a
boundary at the end. Nonzero checksums require a zero wrapping sum; zero retains ACPI's
unchecked-checksum convention, including the existing zero-checksum output. This is not a
complete descriptor-type or payload validator and confers no resource or hardware authority.
As required by ConcatenateResTemplate, an empty operand is treated as EndTag-only; exactly
one-byte operands and other malformed nonempty framing remain refused.
Finite Wait retains one bounded host sleep and rechecks the event once afterwards, consuming
at most one signal. An already-pending event also satisfies an infinite timeout. Without a
pending event, infinite timeouts are refused with the existing sleep-limit error because this
host component has no indefinite-wait authority; no polling or longer timeout is introduced.
The direct `_OSI` wrong-type regression confirms a String type error, not a borrow conflict;
no namespace or native-callback change is required.

Buffer writes to operation-region fields consume the entire bounded, detached source in
field-bit-sized pieces, lower bits first, reusing the same field and existing unlocked access
path. The last partial piece is zero extended; non-byte field widths are not rounded to bytes.
One existing field lock spans the pieces, each piece checks the unchanged step budget, and
partial writes plus unlock-error priority retain the existing failure semantics. Empty buffers
and zero-width fields retain the previous single-call behavior rather than entering a zero-step
loop. Integer and String write rules remain distinct; no handler/range/space permission expands.
Match converts its u64 start to usize with a checked conversion and validates the package slice
before any lookup. Its portable boundary regression runs on the host; it is not evidence that
a 32-bit target was executed.

EC startup notification uses actual non-aliased EmbeddedControl OpRegion definition scopes,
with an exact local two-argument `_REG` name (a valid method alias is allowed). Other address
spaces, aliases of region declarations, and unpaired ancestor methods are not notification
sources. The current Machine interface has one logical controller slot and no controller ID:
only one unambiguous selected controller can bind that slot. Declared ranges must fit its
existing 0..255 register shape; these numeric checks grant no access, and every handler access
may still be refused. EC writes remain refused.
The defining scopes can be children or peers of that controller. Notifications are bounded
and attempted once across both discovery passes, before the dependent initializers. A later
second controller or incomplete binding is reported as incomplete/failed startup; earlier
notification attempts do not establish final binding. No EC definitions means unrelated devices
are unaffected. This is a bounded read-only host contract, not physical EC readiness, multiple-
controller support, ECDT integration or a new kernel permission.
