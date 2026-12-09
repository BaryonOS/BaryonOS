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
   the next free extension offset: 272 on the default profile, after the ACPI
   handoff (192, 64 bytes) and the firmware facts (256, 16 bytes); the legacy
   profile uses 256 for SMP information, so B chooses the final offset. Fields
   (32 bytes): magic `NOSFLOR\0`, version 1, size, state (captured /
   unavailable / rejected), three reserved bytes, `effective_floor: u64`,
   `booted_version: u64`. Reserved bytes are zero.
   `effective_floor` is the floor the loader enforced for this boot: under
   ADR-049 the raised value; under REL-05 option A the last confirmed floor,
   never a pending version. A read or size error gives state rejected; the
   loader's own boot decision is unchanged.
2. **Kernel (K).** Before the first ring-3 process starts, the kernel
   validates magic, version, size, state and zero reserved bytes, and copies
   the two values into kernel-owned memory once. A missing or invalid record
   becomes "floor unknown". The `BootInfo` page is never mapped into user
   space, and no system call sets or changes the value.
3. **Kernel to service.** The kernel gives the destination service the value
   read-only at service start, in the grant that starts the service, not on a
   lane that another process can write. Only services that need it receive
   it (destination; the update service if B wants it).
4. **Service (S).** One helper: the upgrade is allowed only when the build is
   an activating build, the floor is known, and `effective_floor >=
   GUARD_BUILD`. `GUARD_BUILD` is a constant in the service, recorded once in
   the release notes of the guard build. Every other case keeps SEAL on v1.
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
| state unavailable or rejected with a non-zero floor field | floor unknown; the field is ignored |
| record absent (older loader, extension area zero) | floor unknown |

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
| corrupted record in the `BootInfo` page | kernel reports floor unknown; upgrade disabled |
| a ring-3 process tries to read the `BootInfo` page or to set the floor | fault or refusal; value unchanged |
| REL-05 option A: pending version above guard, confirmed floor below | upgrade disabled until the confirmed floor reaches guard |

## 6. Open items

- B: confirm the extension offset and the `effective_floor` semantics for
  ADR-049 and REL-05 option A.
- K: name the start-time grant that carries boot facts to a service.
- B-965-2 and B-965-3 stay open as recorded in the activation note.
- Not run: everything; this is a design note.
