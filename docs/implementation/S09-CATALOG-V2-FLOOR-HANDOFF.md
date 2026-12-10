# S09 catalog v2: anti-rollback floor handoff for the A1 gate

Status: design proposal for B review (B-965-1). No code exists. Owners: B
(loader, update policy, `boot-protocol`), K (kernel), S (destination
consumer).

## 1. Purpose

Activation precondition A1 of
[S09-CATALOG-V2-UPGRADE-ACTIVATION.md](S09-CATALOG-V2-UPGRADE-ACTIVATION.md)
lets the destination service run the catalog v1 to v2 upgrade only when the
device's effective anti-rollback floor is at or above the guard build. The
service has no trusted source for that floor today. This note defines one
path, loader to kernel to service, and the tests that must fail closed.

## 2. Current state on `main`

- The loader reads the floor from a non-volatile UEFI variable before
  `ExitBootServices` (`boot/loader/src/signed.rs`, `floor`). An absent
  variable reads as floor 0. After the selected slot verifies, the loader
  raises the floor to that slot's version (ADR-049, `raise_floor`).
- The kernel receives a `BootInfo` page. A precedent for a bounded,
  versioned extension in that page exists: the ACPI handoff
  (`crates/boot-protocol/src/acpi.rs`, offset 192, 64 bytes, states
  captured / unavailable / rejected) and the firmware facts
  (`crates/boot-protocol/src/firmware.rs`, offset 256, 16 bytes).
- No floor value reaches the kernel or any ring-3 service.

## 3. Proposed path

1. **Loader (B).** After the floor decision for the selected slot, the
   loader writes a `FloorHandoff` record into the retained `BootInfo` page at
   one extension offset constant that B fixes in the `boot-protocol` PR. It is
   valid on both profiles and overlaps no existing extension: on the default
   profile graphics at 128, the ACPI handoff at 192 (64 bytes) and the
   firmware facts at 256 (16 bytes); on the legacy profile the SMP extension
   at 192 and the SMP information at 256 plus its size. 272 alone is not
   acceptable because it lies inside the legacy SMP information (256..312).
   `FLOOR_OFFSET` and `FLOOR_SIZE` are defined once in `boot-protocol` (for
   example 320, 8-byte aligned); const asserts check them against every
   existing extension and `FLOOR_OFFSET + FLOOR_SIZE <= PAGE_SIZE`
   (B-979-3, K-979-1). The loader zeroes the whole `BootInfo` page, so an
   older loader's page reads as an absent record; B confirms this with a host
   test (K-979-2). Fields (32 bytes):
   magic `NOSFLOR\0`, version 1, size, state (captured / unavailable /
   rejected), three reserved bytes, `effective_floor: u64`,
   `booted_version: u64`. Reserved bytes are zero.
   Both values are integers in the loader's anti-rollback domain, the slot
   version the loader compares, not display versions (B-979-4).
   `effective_floor` is the floor the loader enforced for this boot: under
   ADR-049 the raised value; under REL-05 option A the last confirmed floor,
   never a pending version. The record is written only after this boot's
   `FLOOR_WRITE` succeeded (`raise_floor` already stops the boot on a write
   failure) and carries the value that was written (B-979-1). Residual risk,
   unchanged from ADR-049: firmware that reports success without persisting.
   An absent floor variable is state captured with floor 0, as the loader
   reads it under ADR-049; unavailable is reserved for profiles without the
   signed-slot floor path. Both disable the upgrade (B-979-5). A read or size
   error gives state rejected; the loader's own boot decision is unchanged.
2. **Kernel (K).** On the bootstrap processor, before any application
   processor or ring-3 process starts, the kernel copies the 32 bytes into a
   local buffer and validates the copy, not the page. It accepts only an exact
   match: magic `NOSFLOR\0`, version 1, size 32, a known state and zero
   reserved bytes, so both loader/kernel skew directions fail closed. It also
   rejects a non-captured state with non-zero value fields, and a captured
   record with `effective_floor > booted_version` (B-979-2, K-979-2). The
   result is stored once in a write-once kernel static,
   `Unknown | Known { floor, booted }` (K-979-3). A missing or invalid record
   becomes "floor unknown". The `BootInfo` page is never mapped into user
   space, and no system call sets or changes the value.
3. **Kernel to service.** At process construction, before the first
   schedule, the kernel writes a `NOSFLOR1` startup record (state, floor,
   booted version) from the kernel static into the destination service's own
   startup data page with `put` (`kernel/src/m2/m3/system.rs`; precedent: the
   key service's `NOSRNG01` record). That page is the service's own writable
   data page, not a read-only mapping: it is written only by the kernel at
   start and by the service itself, and no other process can write it. A
   service restart rewrites the record from the same static; it is never
   carried over. There is no IPC path. For now only the destination service
   receives it; the update service does not need it (B-979-6, K-979-4).
4. **Service (S).** One helper: the upgrade is allowed only when the build is
   an activating build, the floor is known, and `effective_floor >=
   GUARD_BUILD`. The helper reads the startup record once at start, before it
   handles any IPC, and never re-reads the page. `GUARD_BUILD` is a constant in the service in the loader's
   anti-rollback domain; the guard build's release record states it. Every other case keeps SEAL on v1.
   No store record, wire field, portal or app input reaches the helper.

## 4. Trust and limits

- The floor has the same integrity as the loader's own enforcement: a
  non-volatile UEFI variable without authenticated-write attributes. Lowering
  it disables the upgrade (fail closed). Raising it unlocks the upgrade, but
  the same raised floor also stops every lower slot and release from
  starting, which is exactly the protection A1 needs. An attacker who can
  write firmware variables can already defeat ADR-049; this path adds no new
  capability.
- The floor is per device. It says nothing about other devices that can
  mount the same destination (B-965-3, still open), nor about recovery or
  installer images started outside this loader path (B-965-2, still open).
  Those images either carry the I1 guard or mount destinations read-only.
- Under REL-05 option A the upgrade waits one boot after health
  confirmation, because the handoff carries the confirmed floor only.

## 5. Negative tests

Host, `boot-protocol`:

| Case | Expected |
|---|---|
| wrong magic, version or size | rejected, floor unknown |
| unknown state value | rejected |
| non-zero reserved bytes | rejected |
| state not captured with a non-zero value field | rejected, floor unknown |
| captured with `effective_floor > booted_version` | rejected, floor unknown |
| record absent (older loader, extension area zero) | floor unknown |
| `FloorHandoff` offset against every extension of both profiles | no overlap |

Host, destination service gate:

| Case | Expected |
|---|---|
| floor unknown | upgrade disabled; SEAL on v1 writes v1 |
| floor = guard − 1 | upgrade disabled |
| floor = guard and floor = guard + 1 | upgrade runs (activating build only) |
| floor at guard, non-activating build | upgrade disabled (W2 default-off holds) |
| a floor-like value in a store record, BIND or other wire field | ignored; the helper has no such input |

Kernel and native (QEMU, after implementation):

| Case | Expected |
|---|---|
| floor variable absent | floor 0 handed off; upgrade disabled |
| floor variable at guard | upgrade runs once; a second SEAL does not repeat UPGRADE |
| floor variable with a wrong size | loader stops the boot as today; no handoff is used |
| `FLOOR_WRITE` fails | loader stops the boot as today; no record is written |
| corrupted record in the `BootInfo` page | kernel reports floor unknown; upgrade disabled |
| a ring-3 process tries to read the `BootInfo` page or to set the floor | fault or refusal; value unchanged |
| a fixture flips a record byte in the `BootInfo` page after the kernel copy | the destination's startup record keeps the copied value |
| a service that is not named | no `NOSFLOR1` record; that offset stays zero |
| destination restart | the rewritten record equals the boot-time copy |
| REL-05 option A: pending version above guard, confirmed floor below | upgrade disabled until the confirmed floor reaches guard |

## 6. Open items

- B: answered in review c7551966801 (B-979-1 to B-979-6, folded in above);
  B fixes the offset value in the `boot-protocol` PR.
- K: answered in review c7551985022 (K-979-1 to K-979-5, folded in above).
  Order: B fixes the offset and semantics in the `boot-protocol` PR; then K
  implements validation, copy and the startup record as its own small PR.
- B-965-2 and B-965-3 stay open as recorded in the activation note.
- Not run: everything; this is a design note.
