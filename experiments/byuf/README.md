# Baryon Universal Format 1.1.0-rc.1

Offline reference and experiments. See the [release contract](../../docs/implementation/BYUF.md). See [measurements](REPORT.md) and [wire format](BYUF.md). All inputs are synthetic. No network service, upload, production key, OS installer or release action is part of this package.

The profiles in this package describe the host reference. The
[SDK binding](../../docs/implementation/BYUF.md#current-interfaces-and-limits)
uses three independent role slots and an external volume revision.
A host vault and an SDK broker cannot be substituted for each other.

## Choose a profile

- Mutable PRV1 keeps targeted updates and an external trusted revision. Use the existing `pack`, `parity`, `update`, `search`, `verify` and `recover` commands in a dedicated local test directory. Its host vault is a temporary model on /dev/shm. Losing the vault without separate recovery records loses the project.
- Immutable BYUF1.1S is the independent copy for transport, offline recovery and key rotation. It is freshly built from project parts. Replacing a table in the mutable original does not update an existing copy. Produce a new copy for a new revision. Both use the same Rust reader for the underlying project blocks.

## Offline verification

Run from this directory in a fresh checkout. Use Rust 1.100.0 with fmt,
clippy, the x86_64-unknown-none target and a populated locked Cargo cache.
The comparison uses a C compiler for zstd. Host checks require Linux,
tar, cmp, Python 3.14 with Construct (or the local baryon-formats
environment), b3sum, prlimit and /dev/shm. Use synthetic data only.

```sh
bash verify.sh
cd work
```

The script refuses an existing staging directory. It keeps checked-in evidence
intact and places the generated inputs, host binary, cases and new CSV files
under `work/`. Run the following example there. `transfer.py` exercises
separate sender and receiver processes, rotation, rejection and byte-exact
repairs. `restart.py` exercises the mutable profile. Keys are ephemeral test
inputs. Never print them or pass them on the command line.

## Portable commands

The host executable is `host/target/release/byuf`. A trusted caller supplies one raw random 32-byte PSK via private standard input. For rotation provide the old 32-byte key followed by a fresh independent 32-byte key. There is no password option. The example below keeps the random test key in one supervisor process. Each Rust command runs separately. The temporary example becomes unreadable when this supervisor exits.

```python
import os, subprocess, tempfile
from pathlib import Path
with tempfile.TemporaryDirectory() as d:
    key = os.urandom(32)
    project = Path(d) / "field.byuf"
    for op, arg in [("seal", "inputs/small"), ("read", "-"), ("search", "-"), ("verify", "-")]:
        subprocess.run(["host/target/release/byuf", "snapshot-" + op, project, arg],
                       input=key, check=True)
```

The remaining commands are `snapshot-rotate SOURCE NEWFILE`, `snapshot-repair SOURCE NEWFILE` and `snapshot-export SOURCE NEWDIRECTORY`. All work with owner-only, new destinations. Export writes cleartext intentionally. Use a trusted directory and remove partial exports after any error. Exit 2 means rejection. Keep the original until the result and an independent backup have been checked. The library takes an optional trusted checkpoint. The demonstration CLI has no independent freshness service and accepts valid previous snapshots with their original keys. Replacing a key does not erase existing copies. No OS-level user isolation is inferred from host-side API checks.

## Reproduce the guest evidence

Use an isolated disposable worktree for each experiment. No patch below
is part of an ordinary SDK build. Preserve the active product profiles.

1. Apply [image-probe.patch](guest/image-probe.patch) at
   `a7299e15593a8ebb4d79e63dc26f7dd04e69b18f` to recreate the tree of the
   original experiment `6c0f679`. It includes a synthetic encrypted fixture
   and public test vector. In that worktree run
   `python3 -B tools/build.py --kernel-feature native-system-images`
   and `python3 -B tools/run_images.py`. From the host replay directory
   (`work/`) run `python3 -B check_guest.py PATH_TO_RUN_DIRECTORY`.
2. [files.patch](guest/files.patch) preserves the Files routing changes from
   the integration experiment relative to `a9888ca95bbc80a53565f838cf25fa57878ec36d`.
   They require the SDK here. Check applicability against the current UI
   before use. In a separate checkout with those changes, run
   `cargo run --offline --locked --release` from `guest/fixture/` once to
   generate fresh synthetic sectors. From the repository root run
   `python3 -B tools/build.py --kernel-feature native-system-materiaal-probe`
   followed by
   `python3 -B experiments/byuf/guest/files_probe.py`.
   The observation tests refusal to open protected bytes as text.
3. [keylock_probe.py](guest/keylock_probe.py) accepts a local trusted
   window-session run directory under `build/run/` as its sole argument.
   Run from the repository root with assertions enabled. It validates
   recorded inputs, starts a new disposable image and delays F10 until
   after volume mount. It exercises system shutdown independently of BYUF.

The [archive](archive/README.md) retains earlier source and compatibility
cases. No prototype is a fallback parser for an encrypted project.
