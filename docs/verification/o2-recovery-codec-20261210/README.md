# O2 recovery codecs: swtpm round trip (TEST)

Source: branch `h/o2-recovery-codec-20261210`, stacked on
`h/o2-transport-raw-20261210` (PR #1079) @ `94618b00`. Specification: B on
#1060 (comment c7583190128), epoch attributes per #1060 @ `afcee9a3`.
Run: `cargo +1.100.0 run --offline --locked --manifest-path drivers/tpm-crb/Cargo.toml --example o2_swtpm -- /usr/bin/swtpm <empty state dir>`,
started 2026-12-10T13:59Z, exit 0, 175 STEP lines, `O2:PASS`. Backend:
swtpm 0.10.1 (libtpms defaults, DA maxTries 3), disposable state directory.
`transcript.txt` is the complete stdout (SHA-256 `48768db49c2c76eb7c6e575716b2a1aa6bed76f73365d4b9e7ce1be3e4cab038`).

The run repeats the O2 sealing round trip of
`docs/verification/o2-vtpm-codec-20261210/` and adds the recovery commands.
Every TPM command is encoded and every response decoded by
`nieuw_os_tpm_crb::codec`. The PAK authValue and the wrong value are drawn
from the OS RNG per run and never printed, as is the EAO authValue.

## Checked (recovery)

| Step | Result |
|---|---|
| Create of the epoch authority object (EAO, #1060 @b9b7b9f4) under the SRK, data `0x00` | ok, 127 B private area, template echoed; Load ok |
| The same Create with empty data (measured before the decision, not in this transcript) | `0x2C2` TPM_RC_ATTRIBUTES (parameter 2) |
| `NV_DefineSpace` of the epoch (`EPOCH_ATTRIBUTES` 0x0204_0018, authPolicy = PolicySecret(EAO) then PolicyCommandCode(NV_Increment), from a trial session) | ok |
| PolicyNV (value <= 1) on the unwritten epoch | `0x14A` TPM_RC_NV_UNINITIALIZED |
| NV_Increment with only PolicyCommandCode (no PolicySecret(EAO)) | `0x99D` TPM_RC_POLICY_FAIL |
| NV_Increment under PolicySecret(EAO) + PolicyCommandCode, then NV_Read | counter > 0 |
| PolicySecret(EAO) with a wrong authValue | `0x9A2` TPM_RC_BAD_AUTH (noDA EAO, not counted) |
| PolicyNV with bound = counter value | ok |
| PolicyNV with bound = counter value - 1 | `0x126` TPM_RC_POLICY |
| Create of the PAK (K C4 template) under the SRK | 126 B private area, public area matches the template, non-zero point |
| Load of the PAK, Sign (ECDSA-SHA256) of a 32 B digest | ok |
| VerifySignature of that signature | TPMT_TK_VERIFIED, hierarchy `0x40000001` |
| VerifySignature over another digest | `0x2DB` TPM_RC_SIGNATURE |
| PolicyAuthorize with a ticket for another digest | `0x1C4` TPM_RC_VALUE |
| Sign with a wrong PAK authValue | `0x9A2` TPM_RC_BAD_AUTH (noDA object, not counted) |
| approvedPolicy = trial PolicyPCR {7,13} + PolicyNV (epoch <= value); aHash = SHA-256(approvedPolicy \|\| policyRef) on the host (sha2 0.11.1), policyRef `baryon-o2-u` + generation 1 (u32 LE); Sign(aHash) with the PAK, VerifySignature | ticket |
| Sealed object with authPolicy = trial PolicyPCR + PolicyNV + PolicyAuthorize(PAK name, policyRef, ticket) + PolicyPassword | Create ok |
| Same chain in a policy session, then Unseal | sealed data returned |
| One more epoch increment (PolicySecret(EAO) policy), then the same chain | PolicyNV `0x126` TPM_RC_POLICY |

## PolicyNV during lockout (B, #1060)

After the DA lockout of the O2 run (3 wrong authValues on the noDA-clear
sealed object):

| Index | PolicyNV (empty index auth) |
|---|---|
| ordinary, AUTHREAD, NO_DA clear | `0x921` TPM_RC_LOCKOUT |
| ordinary, AUTHREAD, NO_DA set | success |
| epoch, `EPOCH_ATTRIBUTES` (NO_DA set) | success |

Sign with the noDA PAK during lockout: success.

## Limits

swtpm only; no physical TPM, no CRB MMIO path, no kernel or loader consumer.
The TEST harness hashes aHash with sha2 0.11.1 (dev-dependency only) and
uses PolicyPassword in place of PolicyAuthValue (same digest). Passwords travel in clear in password sessions (TEST/vTPM
only); hardware needs salted HMAC sessions (#1060 item 2). `EPOCH_ATTRIBUTES`
follows B's NO_DA amendment, K GO on #1080 (c7584774170).
