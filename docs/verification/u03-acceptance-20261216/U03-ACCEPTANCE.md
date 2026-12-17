# U03 acceptance (16 December 2026)

Criterion U03, "Material from open to save" (3 points). This record completes the
mapping of the [3 December acceptance pack](../u03-acceptance-pack-20261203/README.md).
That pack left exactly one element at host level: the visible read-only state
before an action ("Host only", stated limit; decision (a') of G, #585). This record
supplies the hosted native evidence for that element and re-binds every other
element to the same `main` commit. All evidence is emulated (QEMU TCG on GitHub-hosted
runners). Nothing here is physical-hardware or human-study evidence.

## Hosted run

- Workflow `native-window-session.yml`, push run 49891903876 on `main` at
  `4fe367e9ce2ca23ac885c105c08ac9f6b2efd07c`, conclusion success.
- Job `native-window-session (library)`, id 153754846614, conclusion success.
- Artifact `native-window-session-library-evidence-reports` (id 17044268818,
  digest `sha256:6971dabda4d110305caa29abc6adf906ed28506e76da9d5108aa4139208be776`).
  Its `source.json` names the same source commit.

The job ran four legs on one disk lineage. Every leg reports `passed: true`, raw QEMU
exit 33 and source commit `4fe367e9c`. Every phase passes only when the native frame
equals the complete host-rendered app image of the real controller for that step
(`tools/window_library.py`).

| Leg | Kernel feature | Phases | Report sha256 |
|---|---|---|---|
| write | `native-window-session-probe` | `library-empty`, `library-named-draft`, `library-saved`, `library-organized`, `library-edited`, `library-revision-saved`, `library-history`, `library-restored`, `library-search`, `library-opened`, `library-renamed-saved` | `026988599f9fefad587f2e5d852a85d6d4751f636fc21d87ceb0c945d24f588a` |
| cold reopen | `native-window-session-probe` | `library-cold-list`, `library-cold-search`, `library-cold-opened`, `library-cold-history`, `library-cold-content-search`, `library-cold-content-opened` | `0c245db99dbc8f24d2d3aba5a3a33328473b68b37a7f76f382dad75295af8c6c` |
| read-only service refusal | `test-window-session-readonly` | `readonly-list`, `readonly-opened`, `readonly-organize-denied`, `readonly-edited`, `readonly-save-denied`, `readonly-restored`, `readonly-renamed`, `readonly-rename-save-denied`, `readonly-rename-restored` | `cadf8515285999ad88cdb109d3d2da426bf1dd68609cc7c37e85f214c8873153` |
| client read-only mode | `test-window-session-readonly-mode` | `readonly-mode-list`, `readonly-mode-opened`, `readonly-mode-typing-refused`, `readonly-mode-save-refused`, `readonly-mode-rename-refused`, `readonly-mode-organize-refused` | `a505f89bcdb5a27fea4e72c38e7c81ef9059a29102e7c93218abecb5a8b49f3a` |

Read-only leg counters: `WINDOW:VOLUME:READ_ONLY` 1, `REJECTED` 3, `COMMITS` 0,
`UNKNOWN` 0, `UNCERTAIN` 0, `WINDOW:BLOCK:WRITES` 0, `FLUSHES` 0.

Client read-only mode counters: `WINDOW:CLIENT_MODE:MATERIAL_READ_ONLY` 1,
`WINDOW:CLIENT_MODE:SERVICE_READ_ONLY` 1, `WINDOW:VOLUME:READ_ONLY` 1, `REJECTED` 0,
`COMMITS` 0, `UNKNOWN` 0, `UNCERTAIN` 0, `WINDOW:BLOCK:READS` 684, `WRITES` 0,
`FLUSHES` 0.

The workflow itself, not only the harness, asserts these values. It also computes the
sha256 of the parent disk and of the stopped read-only-mode disk independently
(`library-readonly-mode-disk-sha256.txt`). Both equal the write leg's disk,
`a44c3dc714a43ce505d49524fabbb06ff2e5342bb9adfc35ca746bc664c6f9e2`.

## Stored evidence

[`run-49891903876/`](run-49891903876/) holds copies of the four leg reports, the two
read-only disk-hash files and `source.json`, taken from the artifact above, so the
evidence does not expire with the artifact. Paths inside them are GitHub-hosted
runner paths.

## Mapping

Evidence levels:
- **H:** the hosted native run above;
- **T:** a host test or host fixture;
- **L:** local KVM development evidence.

The 3 December pack records the earlier hosted runs (47180597482 at `1f625139`,
47194241814 at `849ff6de`). The evidence level for "understandable" is native and
verification evidence (ADR-USER-RESEARCH-END-20261203, #817).

| Acceptance element | Evidence | Level |
|---|---|---|
| Open real native documents | `library-opened`, `library-cold-opened`, `readonly-opened`, `readonly-mode-opened` | H |
| Edit | `library-edited`, `library-revision-saved` | H |
| Rename | `library-named-draft`, `library-saved`, `library-renamed-saved`, then the cold reopen under the new name. Under a read-only grant, rename-then-save is refused (`readonly-rename-save-denied`), and in read-only mode the rename is refused before the service (`readonly-mode-rename-refused`). | H |
| Organize | `library-organized`, still in its collection after `library-cold-list` and `library-cold-search`. Refused under read-only (`readonly-organize-denied`, `readonly-mode-organize-refused`). | H |
| Permissions correct | The read-only grant makes the volume service refuse organize, save and rename-then-save (`REJECTED` 3, `COMMITS` 0). In client read-only mode, Materiaal refuses all four actions itself, so the service sees no mutation (`REJECTED` 0, `COMMITS` 0). | H |
| Specific denial copy | `readonly-organize-denied`, `readonly-save-denied`, `readonly-rename-save-denied` match host images carrying the deny copy of #684. `sr07_deny_has_specific_copy` checks that it differs from the read-only mode copy at 100 % and 200 %. | H; T |
| Visible permission and read-only state | **New.** `readonly-mode-opened`: the document opens in `EditMode::ReadOnly` (counter `MATERIAL_READ_ONLY` 1). The native frame equals the host image of the read-only controller before any action is attempted. The host fixture `native_readonly_mode_oracles` (`ui/native/tests/library_native_fixture.rs`) replays the same disk, content, viewport, input and revision with `EditMode::ReadWrite`, asserts that the opening frame differs in a fixed band of the frame, and asserts that the read-only frame offers no Save activation. A read-write client therefore cannot pass this phase. The following phases show the refusal of typing, save, rename and organize without a service call. Kernel leaf #889, runner leg and hosted step #902. | H; T |
| History correct and understandable | `library-history`, `library-restored`, `library-cold-history`; History reading order fixed by #483 | H; T |
| Location correct and understandable | `library-organized`, `library-search`, `library-cold-list`, `library-cold-search`, `library-cold-content-search` | H |
| Refusals leave stored data unchanged | Both read-only legs: block `WRITES` 0, `FLUSHES` 0. The parent disk, the stopped read-only-mode disk and the write leg's disk share one sha256, computed independently by the workflow. | H |
| Refusal oracle can fail | A negative control with the whole profile writable fails at the first refusal phase (`docs/verification/u03-readonly-refusal-20261202/`). The read-write replay in `native_readonly_mode_oracles` fails the opening frame. | L; T |

## Stated limits

- **Build profiles, not the product image.** No U03 phase ran on the ordinary
  product image (`native-window-session-net`).
  - The write and cold legs run `native-window-session-probe`. That profile is the
    window session (`native-window-session`) plus observation counters for the host
    oracles; it powers off instead of restarting.
  - The product image contains the same window session, including Materiaal and the
    volume service, and adds network, the TPM interface and Settings (volume
    domain 2). Its own smoke and packaged cold-reopen gates exercise it, but not
    these U03 phases.
  - The two read-only legs run test features on top of the probe. The product image
    does not yet offer the user a read-only document or share. That exposure belongs
    to the later sharing and permission work (U05, A03, P04) and is not claimed here.
- **Human understanding.** Human understanding of permissions, history and location
  is measured once, in the final evaluation (U06, ADR-USER-RESEARCH-END-20261203).
- **Compact layouts.** Compact History and collection-name controls at small
  viewports stay with U05 (#630).
- **Hardware.** No physical hardware was used.

## Decision

Every element of the U03 acceptance text now has hosted native evidence on one
`main` commit, with the limits above. Decision (a') of #585 (comment 7390044356)
asked for exactly this: a separate client read-only leg on a test feature that sets
bootstrap word 112. U03 is accepted: 46 → 49 of 100.

The former PR guard role is not staffed. Under AGENTS.md the lead keeps the score
register, so the Builder, as lead integrator, writes this change. CI verifies the
raw run artifacts independently, and this change is not queued before that check is
recorded on its pull request. Rubric, weights and acceptance text are unchanged.

CI verified the raw artifacts independently on #1249
([comment 7785801468](https://github.com/BaryonOS/BaryonOS/pull/1249#issuecomment-7785801468)):
artifact digest, the seven stored files byte-identical to the artifact, report and serial
hashes, raw exit 33 for all four legs, every phase recorded only after its oracle matched,
the counters and the shared disk hash.
