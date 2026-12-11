# A02 item (4) — native installer service and persistent store adapter (design proposal)

**Status:** design proposal, 9 December 2026, Specialist A. No code, no
evidence and no change to A02 acceptance or the score. Implementation starts
only after B gives GO on Q1–Q4, and after K, S09 and CI answer Q5–Q7 for the
slices that need them.

**Scope:** A02 remaining item (4) in `docs/progress.json`: "native installer
service and persistent store adapter with install/remove/update QEMU cases".
Items (1) multi-source registry, (2) the AppSources anchor domain, (3) the
one-shot `AuthorizedImage` launch, (5) the "installation grants nothing"
negative QEMU tests and (6) independent verification are separate. This
document only names the seams where it meets them.

## 1. Starting point on `main` (`35b2c3ca`)

- `sdk/app-management` has host models for the complete installer:
  `InstallCatalog<N>` (two-phase, epoch- and generation-bound),
  `InstallTransaction` (sequential 4 KiB chunks, commit after the exact length
  and digest), the A/B `journal` over the `JournalMedia` trait (SHA-256
  framed slots, highest valid generation wins, ambiguity fails closed) and
  `installer::Installer<N>`, which composes them. Store and media are
  fakes. See [APP-PACKAGES.md](APP-PACKAGES.md).
- `crates/artifact-store-core` defines the read side (`ArtifactStore`, opaque
  epoch-bound handles, bounded 4 KiB reads).
- The native document volume (`services/volume`) has 2 domains of 8 objects,
  at most 64 KiB per object and 256 KiB in total. Domain 2 is reserved for the
  S09/B02 freshness anchor. It is not an artifact store: the format would
  need to change, and app ELFs can exceed 64 KiB.
- The kernel can scope a block device to a sector range
  (`capability-core::BlockScope`/`BlockAuthorization`). S09 has an approved
  TEST-only second virtual disk fixture
  ([S09-DUAL-DISK-FIXTURE-REQUEST.md](S09-DUAL-DISK-FIXTURE-REQUEST.md)).

## 2. Invariants

1. **Installation grants nothing.** Catalogue entries, artifact slots and
   installer replies carry no capability. The installer holds no file, NAS,
   network or admin capability, and no app receives one from it.
2. **All or nothing.** After any power cut, a cold mount shows exactly the
   catalogue of the last completed journal commit. Every artifact referenced
   by that catalogue reads back byte for byte with its committed length and
   SHA-256. A partial artifact is never referenced.
3. **Immutable artifacts.** A committed artifact slot is never written again
   while any recovered catalogue entry references it. A slot becomes reusable
   only when the recovered catalogue no longer references it and the
   installer holds no open read handle on it.
4. **Removal is not erasure of user data.** Removing or updating a package
   touches only installer-owned sectors. User documents in the document volume
   stay unchanged.
5. **Fail closed.** A media error, an ambiguous journal, a referenced slot
   whose header or digest does not match, or a store `Unknown` latches the
   installer as indeterminate until a successful recovery. Lookups fail
   during that time, and no substitute or older state is served.
6. **One caller class.** Only the holder of the installer endpoint's SEND
   capability can mutate the catalogue. The kernel sender identity is bound
   to `caller`, `request_id` and the service epoch, as the host model already
   requires.

### 2.1 Storage rule for installed apps (P, #592 c7581342415)

P's rule for FR-A11/FR-A12 adds no storage format. R1–R3 apply to the Friday
candidate; R4–R6 are the target rule for the first app with private data and
remain open.

| Rule | Content | Evidence today |
|---|---|---|
| R1 | Package artifacts and the catalogue live only in the installer's own sector range (option B). They never go in the document volume, and `services/volume` gets no new domain. | Host: `block::tests::sectors_past_the_installer_range_stay_byte_identical` |
| R2 | Install, update and remove touch only installer-owned sectors. User documents stay byte-identical; the native check is the document-volume image hash before and after (`remove` case, section 6). | Host: the same test hashes every sector past the range after format, after install–update–remove, in every power-cut image and after recovery. Native: not run (S2/S3 open) |
| R3 | An installed app gets no persistent private-data grant, so there is no app data to place. Remove means package plus catalogue entry, nothing more. No "also delete app data" option exists while no app data exists. | Host: `protocol::tests::remove_carries_no_data_erase_option` (every reserved byte, an extra byte and an attached capability are refused). No UI offers such an option |
| R4–R6 | Keep data on remove by default, erase only by an explicit choice in S's trusted dialog as a separate transaction after the remove commit; a cut between the remove commit and the erase leaves the data intact, and a reinstall from the same source and publisher may reattach it, any other may not (R4). Update keeps data under the same app identity, with old task rights revoked; the OS does not migrate the app's data format, and a downgrade or a change of source is not an update (R5). Data stays under the user's key; a NAS administrator never gets read access (R6). | Open: design and host model by P; no native erase path before the Friday candidate |

## 3. Options for the persistent medium

| Option | Summary | Verdict |
|---|---|---|
| A. New volume domain | Add an installer domain to `services/volume` | Rejected: on-disk format change in an S09-owned service, 64 KiB object cap and 256 KiB total |
| B. Installer-owned sector range | A ring-3 installer service gets one `BlockAuthorization` over a dedicated sector range on a TEST disk, and implements `JournalMedia` and `ArtifactStore` itself | **Proposed** |
| C. Generic artifact-store service | A shared store service for apps, models and updates | Deferred: no second consumer is ready; B can later be split into C without a format change to the journal |

Option B keeps the format inside A-owned code, needs no change to the document
volume, and reuses the host models unchanged behind two adapters.

## 4. Layout of the installer range (option B)

All offsets are sectors relative to the `BlockScope`; sector = 512 bytes.

| Region | Sectors | Content |
|---|---|---|
| Superblock | 1 | Magic `NOSAPPS1`, version, slot count `S`, slot size, journal slot length, SHA-256 of these fields. Written once by a TEST-only formatter; `open` never formats (same rule as `Installer::open`). |
| Journal A, journal B | 2 × `ceil(slot_len(N)/512)` | The existing `journal` slots, unchanged. |
| Artifact slots 0..S | `S` × (1 + data sectors) | One header sector (artifact id, immutable generation, length, SHA-256, header digest), then the data. |

The proposed TEST profile uses `N = 4` catalogue entries and `S = 6`
artifact slots of 256 KiB. That is enough for two installed apps, one
concurrent update and one spare slot for the cut cases. These are TEST
bounds, not product limits.

**Store generation.** Each artifact commit takes `max(header generations seen
at recovery, journal generation) + 1`. Generations only rise within one
medium. Replacement of the whole medium with an older valid copy is **not**
detected. That needs a platform monotonic counter (B02 anchor), and this
proposal does not claim it.

**Recovery rule.** On `open`: verify the superblock, run
`journal::recover_into`, then rebuild the free set as "all slots minus the
slots referenced by the recovered catalogue". For every referenced slot, check
the header against the entry's `ArtifactRef`, length and digest, then rehash
the data. Any mismatch is `Corrupt` and fails closed. An unreferenced slot is
free whatever its header says. An orphan from a cut during staging therefore
needs no special case.

## 5. Native components

| Component | Proposed location | Owner |
|---|---|---|
| `BlockMedia` trait plus `JournalMedia`, `ArtifactWriter` and `ArtifactStore` adapters over it, with a host fake disk that injects cuts at every sector write and flush | `sdk/app-management/src/block.rs` (new) | A |
| `app-installer` ring-3 service: composes `Installer<N>`, serves the existing app-management protocol (`INSTALL_BEGIN`, `INSTALL_CHUNK`, `INSTALL_COMMIT`, `UPDATE_BEGIN`, `REMOVE`, `CANCEL`, `RESULT`) on one endpoint. `LAUNCH` stays refused until item (3). The protocol has no lookup operation and this design adds none; in the TEST profile the service prints its own `Installer::lookup` result as a marker | `sdk/examples/app-installer/` (new) | A |
| TEST fixture client that drives the cases and prints markers | same crate, second binary | A |
| Host disk oracle that parses superblock, journal slots and slot headers from the QEMU image | `tools/app_install_disk.py`, `tests/test_app_install_disk.py` (new) | A |
| Runner pairing the build profile with QEMU and the oracle | `tools/run_app_install.py` (new) | A |
| Kernel features, manifest wiring, block-device scope for the second disk | `kernel/Cargo.toml`, manifest | K (Q5) |
| Build profile line | `tools/build.py` | lead/K (Q5) |
| Hosted job | `.github/workflows/` | CI (Q7) |

**Service epoch.** `Installer::open` requires a non-zero epoch, and
`InstallCatalog::restart` requires a strictly larger one. The epoch is never
persisted: `journal::recover_into` reconciles the recovered entries under the
caller's current epoch, and no handle, client or pending intent survives a
reboot. The epoch therefore needs to be unique only within one boot. The
proposed source reuses the m5 block-service precedent on `main`
(`kernel/src/m2/m3/m5.rs`): the kernel writes `service_epoch` into the spawn
bootstrap page, starting at 1 on each boot, and increments it with
`checked_add(1)` before every restart. This needs no entropy draw and no new
syscall (Q3).

Package verification uses `SourceRegistry::verify_executable` as on the host.
Until item (2) delivers B's AppSources domain and grant, the TEST profile
compiles in one labelled TEST publisher key (the host fixture of #650). This
profile is not a product trust root (Q2).

## 6. QEMU cases

Each case is one kernel feature and one `CASE` marker. The runner checks raw
exit 33 and the exact markers. The host oracle checks the image independently.

| Case | Parent image | Shows | Host oracle |
|---|---|---|---|
| `install` | fresh, formatted by the TEST formatter | Install TEST package P v1; lookup returns it; artifact reads back with the right digest | Journal generation 1, one entry, the referenced slot's bytes equal the fixture |
| `install-recover` | `install`, cold boot | Same lookup and digest after a cold boot | Image SHA-256 unchanged by recovery |
| `update` | `install-recover` | P v2 replaces v1; v1 slot released after the journal commit | One entry at v2; v1 slot unreferenced |
| `remove` | `update` | P removed; slot free; a document-volume object on the same run unchanged | No entry; document volume image hash unchanged |
| `cut-stage` | `install-recover` | Real kill (raw `-9`) during the v2 chunk writes | Next case checks |
| `recover-cut-stage` | `cut-stage` | Catalogue still at v1, readable; orphan slot free | Exactly the v1 state |
| `cut-journal` | `install-recover` | Real kill during the journal slot write of the v2 commit | Next case checks |
| `recover-cut-journal` | `cut-journal` | Exactly v1 or exactly v2, never a mix; the referenced artifact rehashes | Exactly one of the two states |
| `refusals` | `install-recover` | Bad signature, digest mismatch, downgrade, update from another source, oversize, stale epoch, `Unknown` replay: each refused with its error and no journal write; a process without the endpoint capability gets no reply path | Image SHA-256 unchanged |

Mutants (local only, never committed) for the review: skip the free-set
rebuild, accept a referenced slot with a bad digest, write the active journal
slot, and release the old slot before the journal commit. Each must make at
least one case fail.

## 7. Slices

1. **S1 (host only, A-owned files only):** `block.rs` adapters plus the cut
   matrix on the fake disk. No shared file and no native claim. It can start
   on B's GO for Q1–Q4.
2. **S2:** `app-installer` and fixture client, `install` and
   `install-recover`. Needs Q5–Q7.
3. **S3:** `update`, `remove` and the four cut cases.
4. **S4:** `refusals`. Item (5)'s capability-absence tests build on the
   same profile.

Each slice is one draft PR from `main`, not stacked.

## 8. Questions

- **Q1 (B):** Is an installer-owned sector range with one
  `BlockAuthorization`, held only by the `app-installer` process, acceptable
  as the TEST medium? The alternative is to wait for a generic store service
  (option C).
- **Q2 (B):** Is one compiled-in labelled TEST publisher key acceptable for
  S2–S4, with item (2) replacing it? It would grant nothing beyond package
  verification inside the TEST profile.
- **Q3 (B, K):** Is the m5 precedent acceptable as the epoch source, that
  is, a kernel restart counter in the spawn bootstrap page, 1 at boot and
  incremented with `checked_add(1)` on each restart (section 5)? A boot nonce
  or an entropy draw would add no protection, because the epoch is not
  persisted and nothing bound to it survives a reboot. K would wire the field
  for the installer image under Q5.
- **Q4 (B):** Is it acceptable that whole-medium rollback is explicitly out
  of scope until a monotonic counter exists?
- **Q5 (K):** Will the kernel expose a sector-scoped second TEST disk to one
  ring-3 process (the S09 dual-disk fixture precedent), and when, given K's
  open stack? The build profile line would follow after #853 lands.
- **Q6 (S09):** Can the second disk coexist with the S09 archive disk in the
  same runner, or should the installer case use its own runner image?
- **Q7 (CI):** One new non-required native job for the nine cases. CI would
  get a runtime estimate after S2.

### 8.1 B verdict (GO on Q1–Q4, #924 c7547876960 at `1a45ea3e`)

The conditions below are binding on the slices.

- **Q1-a.** The manifest grants exactly one `BlockAuthorization` to the
  installer, for a range that overlaps no other granted scope. The `install`
  case asserts the installer's handle census by count and kind: one block
  scope, one endpoint, and no file, NAS, network, keyring or admin handle.
- **Q1-b.** The on-disk catalogue is not an authority: its SHA-256 values
  give consistency, not authenticity. Item (3) re-runs `verify_executable`
  over the exact slot bytes before any `exec` and refuses on mismatch. Its
  entry case rewrites the slot bytes and the catalogue digest consistently
  offline and shows that launch is refused. Option C must not need a
  journal format change.
- **Q2-a/b/c.** A public TEST key only, whose private half is a public
  QEMU-only fixture in the style of `tools/update-keys/TEST-*`. It is compiled
  only under the installer TEST feature, with a `compile_error!` against
  product features and a build-gate host test. Its key ID lies in a TEST
  namespace that any non-TEST `SourceRegistry` refuses. The `refusals` case
  adds an unknown key, a TEST-signed package with one flipped byte, and a
  truncated package. Each is refused, and the catalogue stays unchanged.
- **Q3-a.** A host test (S1) shows that the journal and catalogue bytes are
  identical for the same committed state under different epochs.
- **Q3-b.** After an installer restart, a request bound to the old epoch is
  refused before any journal write (the `refusals` stale-epoch row).
- **Q3-c.** When the counter is exhausted, restarts stop (fail closed); it
  never wraps. K confirms the page offset (Q5).
- **Q4.** This is a recorded residual for TEST: restoring an older valid
  medium can bring back a removed or superseded app version (see section 9).

## 9. Not claimed

This document is a design. It establishes no native install, update, removal
or recovery, no launch path, no persistent trust in publishers and no A02
acceptance. Physical hardware is out of scope (owner decision on #667,
c7547262867).

**Residual (Q4).** Whole-medium rollback is not detected. Restoring an older
valid medium can bring back a removed or superseded app version, which is an
app downgrade. This is an open product requirement: the product installer
must bind its store generation to a platform monotonic counter, in its own S7
anchor domain with its own ADR under ADR-B02-T3-ANCHOR-20261127, and not by
reusing domain 0 or 1. Until then, no product or A02 acceptance claim covers
rollback.
