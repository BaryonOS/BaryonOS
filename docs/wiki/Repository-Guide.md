# Repository Guide

The [repository introduction](https://github.com/BaryonOS/BaryonOS/blob/main/README.md) and [architecture](https://github.com/BaryonOS/BaryonOS/blob/main/docs/ARCHITECTURE.md) are the starting points for the source layout.

| Location | Reading purpose |
|---|---|
| [boot/](https://github.com/BaryonOS/BaryonOS/tree/main/boot) | Loader and boot handoff |
| [kernel/](https://github.com/BaryonOS/BaryonOS/tree/main/kernel) | Privileged kernel implementation |
| [crates/](https://github.com/BaryonOS/BaryonOS/tree/main/crates) | Shared contracts and reusable logic |
| [drivers/](https://github.com/BaryonOS/BaryonOS/tree/main/drivers) | Device implementations and bounded probes |
| [services/](https://github.com/BaryonOS/BaryonOS/tree/main/services) | System services and separately labeled host prototypes |
| [sdk/](https://github.com/BaryonOS/BaryonOS/tree/main/sdk) | App-facing interfaces, runtime and example apps |
| [ui/](https://github.com/BaryonOS/BaryonOS/tree/main/ui) | UI components and separately labeled prototypes |
| [tests/](https://github.com/BaryonOS/BaryonOS/tree/main/tests) and [tools/](https://github.com/BaryonOS/BaryonOS/tree/main/tools) | Tests, build tools and execution harnesses |
| [experiments/](https://github.com/BaryonOS/BaryonOS/tree/main/experiments) | Research implementations |
| [docs/](https://github.com/BaryonOS/BaryonOS/tree/main/docs) | Contracts, research, status and verification records |

Folder presence alone does not establish native integration. Follow component READMEs and [project state](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) for evidence boundaries. Before contributing, read [CONTRIBUTING](https://github.com/BaryonOS/BaryonOS/blob/main/CONTRIBUTING.md) and applicable [project instructions](https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md). Licensing follows [LICENSING](https://github.com/BaryonOS/BaryonOS/blob/main/LICENSING.md); security reports follow [SECURITY](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md).

## Find the right source

| Need | Starting points |
|---|---|
| Understand the product and navigate the documentation | [Product and sovereignty](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PRODUCT-AND-SOVEREIGNTY.md), [design ambition](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DESIGN-AMBITION.md), [documentation index](https://github.com/BaryonOS/BaryonOS/blob/main/docs/project-docs/index.md) |
| Check a product requirement | [Functional release matrix](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md), [product cases](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md), [professional applications](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/SUITE-TASKS.md) |
| Trace the reason for a rule | [Decision register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DECISIONS.md), [individual decisions](https://github.com/BaryonOS/BaryonOS/tree/main/docs/decisions), [change history](https://github.com/BaryonOS/BaryonOS/blob/main/CHANGELOG.md) |
| Check a service boundary | [Implementation specifications](https://github.com/BaryonOS/BaryonOS/tree/main/docs/implementation), [contracts](https://github.com/BaryonOS/BaryonOS/tree/main/docs/contracts), [SDK examples](https://github.com/BaryonOS/BaryonOS/tree/main/sdk/examples), [user processes](https://github.com/BaryonOS/BaryonOS/blob/main/userspace/README.md) |
| Review the user experience | [Design index](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/README.md), [interaction research](https://github.com/BaryonOS/BaryonOS/blob/main/docs/research/README.md), [native UI](https://github.com/BaryonOS/BaryonOS/blob/main/ui/native/README.md), [prototypes](https://github.com/BaryonOS/BaryonOS/blob/main/ui/prototype/README.md), [audio sources](https://github.com/BaryonOS/BaryonOS/blob/main/ui/sounds/1.3.0/README.md) |
| Trace a result back to a build | [Verification reports](https://github.com/BaryonOS/BaryonOS/tree/main/docs/verification), [CI evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CI-EVIDENCE.md), [assessment records](https://github.com/BaryonOS/BaryonOS/tree/main/docs/progress/assessments) |
| Compare older findings with current decisions | [Completeness review](https://github.com/BaryonOS/BaryonOS/blob/main/docs/audit/os-completeness/ENGLISH.md), [audit reports](https://github.com/BaryonOS/BaryonOS/blob/main/docs/audits/README.md), [historical records](https://github.com/BaryonOS/BaryonOS/tree/main/docs/history), [release inputs](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/FR-R01-R04-INPUTS.md) |
| Check reuse and distribution | [Licensing and contributions](https://github.com/BaryonOS/BaryonOS/wiki/Licensing-and-contributions), [dependencies](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DEPENDENCIES.md), [third-party notices](https://github.com/BaryonOS/BaryonOS/blob/main/THIRD-PARTY.md) |

## Further reading for maintainers

The [supplementary release brief](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE-CONTEXT.md) gives background to the [work queue](https://github.com/BaryonOS/BaryonOS/blob/main/docs/WORK-QUEUE.md). The [knowledge map](https://github.com/BaryonOS/BaryonOS/blob/main/docs/KNOWLEDGE-MAP.md) and [OS development reading route](https://github.com/BaryonOS/BaryonOS/blob/main/docs/OSDEV-LEERROUTE.md) are learning resources. For local setup, compare the [client guide](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CODEX-START.md), [parity checklist](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CODEX-PARITY.md), [Token Guard usage](https://github.com/BaryonOS/BaryonOS/blob/main/docs/TOKEN-GUARD.md) and [quality checks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/TOKEN-GUARD-QUALITY.md). The [KVM pilot](https://github.com/BaryonOS/BaryonOS/blob/main/docs/CI-KVM-PILOT.md) describes an experimental environment. The [publication audit](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PUBLICATION-AUDIT.md) covers a different question about repository history and published artefacts.

Read the status at the top of each document. A dated proposal can remain valuable background after the implementation has changed. Check the source commit and execution environment before reusing a result.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Canonical project status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)
