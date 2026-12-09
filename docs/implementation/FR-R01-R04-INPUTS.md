# FR-R01/FR-R04 integrated-release inputs

Status: inventory and one virtual probe, 9 December 2026, main `35b2c3ca`. No
criterion is accepted and no score changes. R owns the integrated-release result of
FR-R01 and FR-R04 and coordinates the inputs from P, N and B (#503 c7546777630).

Sources: the `delivery_review` rows of `docs/progress.json` at `35b2c3ca` (most
rechecked on 2 December), the 9 December handoffs of P (#592 c7547117232), N (#529
c7546460211) and B (#564 c7547127161), and the matrix in `docs/FULL-TEST-RELEASE.md`.
The owning track keeps its own row current; this page only routes the inputs.

## Finding: the VM-FR machine shape does not boot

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
command at 1 GiB passes. Every FR-R01, FR-R02 and FR-R04 run on VM-FR is blocked until
the boot protocol and the kernel address space admit a guest with more than 1 GiB of
RAM. This is an input from K (address space, BootInfo ABI version) with B (loader,
B04 boot chain); R reruns the probe on their candidate.

## FR-R01 inputs from P, N and B

FR-R01 needs every involved row on one final image. Today every landed P, N and B
native stage is a separate single-feature kernel test profile (for example
`native-system-nas-probe`, `native-net-service`, `native-tpm-s7-anchor`; 383 kernel
features in `tools/build.py`). A combined product profile does not exist yet; it is an
R input with K once VM-FR boots.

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

## FR-R04 inputs from B (P and N supply none)

| FR-R04 part | Open inputs | Owner | Route |
|---|---|---|---|
| Clean build and hash verification | Reproduction in an independent environment and of the full disk image (R03 items 1–2); release provenance bound to the compared artifacts (B04 item 4, R with B). | R with CI, B | Virtual: hosted runner as the second environment. |
| SBOM and licences | `tools/sbom.py` does not exist; crates, vendored patches, tools, firmware, fonts and models. | R | Virtual. |
| Signed release chain | Release-profile chain beyond TEST anchors (production keys need owner permission); hosted Secure Boot job; rotation, revocation and trust-failure runs; independent review (B04). | B, CI | Virtual first; reference hardware in H's package. |
| Independent checks | External reviewer for the B05 scope; AI review does not count. | Owner lever (B05) | Not virtual. |
| Manual, test plan, error route | Dutch task manual, test plan and log/error-reporting route. | R with U | Virtual and human. |

## Virtual and physical routing

The virtual part that R can test today is in `tools/run_vm_fr.py` with host checks in
`tools/tests/test_run_vm_fr.py`: the machine shape is pinned to the FULL-TEST-RELEASE
text, the guest has no egress (`restrict=on`), and every file is a disposable copy under
the run directory. The probe passes only on the M1 markers and raw exit 33, so it stays
red until the address-limit input lands. GOP 1280×720, the layout checks and the
product image are later slices.

Physical steps go to H's single test package (#667 c7547262867). R's own list is
#564 c7547339404; P, N and B send their physical steps (criterion, protocol, required or
optional) themselves. R does not ask the owner for physical actions.
