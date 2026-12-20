# B03 REL-05: binding `HAUTH` to the boot path (PCR 13 = 0³² revival)

Status: design proposal with slice 1 feasibility evidence, 19 December 2026.
No product code, ADR, criterion or score changes with this text. It addresses the open limitation of
[COLD-FRESHNESS-ANCHOR.md](COLD-FRESHNESS-ANCHOR.md) (threat row "boot-path
attacker before B04", host residual
`reboot_path_attacker_at_pcr13_zero_still_revives`), which the project owner
kept open on 26 November 2026 as a security problem, not an accepted residual
risk (ADR-B03-REL05-TPM-20261125, amendment of 26 November).

## 1. Problem

`HAUTH` (`0x0100B304`) is readable under `PolicyPCR(13 = 0³²) + CC_NV_Read`.
PCR 13 = 0³² only says "no loader phase has ended yet"; it does not say which
code runs. Any code that starts before the loader (a replaced loader on the
ESP, a `BootNext` to other code, a foreign OS) reads `HAUTH`, uses
`HAUTH[..32]` as ownerAuth, and can undefine, redefine and replay the anchor
so that an older store revives one reboot later.

## 2. B04 alone does not close it

The anchor contract names B04 as the precondition. B04 is necessary but not
sufficient:

- The B04 TEST chain trusts the distribution snakeoil certificate, whose
  private key is public ([B04-SECURE-BOOT-TEST-CHAIN.md](B04-SECURE-BOOT-TEST-CHAIN.md),
  "Chain under test"). Anyone can sign an image that this firmware starts.
- B04 excludes measured boot (same document, "What this shows and what it
  does not"), and the `HAUTH`
  policy names no PCR other than 13. With Secure Boot disabled, or with any
  image accepted by `db`, the read policy is still satisfied.

Secure Boot refuses unsigned code before it runs; it does not make the TPM
distinguish the project loader from other accepted code. The binding below
does, and it does not depend on the secrecy of the `db` key.

## 3. Proposal: `PolicyAuthorize` over the measured loader

1. **Read policy.** Define `HAUTH` with
   `authPolicy = PolicyAuthorize(K_hauth) ‖ PolicyCommandCode(NV_Read)`.
   An approval signed by `K_hauth` names the policy digest of
   `PolicyPCR(4 = P4(loader), 13 = 0³²)`, where `P4(loader)` is the PCR 4
   value that the firmware produces when it starts exactly that signed loader
   (TCG PC Client PFP: PCR 4 records the boot applications). Any image that
   runs before or instead of the loader extends PCR 4 differently, so no
   approval matches and `HAUTH` stays unreadable.
2. **Approvals per release.** Each loader release carries its approval
   (approved policy digest, `policyRef` naming the release, signature). The
   loader verifies the signature with `TPM2_VerifySignature` on the loaded
   public `K_hauth`, then satisfies the policy and reads `HAUTH`. A loader
   update therefore needs no re-provisioning.
3. **Fail closed.** If no approval matches (unknown loader, changed firmware
   event sequence), the loader cannot read `HAUTH` and halts on the existing
   `TPM_IDENTITY` path until authenticated recovery (C665 and REL-05 §7.9).
   No degraded mode reads or reprovisions the anchor.
4. **Migration.** An NV index's `authPolicy` is fixed when it is defined.
   Existing TEST stores are re-provisioned; only the TEST/QEMU/swtpm profile
   exists, so no user data is affected.

## 4. Threat coverage (design analysis, unverified)

| Attacker | Result with section 3 |
|---|---|
| Replaced loader on the ESP; `BootNext` to other code; foreign OS | PCR 4 differs; no approval; `HAUTH` unreadable; no revival |
| Attacker image that then starts the genuine loader | PCR 4 already contains the attacker image; refused |
| Image signed with the public snakeoil key | Same as the first row; independent of `db` |
| Older genuine loader with a valid approval (rollback) | **Open (O-3)**: the old approval stays valid unless revoked |
| swtpm host administrator, firmware or VARS writer | Out of scope, unchanged |

## 5. Open items

- **O-1, PCR 4 prediction.** The approval names an exact digest. The signer
  must predict `P4(loader)` from the loader's Authenticode digest and the
  firmware's PCR 4 event sequence (actions, separator, boot application).
  The completed feasibility probe found this stable for one pinned OVMF
  image; real firmware remains unverified and varies.
- **O-2, signer key class.** TPM 2.0 `PolicyAuthorize` verifies RSA or ECC
  signatures only, so `K_hauth` is classical. The loader release itself stays
  authenticated by the hybrid update signature. TEST uses a public TEST key,
  which demonstrates the mechanism and not key secrecy; a production key is a
  project-owner decision and is not created here.
- **O-3, revocation of old approvals.** Options: add `PolicyNV` against a TPM
  NV counter that the loader raises together with the anti-rollback floor, or
  rotate `K_hauth` with re-provisioning. To be decided with the REL-05 floor
  proposal.
- **O-4, usability.** A firmware update that changes the PCR 4 sequence halts
  the device until recovery, unless a new approval ships first. This must be
  named in the user-visible recovery text of §7.9.

## 6. Slices

1. **Probe — completed** (swtpm 0.10.1, pinned OVMF image with TPM 2.0): PCR 4 after
   starting loader A matches the prediction; `HAUTH` read succeeds for A with
   its approval and fails for loader B and for B started before A. New
   follow-up evidence is in
   [`b03-hauth-command-policy-probe-20261219`](../verification/b03-hauth-command-policy-probe-20261219/README.md);
   no product code.
2. **Host model**: turn the residual into a refused case and keep a retained
   negative for O-3 until it is closed.
3. **Loader and seeds**: define-time policy, approval check, seeded native
   cases for a foreign loader and for a missing approval.

## 7. Evidence limits

The probe is feasibility evidence from one pinned OVMF image plus standalone
swtpm policy replay. It is not booted product-loader, Secure Boot, physical
TPM, production-key, firmware-update or approval-revocation evidence. Physical
tests remain deferred (owner decision of 9 December 2026).
