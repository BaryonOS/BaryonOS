# ADR-FIRST-INSTALL-RECOVERY-20261228 — Recovery before first registration completes

**Status:** Proposed. Implements the first-installation requirement of
ADR-B03-RECOVERY-SLOTS-20261222 within the existing TEST signing and registration
contracts. No physical deployment or production trust chain is accepted here.

## Context

An installed disk contained a release in A but no recovery source or recovery slot.
The loader installed recovery only when an update trial or floor raise required it.
Loss of A before such an update therefore left no independent recovery image.

**Decision:**

1. The installer copies the recovery inbox as a fifth authenticated medium piece,
   between the release inbox and the store-header copy. The signed role-4 proof
   covers the exact expanded byte sequence. The loader independently verifies the
   role-2 manifest, loadable image and a version at least that of the release before
   issuing an installation token. Release and installer roles cannot substitute.
2. The copied source remains in the target recovery inbox. Both recovery slots are
   initially zero; neither the installer service nor a host fixture populates them.
   The medium record retains its shape and offsets, with its exact payload count
   increased to 196640 sectors. A separate retained padding page permits aligned
   firmware reads of every valid range; it is not part of the authenticated payload.
3. During authenticated first registration, after the final TPM anchor proof and
   before removing `PENDING`, the loader requires a fully verified recovery slot at
   `max(registration.minimum, MIN_RECOVERY_VERSION)`. It preserves a suitable existing
   copy or uses the existing recovery-install operation: verify the inbox, write and
   flush the image, write and flush the manifest, then read and verify the whole slot.
4. Failure stops registration with `PENDING` retained. An unreadable recovery slot
   is uncertain, not empty: it stops provisioning before a replacement write.
   A cut after either write is
   retried at the next boot. A qualifying copy is reused without another disk write.
   Existing release, TPM identity, token and floor checks remain required. Preview
   and cancellation perform none of these writes. Ordinary registered boots do not
   introduce a new background recovery-repair operation.
5. The update-service grant still ends before the recovery slots. Only the loader
   writes them. No additional application, kernel or service permission is granted.

**Amendment of 30 December 2026 (Builder workstream):** the last sentence of item 4 is
replaced for a computer that completed its registration. The loader may restore a missing
recovery image from the recovery inbox, under the conditions of item 10 of
ADR-B03-RECOVERY-SLOTS-20261222. During registration item 4 stays as it is.

## Verification requirements

Preserve classification of complete, interrupted and foreign installations. Test
the medium hash and copy mapping, wrong roles, damaged or missing recovery and low
versions. Verify image/manifest cuts, retained pending registration and subsequent
successful retry. After an ordinary installation and cold saves, damage A on a
disposable copy and boot recovery without the medium, with exact disk-write and
firmware/TPM checks. Host tests and VM results remain separate evidence levels.

**Rollback:**

Revert the producer and consumer changes together. An older installation medium
keeps its own loader and kernel. No in-place conversion of an installed store is
introduced. Reverting the first-registration requirement leaves the original
missing-recovery limitation; it must not be reported as satisfying recovery.
