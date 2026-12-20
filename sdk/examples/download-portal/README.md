# Download portal (FR-A05 interim)

The download portal requests one plain `http://` address through the bounded
`services/net-fetch` client and offers to save the result to Files. It never
parses, displays or runs the downloaded content. Every frame carries the
"Not a browser" label.

English is the default. The `locale-nl` feature selects Dutch for both visible
text and accessibility labels through the shared graphics locale. Addresses
and HTTP status codes stay unchanged.

## Behaviour

- The address field starts at `http://` and accepts ASCII URL characters from
  a US layout. An `https://` address is refused with a visible message and is
  never downgraded to `http://`. Invalid addresses are also refused.
- Enter or **Fetch** requests the file. Saving requires a separate **Save to
  Files** action. "Saved to Files" appears only after the save step reports
  success. Escape cancels a fetch or discards a held body. Once a save has
  been submitted, the portal waits for the result. Enter and Escape key
  repeats never start or cancel an operation.
- Redirects are reported, never followed. The fetch limit is 63 KiB, below the 64,896-byte limit of one sealed volume object.
- The library receives only byte counts and outcomes.

## Authority

The native shell receives only the calculator slot grants for control, registry,
surface and input. It has no NET1 session and no save portal. A valid fetch
request therefore displays "This app has no network permission for this
address." The NET1 destination grant (B review) and the save step into Files
(owned by S) require separate review. The library already maps their outcomes.

## Commands

```bash
cargo +1.100.0 test --manifest-path sdk/examples/download-portal/Cargo.toml --locked
cargo +1.100.0 test --manifest-path sdk/examples/download-portal/Cargo.toml --locked --features locale-nl
python3 -B sdk/examples/download-portal/build.py
NOS_FORMAT_APP=download-portal python3 -B tools/build.py --kernel-feature native-window-session-probe
python3 -B tools/run_download_portal.py --smoke
```

The runner compares the default English slot with host frames from
`tests/native_frame.rs`. It checks the initial form and the refusal after F6,
typing and Enter, then expects F10 and raw QEMU exit 33. This checks native
input and pixel delivery. Host tests separately check the typed address
and each language's refusal against fixed pixel fingerprints. They also
exercise the high-contrast palette through the system appearance event.

The native build sets its own encoded Rust flags for the linker script and
the two B04 path remaps. Caller flags do not override the reviewed profile.

## Not yet done

The native app still lacks a NET1 grant, real fetching, saving to Files,
HTTPS and a dedicated slot. It occupies the calculator slot. Human UI testing
is pending.
