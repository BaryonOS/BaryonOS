# Cold HDA codec discovery

This component executes typed `GET_PARAMETER` commands through an HDA
controller's CORB/RIRB rings. It is an initial controller component for future
PC audio support. It does not configure audio routes, play or capture audio,
integrate with the product kernel, or establish physical compatibility.

The protocol reference is the [Intel High Definition Audio Specification,
revision 1.0a, 17 June 2010](https://intel.com/content/dam/www/public/us/en/documents/product-specifications/high-definition-audio-specification.pdf),
particularly sections 3.3, 4.2–4.4 and 7.1–7.3. The retained specification has
SHA-256 `5974a446d914273a9d67dc1814ed26562197b4a40171361f8ca89128e2d2d78e`.

## Ownership and mutations

`GET_PARAMETER` reads codec information. Controller initialization is **not
hardware read-only**: PCI command, reset, register and ring updates require
separate caller authority.

The trusted `Access` adapter must represent exclusive ownership of the exact
PCI function and mapped registers, two disjoint coherent pinned ring pages,
and a stable ownership generation. Numeric addresses and `Layout` validation
do not grant any of these rights. `owned()` is a trusted caller check, not an
independent authorization mechanism. The caller also supplies a monotonic
microsecond clock and bounded per-operation time/poll budgets; these are not
universal hardware timing or performance guarantees.

The entry contract requires a cold controller on which neither firmware nor a
guest has executed. Register defaults alone cannot prove that history. Bus
mastering, an already deasserted reset (`CRST=1`), CORB/RIRB DMA, any running
stream, position reporting or flush control are refused before configuration
or ring mutation.
There is no takeover or reset bypass for a previously active controller.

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

Only one command may be pending. Direct node IDs, codec addresses, supported
ring sizes, register extents, address width, pointers and solicited response
identity are checked. Unsolicited responses and audio streams remain disabled.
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
stopped before firmware executes, private RAM and a null audio backend. It has
no disk, network, host audio or passthrough. Run it serially only after shared
test-window and SSD admission:

```sh
cargo +1.101.0 test --locked --manifest-path drivers/hda/Cargo.toml --test qemu -- --ignored --nocapture --test-threads=1
```

Its contract is codec discovery, command/response wrapping, external memory
canaries, stop readbacks and refusal of a non-cold controller without mutation.
It does not demonstrate a native guest, firmware ownership transfer, production
DMA isolation, playback, capture or physical hardware operation. Compilation
for AArch64 is portability evidence only. Existing product and physical holds
remain unchanged.
