# Intel HD Audio: take-over, outputs and playback

This component takes over an HD Audio controller, sends typed commands through its
CORB/RIRB rings, maps a codec to find the way from a converter to an output, and plays
sound over it. It is a library for future sound on ordinary PCs. Nothing uses it yet: it
has no capture path, is not in the product kernel and says nothing about physical
compatibility.

The protocol reference is the [Intel High Definition Audio Specification,
revision 1.0a, 17 June 2010](https://intel.com/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf),
particularly sections 3.3, 4.2–4.5, 5.5 and 7.1–7.3. The retained specification has
SHA-256 `5974a446d914273a9d67dc1814ed26562197b4a40171361f8ca89128e2d2d78e`.

## Ownership and mutations

Controller initialization is **not hardware read-only**: PCI command, reset,
register, ring and codec updates require separate caller authority.

The trusted `Access` adapter must represent exclusive ownership of the exact
PCI function and mapped registers, the seven disjoint coherent pinned pages of `Layout`,
and a stable ownership generation. Numeric addresses and `Layout` validation
do not grant any of these rights. `owned()` is a trusted caller check, not an
independent authorization mechanism. The caller also supplies a monotonic
microsecond clock and bounded per-operation time/poll budgets; these are not
universal hardware timing or performance guarantees.

`start` has one route for every state in which firmware can leave the controller:

1. Bus mastering goes off and is read back, before any other access.
2. A controller in reset comes out of it, because in reset it takes no writes.
3. Interrupts, wake, unsolicited responses, position reporting, both rings and every
   stream go off. All of them must read as stopped; otherwise there is no reset.
4. The list of codecs is cleared. It survives a reset, so it could name absent codecs.
5. A link reset of at least 100 us, then at least 521 us for the codecs to report.
6. The rings get the addresses of `Layout`, and bus mastering comes back.

Every wait is a state that `poll` looks at; nothing waits inside the library.

The constructor performs no I/O and retains the adapter with `ManuallyDrop`.
Returned execution errors latch terminal state and retain mappings and pages.
Adapter I/O failure must terminate the owning execution environment. Unwinding
may reach the external termination guard, but must not be caught to reuse the
controller: it bypasses the returned-error latch. There is no
adapter getter, release, `into_inner` or restart API. `stop()` records observed
ring/stream shutdown and bus-master-off readbacks; it does not prove that posted
DMA has drained and does not authorize freeing or reusing memory. The caller
must preserve the resources through termination of the owning execution
environment. In the isolated test fixture, the external process guard kills
and waits for QEMU before its RAM disappears, including on panic.

Only one command may be pending. `Verb` is the complete list of commands: there is
no raw verb, and none that reaches settings of a maker, writes pin labels or turns on
the input of a pin. A codec that leaves a command unanswered is taken from the list
(`Progress::Silent`) and the others go on; one answer that it gives later is dropped.
With a response ring of only two entries that is not safe, so there silence is a fault.
Direct node IDs, codec addresses, supported
ring sizes, register extents, address width, pointers and solicited response
identity are checked. Unsolicited responses and every stream but our own remain disabled.
Local RIRB response-interrupt status is enabled for polling and acknowledgment;
global interrupt control and wake enables remain zero, and PCI interrupt
delivery stays disabled. These masks are checked before command publication
and while polling. No interrupt handler or routing authority is introduced.
The driver marks the next response slot as empty before it publishes a command.
A response counts only when both pointers have moved and the controller has
written that slot; the status bit is acknowledged but proves nothing. A
half-finished completion stays pending until the deadline. A controller that
answers a command with the wrong data cannot be recognised.
The RIRB overrun flag describes its hardware FIFO; it is not a software-ring
overwrite detector.

## Codec map

`codec::Map` has no access to anything. It gives one question at a time and takes the
answer, for the first audio function group of a codec. That group first gets a double
function reset and full power; the question about power returns until the codec is on,
so the caller sets a limit. `route` then gives the best analogue output of a kind, and
`silence`, `connect` and `switch` give the commands for it, in that order.

| Subject | Rule |
|---|---|
| Outputs | Analogue, something attached, labelled line out, speaker or headphones. Of several, the first by association and sequence |
| Converter | Analogue, stereo, 48 kHz and 16 bit |
| Way | Shortest, at most six parts; each part is looked at once, so loops end |
| Connection list | At most 16 inputs, ranges written out; a wrong list is no list. Long-form lists are not read |
| Amplifiers | 0 dB, never above. Every other input of a mixer is muted; a mixer that cannot do that is no way |
| Other parts | Pins off, with their input and microphone voltage; output converters without a stream. Outputs and converters are read back, input pins are not. `Map` never gives an input converter a stream |
| Mute | The converter gets no stream, which is read back, and the pin goes off |

Not supported by the map: HDMI, DisplayPort and S/PDIF, codecs with more than 127 nodes, and codecs
that need settings of their maker.

## Playback

`card::Card` is the whole card for one caller: `tick` starts it, explores the codecs and then
watches it; `open`, `submit`, `close` and `stop` do the rest. One `tick` asks at most two
questions, one after the other, and never waits. The search for a way over a codec made to be
slow took 0.18 ms in one tick on the development computer. The card is about 7 KiB, so it belongs in
a fixed place and not on a small stack. `stream` holds the output stream below it.

| Subject | Rule |
|---|---|
| Sound | 48 kHz, 16 bit, stereo, in periods of 480 frames. At most four wait; a fifth is refused, not dropped |
| Ring | Eight periods, so that the controller never reaches the end. Each is silenced after it played, and new sound never goes where the controller already fetches |
| Late caller | Silence, then whole periods again. After 60 ms without a look everything that waited is dropped, because the position could have passed the ring. Without any look the ring repeats what was queued, until the next look |
| Fault | No position for 100 ms, a stream that stops by itself, a faulty list or a position outside the ring ends the use of the card. The stream goes off with the error, and the caller follows with `stop` |
| Choice | A plug that the codec sees comes first: headphones, then line out. Without one the speaker, then any other output |
| Headphones | Only named as such when their plug is seen. Only the first headphone output and the first line out of a codec are known. If the first plug that is seen does not work, there is no output instead of another one |
| Plug in or out | Looked at twice a second while sound plays. Any change ends the sound; it never moves by itself to another output |
| `close`, `stop` | The stream goes off and reads as off, then its sound is wiped. `stop` also takes bus mastering away |
| `cut` | For a kernel that stops: stream and bus mastering off in two writes, without a check and without the state of the driver |

There is no volume here: the caller changes samples, because amplifiers of codecs differ.

## Verification commands

Use the repository's Rust pin and normal SSD admission. The standalone host
checks do not start QEMU:

```sh
cargo +1.101.0 test --locked --manifest-path drivers/hda/Cargo.toml
cargo +1.101.0 clippy --locked --manifest-path drivers/hda/Cargo.toml --all-targets -- -D warnings
cargo +1.101.0 fmt --manifest-path drivers/hda/Cargo.toml -- --check
cargo +1.101.0 build --locked --manifest-path drivers/hda/Cargo.toml --release --target x86_64-unknown-none
cargo +1.101.0 build --locked --manifest-path drivers/hda/Cargo.toml --release --target aarch64-unknown-none
```

The explicitly ignored qtest uses a synthetic ICH9 HDA function and codec, CPUs
stopped or halted before firmware executes, private RAM and no sound device of the host. It has
no disk, network, host audio or passthrough. Run it serially only after shared
test-window and SSD admission:

```sh
cargo +1.101.0 test --locked --manifest-path drivers/hda/Cargo.toml --test qemu -- --ignored --nocapture --test-threads=1
```

Its contract is take-over from the initial state and again with both rings and a
stream left on, codec discovery, the codec map with one route, command/response
wrapping, external memory canaries and stop readbacks. The emulated codec has one
converter and one output pin, which cannot be turned off; so other routes are shown
only on written-out and random codecs in `tests/codec.rs`.

A second test plays two parts of two seconds and compares the recording of QEMU with them:
every frame is equal, in order and complete; silence between them is not counted. `tests/card.rs` shows plugs, faults, late callers
and several outputs on a controller and a codec of our own making.

It does not demonstrate a native guest, real firmware, production DMA isolation
or physical hardware operation. Compilation for AArch64 is portability
evidence only. Existing product and physical holds remain unchanged.
