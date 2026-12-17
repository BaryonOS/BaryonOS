# Current overview

Updated 17 December 2026. Reviewed main source:
`57786a020a8208a7a7344a229ee56e14d4a8547c`. The acceptance score is **49/100** since U03 was accepted
([#1249](https://github.com/BaryonOS/BaryonOS/pull/1249)); it was 46 from
3 December until then. Read the [current handoff](PROJECT-STATE.md) for source
mappings and continuation, and the delivery review in [progress.json](progress.json)
for the seven-part assessment of every open criterion.

Five measures are reported separately and are not interchangeable.

| Measure | State at this source |
|---|---|
| Implementation | Code exists for most tracks, often on host or behind TEST kernel features. |
| Native integration | The ordinary product image (`native-window-session-net`, loader `desktop-mode`) contains the window session, settings service, keyring, volume, network link and TCP, S5 poweroff and the TPM CRB core. It contains no installer, no TLS service, no audio path, no accessibility broker, no local model and no application installer. |
| Verification | Native QEMU TCG runs pass in hosted CI for the product legs and many TEST legs. No physical-hardware or human evidence exists. |
| Formal weighted acceptance | 49/100. No other open criterion has sufficient evidence at this source. |
| Integrated release readiness | Not reached: no installer, no release signing chain, no independent reproduction, no external security review. |

Closest whole native chains for the Builder, in order:

| Chain | Criteria | Next step |
|---|---|---|
| Settings saved across a cold restart | U05, U04 | Land #1231 and #1235 (issue #1198). |
| Native installer on the install-plan crate | R01, A02 | Build the installer service on #1236; VM-only install. |
| Valid cold series and 24-hour soak on the exact C6 image | R02 | #1134 stopped at start 98 on the host-isolation limit; rerun on an isolated host. |
| M6b completion and timeout race | queue stability | Fixed by #1250 (merged); label follow-up open. |

Owner levers that block acceptance regardless of engineering: physical
reference hardware (H02, H03, H04, H05, H06, U02, R02), the external security
review (B05), the final human evaluation (U06), release signing (B04) and the
A03 session-principal hold.

Start from freshly fetched main, AGENTS.md and the current handoff. Use one
writer per branch or shared file and continue independent work while checks run.
Proposals remain proposals; emulation is not physical evidence.
