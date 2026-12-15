# O2 vTPM codec: swtpm round trip (TEST)

Source: branch `h/o2-vtpm-codec-20261210` (PR #1070) on base `f5c8722e`.
Run: `cargo +1.100.0 run --offline --locked --manifest-path drivers/tpm-crb/Cargo.toml --example o2_swtpm -- /usr/bin/swtpm <empty state dir>`,
started 2026-12-10T11:17:28Z, exit 0. Backend: swtpm 0.10.1 (TPM 2.0, Unix
socket, disposable state directory); toolchain rustc 1.100.0.
`transcript.txt` is the complete stdout (SHA-256
`89dcbfbae9e5b08cf284f3d77b7f587c95f826ae574e9a081c6223cc9fabf060`).

Every TPM command is encoded and every response decoded by
`nieuw_os_tpm_crb::codec`; the only raw bytes are the swtpm control-channel
power cycle and shutdown. The authValue and sealed data are fixed public TEST
bytes and are not printed.

## Checked

| Step | Result |
|---|---|
| Trial digests of PolicyPCR {7,13} + PolicyAuthValue and + PolicyPassword | equal |
| CreatePrimary of the TCG ECC P-256 SRK; public area against the template | ok |
| Create of the sealed object under PolicyOR(closed, open) | ok, 158 B private area, template echoed |
| Load, then Unseal (PolicyPassword) in the closed PCR 13 state | sealed data returned |
| Unseal with a policy session without PolicyOR (digest differs from authPolicy) | `0x99D` TPM_RC_POLICY_FAIL, classified `PolicyFail` |
| Unseal with a wrong authValue | `0x98E` TPM_RC_AUTH_FAIL |
| Load of a private area with one flipped bit | `0x1DF` TPM_RC_INTEGRITY |
| Policy in a PCR 13 state matching neither branch | PolicyOR `0x1C4` TPM_RC_VALUE |
| TPM Reset (CMD_INIT, Startup(Clear)), CreatePrimary again | same SRK name |
| Load, then Unseal in the open (reset) PCR 13 state | sealed data returned |
| Further wrong authValues | lockout `0x921` after 3 attempts (the POLICY_FAIL above did not count) |
| Correct authValue during lockout | `0x921` TPM_RC_LOCKOUT |
| Empty-auth NV_Read during lockout, index without NO_DA | `0x921` TPM_RC_LOCKOUT |
| Empty-auth NV_Read during lockout, index with NO_DA | success |

The creation ticket from swtpm carries a 64 B digest (libtpms context hash
SHA-512); the codec accepts 1..=64 B.

## Limits

swtpm emulator with libtpms defaults (DA maxTries 3); no physical TPM, no
CRB MMIO path, no kernel or loader integration, unsalted sessions and
PolicyPassword (TEST/vTPM only). The O2 DA parameters of the HAUTH loader
profiles are not set here.
