# Download portal (FR-A05 interim)

A clearly labelled download portal for the Friday image. It is **not a
browser**: it fetches one plain `http://` address through the bounded
`services/net-fetch` client and offers to save the result in Bestanden / Files,
but it never parses, renders or runs what it fetched. Every frame shows the
"Geen browser" label. The UI is Dutch.

## Behaviour

- The address field starts at `http://` and accepts ASCII URL characters from
  a US layout. An `https://` address is refused with a visible message and is
  never downgraded to `http://`; an invalid address is refused as well.
- Enter, or the button, fetches. The body is saved only after a second,
  explicit choice, and "Opgeslagen" appears only after the save step reports
  success. Escape cancels a fetch or discards a held body. Once a save has
  been submitted, the portal waits for the result. Enter and Escape key
  repeats never start or cancel an operation.
- Redirects are reported, never followed. The fetch limit is 63 KiB, below the 64,896-byte limit of one sealed volume object.
- The library never receives fetched bytes; it sees counts and outcomes only.

## Authority

The native shell receives only the calculator slot grants: control, registry,
surface and input. It has no NET1 session and no save portal, so a fetch
request ends with the visible "no network right" message. The NET1
destination grant (reviewed by B) and the save step into Bestanden / Files
(owned by S) are separate, reviewed steps; the library already maps their
outcomes.

## Commands

```bash
cargo +1.100.0 test --manifest-path sdk/examples/download-portal/Cargo.toml --locked
python3 -B sdk/examples/download-portal/build.py
NOS_FORMAT_APP=download-portal python3 -B tools/build.py --kernel-feature native-window-session-probe
python3 -B tools/run_download_portal.py --smoke
```

The runner compares the slot body with host frames of the same library
(`tests/native_frame.rs`): the labelled empty form, then, after F6, typed keys
and Enter, the no-network refusal; then F10 and raw QEMU exit 33. It shows
native delivery of input and pixels, not independent drawing correctness.

The native build sets its own encoded Rust flags for the linker script and
the two B04 path remaps. Caller flags do not override the reviewed profile.

## Not yet done

No NET1 grant, no real fetch on native, no save into Bestanden / Files, no
HTTPS, no high-contrast mode and no human UI test. The app runs in place of
the calculator, not in a slot of its own.
