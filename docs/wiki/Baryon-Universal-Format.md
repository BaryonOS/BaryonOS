# Baryon Universal Format

**BYUF** is the Baryon Universal Format. The [release contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BYUF.md) assigns the **.byuf** suffix to new native documents and projects on their first ordinary save, including a short note. The SDK implements the default for callers of `Broker::create`. The [implementation assessment](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-byuf-release-standard.json) leaves the connected native application workflow open.

## What should happen to a file?

| Action | Required result |
|---|---|
| Start a note called Orchard | Save as `Orchard.byuf` with one suffix, a confirmed revision and a name visible in Files. Reopen after restarting. |
| Open an existing document | Preserve its format. Opening alone must leave the original and the disk layout unchanged. |
| Edit an imported format | Save in that format if the editor can preserve it faithfully. Otherwise explain the limitation and offer **Save a copy**. |
| Change a table in a mixed project | Preserve the remaining parts, including the source image, comments and unknown optional records. Reject a stale write. |
| Export to another tool | Display the destination, permissions and any omissions before writing a separate copy. Check the recipient's output. |

Code, executables, raw media, system files and third-party formats retain their own contracts. A stored original can preserve bytes while the ability to edit its contents is still missing.

## Parts, permissions and recovery

The [wire specification](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/byuf/BYUF.md) distinguishes a mutable project (PRV1) from an immutable transfer (BYUF1.1S). A directory makes selected reads possible. A reader must validate the structure and authenticate a requested part before presenting it. Reading one part cannot establish the integrity of every other part. Embedded records supply data. They cannot provide an executable decoder or run a macro.

The release requirements separate search, reading and export. Finding a term in an authorised index must confer no right to open the corresponding part. Locking ends the session and invalidates old handles. A failed save must retain the original. Recovery after interruption must identify a confirmed revision and make conflicts explicit. The [acceptance cases](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BYUF.md#user-operations-and-acceptance) include keyboard and assistive use.

## Current size and restore limits

The [small SDK profile](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BYUF.md#current-interfaces-and-limits) holds one Markdown part, a tab-separated index and at most one PNG. The 64,896-byte encrypted limit includes framing. The volume revision advances when a snapshot is replaced. The inner project revision starts at one for each replacement.

History needs special care. The ordinary volume restore gives old bytes a new revision, while a protected project's records remain bound to their original revision. Direct restoration is therefore unsuitable. A trusted broker must verify the authorised older version and protect the content as a new revision. History and trash restore for these projects remain open.

## Longer-term direction

The [design targets](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BYUF.md#product-direction-beyond-the-first-profile) cover cross-tool projects, durable reading, optional local indexing, revision history, links to authorised revisions, recipient protection, repair and resource budgets. Each extension needs a compatible profile, migration path and measured benefit. The [experiment](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/byuf/README.md) and [measurements](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/byuf/REPORT.md) identify what was exercised. The release test must still connect Files, the editor, restart and export on one disposable volume.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
