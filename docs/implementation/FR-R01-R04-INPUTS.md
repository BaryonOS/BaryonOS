# FR-R01/FR-R04 integrated-release inputs

The 9 December inventory below is historical. R owns the integrated-release result of
FR-R01 and FR-R04 and coordinates the inputs from P, N and B (#503 c7546777630).

Sources: the `delivery_review` rows of `docs/progress.json` at `35b2c3ca` (most
rechecked on 2 December), the 9 December handoffs of P (#592 c7547117232), N (#529
c7546460211) and B (#564 c7547127161), and the matrix in `docs/FULL-TEST-RELEASE.md`.
The owning track keeps its own row current; this page only routes the inputs.

## FR-R01 daily use on 20 December 2026

At [44f8518d4](https://github.com/BaryonOS/BaryonOS/commit/44f8518d4519d59d56da65bbbc91170b98e0a860)
the [rubric](../progress.json) records 24/51 accepted and 49/100 points,
unchanged since `356fb9e30`. All 62 [release rows](../FULL-TEST-RELEASE.md#acceptance-matrix)
remain open. Their individual failure cases, evidence levels and dependencies still apply.

**Daily use baseline: 0/14 fully verified.** Count the [section 11 scenarios](https://github.com/BaryonOS/BaryonOS/blob/3da3a363a46b5681a325efb8b9d36e4fa9779d00/docs/FULL-TEST-RELEASE.md#L733-L751)
in order on the same [ordinary image](../release/product-coverage.toml).
Full verification includes applicable restart, persistence, authorisation, error
and recovery cases. Partial means an observed subset. Missing means a required
product path is absent. Failed requires an observed failure. Unverified means
the evidence does not settle the outcome. Keep candidates separate until
protected integration and recheck on the merged image.

[PR #1434](https://github.com/BaryonOS/BaryonOS/pull/1434) changed the
shutdown failure on 83ce4914a to a refusal before teardown. The editor
remains usable. This brings the same-image evidence from six partial,
seven missing and one failed to seven partial and seven missing.
No complete route or additional rubric point follows from this change.

| Daily action | State | Observed capability and first missing step |
|---|---|---|
| First start and setup | Partial | Desktop boots. No durable onboarding and profile creation (FR-S01). |
| Start, lock, unlock, shut down | Partial | A guest cover preserved a draft and cleared the clipboard. S5 and guest reset worked on clean storage. Personal authentication and recovery remain open (FR-S02/S04). |
| Use and switch apps | Partial | Alt+Tab returned to the draft after Calculator input. Cut, undo and redo worked in both apps. The wider app set and input budgets remain open (FR-K02/U02). |
| Create, edit, find, delete and restore | Partial | Deletion, cancellation of permanent removal, restore and cold reopening worked after editing. Account isolation and full recovery remain open (FR-A01/O03). |
| Save and retrieve after cold restart | Partial | The disk and reopened content agreed. Process cuts preserved confirmed data. Device power loss remains open (FR-O01/O04). |
| Browse and download | Missing | The desktop lacks an integrated browser and authorised download path (FR-A05/N03/N04). |
| Open and play media | Missing | Playback and the device path are absent from this package (FR-A06/A07/H02). |
| Install, update and remove apps | Missing | The authorised persistent package lifecycle is absent (FR-A11/A12). |
| Change and recover settings | Partial | Light and then Contrast persisted. On the earlier 83ce4914a build a failed write required a cold start. In-session recovery and account isolation remain open (FR-S03). |
| Pair, use and reconnect NAS | Missing | No authenticated desktop pairing and resume path (FR-P01–P03). |
| Use and cancel contextual local AI | Missing | No model and authorised context lifecycle in this image (FR-L01–L03). |
| Deny and revoke access | Missing | No integrated session-bound grant and durable revocation path (FR-K03/N04). |
| Update, failed update and recovery | Missing | The product lacks a complete authenticated update and recovery path (FR-B03/R03). |
| Resource, storage and network faults | Partial | Retry saved the document. Shutdown and restart were refused safely. Resource and network scenarios still need the same package. [Full storage](https://github.com/BaryonOS/BaryonOS/pull/1386) and [link recovery](https://github.com/BaryonOS/BaryonOS/pull/1393) remain separate evidence (FR-R02/S04). |

### Protected build at 44f8518d4 (FR-O01 and FR-S04)

The scale-one `native-window-session-net` QEMU TCG package used the same
read-only GPT disk throughout, SHA-256
`61882ecbe1a06680e318024a0479797f197f571b2c0c255efc784a256e3e94b0`.
The two-app guest had no NIC. Repeat the three cold starts and the sequences
below on disposable copies of boot three. The Calculator transfer, delete
and restore, save decisions and guest reset again reached revision 7.
A separate lock test cleared the clipboard and retained the draft. The
failed flush, manual retry and both power actions now left the editor
available with revision 3 saved. Normal shutdown remained unavailable in
that guest. Host quit and a cold start recovered revision 3 and reached S5.

For FR-O01, append one character to revision 2. Kill the QEMU process
at the points below and reopen by search in a fresh VM. Use QEMU blkdebug
on the data disk only. Keep QMP on a separate socket from the debugger's
output and confirm suspension before the kill. For the second barrier arm
the next breakpoint before resuming the first. Each forced exit was −9.
The independent volume decoder and cold UI agreed. All four cold starts
left the volume byte-identical to the corresponding cut and exited 0 at S5.

| Process cut | Save confirmations | Recovered generation | Revision |
|---|---:|---:|---:|
| Before Ctrl+S | 0 | 7 | 2 |
| First `flush_to_disk` suspended | 0 | 7 | 2 |
| Second `flush_to_disk` suspended | 0 | 8 | 3 |
| After the save confirmation | 1 | 8 | 3 |

The last two disks matched byte for byte, including the previous revisions.
A missing confirmation does not establish rollback. Read the actual state
before a deliberate retry. These process cuts do not model physical loss
of a device write cache.

### Integrated guest evidence at 83ce4914a

The local scale-one `native-window-session-net` package used QEMU TCG,
two apps, no NIC and a public guest. The read-only GPT disk had SHA-256
`9e33a877057511f9a2da9cdabb35c8730b6b1a2b41f705ab44ab1552f4038f43`.
The three-boot workflow recovered the saved text and appearance. Further
local QMP input used copies of each preceding data disk. Cut, undo, redo
and transfer from Calculator produced `baryon 2026x314`. After restoring
the deleted file, a cold boot reopened revision 5. The
[unsaved-work sequence](NATIVE-MATERIAAL.md#unsaved-work-during-a-window-session-fr-s04)
then reached revision 7 with `baryon 2026x314jj` after a guest reset.
Twelve QEMU processes produced thirteen guest starts. Eight ended by
host quit and four by S5. All twelve exited with status 0.

Two independent copies from the third boot exercised additional cases.
Meta+L covered a draft. Typing and saving under the cover produced no
commit. After cancelling unavailable personal sign-in and returning as
the public guest, paste was empty and one save committed the draft.
On the other copy, the [single failed flush](NATIVE-MATERIAAL.md#storage-refusal-before-session-teardown-fr-s04)
left revision 2 active. A manual retry committed revision 3. F10 then
failed after both apps and init exited. Host quit and cold reopening recovered
revision 3. The next guest reached S5. These findings concern the named
commit. The protected recheck above covers the shutdown mitigation.

A separate copy from boot three exercised Settings. With QEMU blkdebug
configured to fail one volume flush, turning on Reduce motion and trying
again left the old value and the unsaved notice visible. The active
settings generation stayed at 5 despite a changed data sector. The host
stopped this guest. After a cold start, applying the change worked.
F10 inside Settings timed out in the first attempt and the host killed
that VM. Repeating from the same failed-write disk with Esc to the desktop
before F10 reached S5. Another cold start read generation 6 with Reduce
motion on and reached S5. Both successful exits returned 0, the last two
volumes matched byte for byte and all 16 user objects retained their
contents and history. In-session retry failed. Personal profiles were outside this
check.

### Candidate display and lock timers (FR-S05, product task 310)

[bc75f45b0](https://github.com/BaryonOS/BaryonOS/commit/bc75f45b03bcef071d291723bef9bf973a70e144)
used a new ordinary boot disk with SHA-256
`c6ab7379808091234bf9e23675b0bcf92797147db781e4f2138ccd18e331d8d8`:
`native-window-session-net` on QEMU TCG, scale one, no NIC, a public guest.
Each path below started from its own copy of the third cold boot. Settings
opened by keyboard: F3, `blank`, Enter, then twelve tabs to **Blank screen**
or thirteen to **Automatic lock**, and Enter for each next value.

1. Set **Blank screen** to one minute. The screen turned black after 62
   seconds without input. A click over a document only woke it. The next
   click opened the document. After a second blank, Esc only woke it and
   the next Esc closed the document. After S5 and a cold start the screen
   turned black again. Shift woke it.
2. Set **Blank screen** to one minute, keep the lock at five minutes and
   leave a document open. The screen stayed black past the lock deadline, until 310 seconds without input.
   Twelve frames captured after Esc held only black or lock-screen pixels
   below the header. The document did not appear.
3. Set **Automatic lock** to one minute and leave **Blank screen** off.
   The lock screen appeared after 61 seconds and never turned black in
   that time. A cold start kept the choice and locked again.

Path 1 left all user objects unchanged, raised the settings generation by
one and wrote schema 5. Its cold start left the volume byte-identical.
Host tests cover a modifier key, pointer motion, a held button, blanking
on the lock screen and refused timer values.

Blanking paints black and does not power down the display. It does not
lock. Pointer motion also wakes the screen, so a click after it is
delivered. The lock has no off position, and no app can hold the screen on.
Blanking is off by default. Older readers reject a valid schema 5 slot,
including an inactive slot. Keep the compatible reader during rollback.
A failed flush with these timers, physical displays and human
accessibility were not tested.

### Candidate idle dimming (FR-S05, product task 346)

[cc0a1b4bf](https://github.com/BaryonOS/BaryonOS/commit/cc0a1b4bfadea02fdb443590645a27cfe0815157)
used a new ordinary boot disk with SHA-256
`8c532634922e5d4573118a5d30ae55f5b61e2fcea00ccb7d8a83bcb801cd3bc8`,
with the guest, profile and Settings path of task 310. **Blank screen** was
set to one minute.

1. The screen dimmed after 46 seconds without input: sampled pixels below
   the header had half their brightness. A click over a document opened it
   at once and restored the screen.
2. Without input the screen dimmed again after 46 seconds and turned black
   after 61. Pointer motion restored full brightness.
3. The three paths of task 310 were repeated on this disk. Blanking, waking
   and the lock deadline kept their results.

Dimming starts fifteen seconds before the screen turns black and has no
setting of its own. With **Blank screen** off the screen never dims. It
darkens the picture and does not control a backlight, so it shows no power
saving. A host test covers unchanged blank and lock deadlines. Holding the
screen on during a presentation needs product task 115, which does not
exist yet, so that part of task 346 stays open. Physical displays and human
accessibility were not tested.

### Candidate primary mouse button (FR-S03, case 085)

[9af28f3a8](https://github.com/BaryonOS/BaryonOS/commit/9af28f3a842293d6e862a96dec80b97972a5cf5d)
used a new ordinary boot disk with SHA-256
`5107e6ee55c557926f822f5cb0bff3e19037f55237609daf2529ab95ccb5613a`.
The guest, display and offline profile matched the protected run. Use
separate copies of the third cold boot for these checks.

1. Open Settings, search for `mouse`, press Enter and tab eight times.
   Click the primary button row with the left button. After confirmation,
   left no longer closes Settings or reopens it from Orbit. Right does
   both. In Files, right opens the document and left opens its menu.
   After S5 and a cold start the right button still opens Settings.
   Focus the same row and press Enter. Left works again after a second
   cold start. Only SET1 bit 49 changed in the value (generations 5–7).
2. Reject the first volume flush. The unsaved notice and left primary
   remain. Exit Settings, request shutdown, dismiss the refusal and use
   host quit. A cold start retained generation 5.
3. Repeat the reset and undo sequence below with nine tabs. The extra
   tab passes the primary button control. Cold reopening found generation 8.

The data checks preserved all sixteen user objects and their history.
The mapping belongs to the compositor. It changes no cursor art or app
authority. No network, pairing, inference or sharing was needed. Guest
evidence does not establish profile isolation, physical input support
or human accessibility. Older readers reject a valid schema 4 slot,
including an inactive slot. Keep the compatible reader during rollback.

### Candidate settings reset and undo (FR-S03)

On [1e84f206f](https://github.com/BaryonOS/BaryonOS/commit/1e84f206f47f2a2d20558f97330cfb9808e6b157),
the same guest profile used a new packaged boot disk with SHA-256
`bcdd5afee3aea32ec90f3dff6c95063801a5626b9224cabf09fd3b36adc7b610`.
Two disposable copies of the third cold boot exercised the following paths.

1. Press F3, type `ins`, press Enter, type `motion`, press Enter and press
   Tab eight times. Enter restored the SET1 defaults. Space on the same
   focused row restored the previous contrast, base theme, motion, text
   scale and pointer values. Enter restored defaults again. Esc and F10
   reached S5. A cold start confirmed settings generation 8 and reached S5.
2. Repeat with QEMU blkdebug configured to reject one volume flush.
   The first reset reported a failure and retained the previous high
   contrast settings. No Undo action appeared. Esc and F10 displayed
   the storage refusal. Esc returned to the desktop. After host quit,
   a cold start confirmed generation 5 and reached S5.

All four QEMU exits returned 0. Both cold starts left their respective
volumes byte-identical. All 16 user objects and their histories matched the
starting copy. The stationary pointer partly covered the visibility value,
so confirmation also used the storage and service reports. The System theme
appears dark in this profile. Undo lasts only within Settings, until the
next edit. These checks cover the stored SET1 group. They leave per-axis
reset, personal profile isolation, in-session recovery after a failed flush,
physical devices and human accessibility evaluation open.

### Earlier candidate evidence on 20 December 2026

The [earlier hosted run](https://github.com/BaryonOS/BaryonOS/actions/runs/50551027218/job/155982584534)
reported a seven-byte save instead of eleven. On `f3c89e535` the packaged
desktop check waits for “Text copied” before changing focus and “Paste
offered” before saving. Changing focus can revoke an outstanding gesture.
The notices alone cannot establish the saved contents.

In local QEMU TCG, Alt+Tab left a draft open while Calculator evaluated
4052 / 2. Only the clipboard supplied the suffix. The stopped disks held
`baryon 2026` in generations 5 and 6 and `baryon 2026x` after search and
editing in generation 7. Light and Contrast returned before input.

A separate local continuation on a copy of that volume exercised FR-O03.
On boot 4, four Tabs and Delete moved the file to Recently deleted.
Alt+R, Shift+Delete and Enter cancelled permanent deletion. After a cold
start, Alt+R and Enter restored the file. On boot 6, Ctrl+F, `baryon` and
Enter reopened revision 4 with the same name and edited bytes. The last
two stopped disks were identical. All six boots used the same GPT image
and ended by QMP quit. The continuation is outside the three-boot CI
check. Interrupted commits, account isolation, physical testing and human
validation remain open. No change to the baseline above.

## VM-FR boot finding at 35b2c3ca (historical)

The following measurements concern the original default build. The product
now has a [VM-FR boot job](https://github.com/BaryonOS/BaryonOS/pull/1216)
and an [explicit TPM outcome check](https://github.com/BaryonOS/BaryonOS/pull/1241).
The following failure does not establish a current product blocker.

FR-R01 and FR-R04 run on `VM-FR` (8 GiB RAM, see FULL-TEST-RELEASE "Profiles").
`tools/run_vm_fr.py` boots the default build of `35b2c3ca` on that shape with
virtio-blk/rng/net/snd and TPM 2.0 CRB on a fresh swtpm state (QEMU 10.2.1,
swtpm 0.10.1, kernel.elf `80948e4e…`, BOOTX64.EFI `0065fdf6…`, OVMF_CODE `0d362a7d…`).

| Guest RAM | Result |
|---|---|
| 8192 MiB (VM-FR) | `M1:FAIL:IMAGE_RANGE`, raw exit 35 |
| 2048 MiB (control) | `M1:FAIL:IMAGE_RANGE`, raw exit 35 |
| 1024 MiB (control) | `M1:PASS`, raw exit 33 |

With 2 GiB or more, OVMF loads the loader image above 1 GiB. The loader then refuses
its own image range, because `crates/boot-protocol` fixes `ADDRESS_LIMIT = 1 << 30`
and `docs/implementation/BOOT-AND-TOOLCHAIN.md` keeps every preserved interval below
1 GiB "in this profile". The CPU model and the device set are not the cause: the same
command at 1 GiB passes. On that revision, FR-R01, FR-R02 and FR-R04 required support for
more than 1 GiB of guest RAM in the boot protocol and the kernel address space.

## FR-R01 inputs from P, N and B

Historical snapshot of 9 December. At that point every landed P, N and B
native stage is a separate single-feature kernel test profile (for example
`native-system-nas-probe`, `native-net-service`, `native-tpm-s7-anchor`; 383 kernel
features in `tools/build.py`). The table records the inputs at that time.

| FR-R01 part | Row (rubric) | Open inputs | Route |
|---|---|---|---|
| Browser, download | FR-N01/N02 (N01, N02 accepted) | None for VM-FR. IPv6: #925 contract (A GO, B delta GO pending) and #935 (codec and service slices 1–2, draft); native IPv6 waits on slices 3–4. DNS over TCP is not claimed. | Physical NIC on an operator network: H02/H04 in H's package. |
| Browser, download | FR-N03 (N03) | B1 provider on main; native TLS service and handshake from QEMU; entropy lease (N with B); trusted calendar time (N with B, K); P3 peer verification and negatives; review outside N. Current: #879 transport contract queued; the TLS1 host slice PR opens after #879 lands. | VM-FR with a test peer. |
| Permissions | FR-N04 (N04) | S5 grant store bound to B's native S7 anchor; durable revocation across a restart; production issuer and permission route (with U); delegated helper; UDP sweep scope. S5 waits on B's S7 (#891 queued, slice 4 local). | VM-FR. |
| NAS | FR-P01 (P01) | Authenticated two-OS pairing (P with N, B); client encryption with the B02 seal mapping (P with B); native tamper, administrator-capture, crash and rollback tests. Current (10:25Z): #895 (stage 15) and #899 (S2 host) queued; #904 (S3) and #914 (S4) drafts with B GO; next the native withdrawn-offer slice #931 (S5, stacked on #895). | VM-FR with a test NAS; physical steps (required) in H's package. |
| NAS | FR-P02 (P02) | Queue persistence across a guest restart (P with B); authenticated transport for resume and the LAN/internet transition (P with N); the #653 stale-access fix. | VM-FR with test clients; physical steps (required) in H's package. |
| NAS | FR-P03, FR-P05 (P03) | Enrolment and revocation ADR (P with B, N); rotation with concurrent writers; recovery without escrow. | VM-FR with test clients; physical steps in H's package (required for FR-P03, optional for FR-P05). |
| NAS | FR-P04 (P04) | Seven GOLF items; boxes 3, 6 and 7 wait for the N03 chain and TLS1 `accept` (#879). | VM-FR with a test NAS; physical steps (required) in H's package. |
| NAS | FR-P06 (P01, B02, B06) | Provider adapter over the P01 chain and B02 records. | VM-FR with a test provider; physical steps (optional) in H's package. |
| Keys, storage | FR-B01 (B01 accepted) | None for VM-FR. | Physical entropy and TPM: H's package. |
| Keys, storage | FR-B02 (B02) | Native encrypted records with cold reopen; S7 domain 1 and B02-T3 wiring; the ADR negatives; tamper and KEY1 residuals; hosted evidence. Current: #891 queued, slice 4 local. | VM-FR (swtpm). |
| Update, recovery | FR-B03 (B03 accepted), R01 | Installed-product upgrade, rollback and preserved-data check, and an independent recovery medium are R inputs (R01), not B inputs. | VM-FR; the practical test is FR-R03 in H's package. |
| Privacy | FR-B04 row (B06) | Native evidence per LP scenario; whole-scenario egress evidence (B with N); local AI without network authority (L with B); separated install permissions (A, L, B). | VM-FR/VM-AI. |

## FR-R04 release inputs

Rechecked on 19 December 2026 against `3da3a363a`. The current product
profile is defined in [product coverage](../release/product-coverage.toml).
[Cross-runner comparison](https://github.com/BaryonOS/BaryonOS/actions/runs/50550047736)
covers the kernel, loader and ESP payloads and the network desktop's full
read-only GPT disk. All four builds and the cold run above agree on
`boot.img` SHA-256 `644960f18793e56182d0a27748525cf447584bbce4c002b4c4df0fb53a364354`.
Each runner compares its two ZIPs byte for byte. The comparison between
runners isolates firmware differences. The writable volume is separate.

| FR-R04 part | Open inputs | Owner | Route |
|---|---|---|---|
| Clean build and hash verification | Repeat the disk comparison on final release profiles and bind build records and provenance to the exact distributed artifacts (R03, B04). | R with CI, B | Virtual: hosted runner as the second environment. |
| SBOM and licences | Reconcile the repository inventory (`tools/sbom.py`) with shipped components (`tools/image_sbom.py`), licences and public notices. Retain the private release SBOM, build record and package hash under A-R6. | R | Virtual. |
| Signed release chain | Release-profile chain beyond TEST anchors (production keys need owner permission); hosted Secure Boot job; rotation, revocation and trust-failure runs; independent review (B04). | B, CI | Virtual first; reference hardware in H's package. |
| Independent checks | External reviewer for the B05 scope; AI review does not count. | Owner lever (B05) | Not virtual. |
| Manual, test plan, error route | Dutch task manual, test plan and log/error-reporting route. | R with U | Virtual and human. |

### Private reporting check

Before release and after a route change, use the existing read-only repository
client to read `GET /repos/BaryonOS/BaryonOS/private-vulnerability-reporting`.
Require `enabled` to be true. From a signed-out session, load the public
[Security page](https://github.com/BaryonOS/BaryonOS/security). Require HTTP 200
and the report action to point to the same repository's private advisory form
listed in [SECURITY.md](../../SECURITY.md). Stop before sign-in or submission.
Missing access, a disabled setting or a mismatched link leaves the check open.
Keep the report private if the route fails. Record only the UTC time, revision,
setting, status and link verdict.

On 19 December 2026 at 21:03–21:04 UTC the setting was enabled and the public
page returned 200 with the expected action at `4942653d9`. No report was sent.
This verifies configuration and discovery only. Follow
[the owner decisions](../legal/j70-owner-decisions.md) for S-1 address
provisioning and verification before publication, S-3 internal response targets
and A-R6 private retention. Verify delivery, restricted access, monitoring,
spam handling and retention privately before relying on a mailbox. A synthetic
delivery exercise requires the applicable authorization and no real report data.

## Virtual and physical routing

The default-profile probe is in `tools/run_vm_fr.py` with host checks in
`tools/tests/test_run_vm_fr.py`: the machine shape is pinned to the FULL-TEST-RELEASE
text, the guest has no egress (`restrict=on`), and every file is a disposable copy under
the run directory. The probe passes only on the M1 markers and raw exit 33. Product
boot and interaction evidence must come from the corresponding product runs.

Physical steps go to H's single test package (#667 c7547262867). R's own list is
#564 c7547339404; P, N and B send their physical steps (criterion, protocol, required or
optional) themselves. R does not ask the owner for physical actions.
