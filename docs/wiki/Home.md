# Baryon OS

Baryon OS is an independent operating system in development. It combines its own kernel with a familiar desktop, local control over documents and explicit permissions for apps and services. The initial development target runs on x86_64 in QEMU using UEFI. The [project introduction](https://github.com/BaryonOS/BaryonOS/blob/main/README.md) explains the scope.

**Getting started** Start with [What is Baryon OS?](https://github.com/BaryonOS/BaryonOS/wiki/What-is-Baryon-OS), [Why Baryon?](https://github.com/BaryonOS/BaryonOS/wiki/Why-Baryon), the [FAQ](https://github.com/BaryonOS/BaryonOS/wiki/FAQ) or the [glossary](https://github.com/BaryonOS/BaryonOS/wiki/Glossary). For actual test results, see [project status and roadmap](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap).

## Start with a task

| Goal | Guide |
|---|---|
| Find and reopen a document | [Desktop and Files](https://github.com/BaryonOS/BaryonOS/wiki/Desktop-and-Files) · [Material](https://github.com/BaryonOS/BaryonOS/wiki/Material) · [BYUF](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) |
| Compare the design and the research behind it | [Orbital v2 and accessibility](https://github.com/BaryonOS/BaryonOS/wiki/Orbital-and-accessibility) · [UI and UX research](https://github.com/BaryonOS/BaryonOS/wiki/UI-and-UX-research) · [Illustrated English report](https://github.com/BaryonOS/BaryonOS/blob/main/docs/research/ui-ux-2026-2051.pdf) |
| Open, edit, play or export a file | [Everyday applications](https://github.com/BaryonOS/BaryonOS/wiki/Everyday-applications) · [Format and fidelity](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) |
| Understand what an app may do | [Apps and permissions](https://github.com/BaryonOS/BaryonOS/wiki/Apps-and-permissions) · [Professional applications](https://github.com/BaryonOS/BaryonOS/wiki/Professional-applications) |
| Protect a file or recover from a failed save | [Storage and recovery](https://github.com/BaryonOS/BaryonOS/wiki/Storage-and-recovery) · [Personal storage and synchronisation](https://github.com/BaryonOS/BaryonOS/wiki/Personal-storage) |
| Understand connected use | [Privacy and local-first](https://github.com/BaryonOS/BaryonOS/wiki/Privacy-and-Local-first) · [Networking and privacy](https://github.com/BaryonOS/BaryonOS/wiki/Networking-and-privacy) · [Privacy and security](https://github.com/BaryonOS/BaryonOS/wiki/Privacy-and-security) |
| Understand system boundaries | [Security model](https://github.com/BaryonOS/BaryonOS/wiki/Security-Model) · [Updates and trust](https://github.com/BaryonOS/BaryonOS/wiki/Updates-and-trust) · [Hardware and power](https://github.com/BaryonOS/BaryonOS/wiki/Hardware-and-power) |
| Explore experiments | [Research tracks](https://github.com/BaryonOS/BaryonOS/wiki/Research-Tracks) · [Local AI and quantum execution](https://github.com/BaryonOS/BaryonOS/wiki/Local-AI-and-quantum) |
| Check release requirements | [Roadmap explained](https://github.com/BaryonOS/BaryonOS/wiki/Roadmap-Explained) · [Release and acceptance](https://github.com/BaryonOS/BaryonOS/wiki/Release-and-acceptance) · [Product tasks](https://github.com/BaryonOS/BaryonOS/wiki/Product-tasks) |
| Follow the code | [Architecture overview](https://github.com/BaryonOS/BaryonOS/wiki/Architecture-Overview) · [Architecture and code map](https://github.com/BaryonOS/BaryonOS/wiki/Architecture-and-code-map) · [Repository guide](https://github.com/BaryonOS/BaryonOS/wiki/Repository-Guide) |
| Reproduce an experiment | [Build and run](https://github.com/BaryonOS/BaryonOS/wiki/Build-and-Run) · [Building and testing](https://github.com/BaryonOS/BaryonOS/wiki/Building-and-testing) · [Testing and evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence) |
| Check terms, contribute or correct a page | [Licensing and contributions](https://github.com/BaryonOS/BaryonOS/wiki/Licensing-and-contributions) · [Development workflow](https://github.com/BaryonOS/BaryonOS/wiki/Development-workflow) · [Sources and wiki maintenance](https://github.com/BaryonOS/BaryonOS/wiki/Sources-and-wiki-maintenance) |

## What is available today?

A feature can have a design, a host prototype, a native test in a virtual machine or a result on real hardware. Look for the source revision, the tested profile and what the user actually did. For example, [opening a saved revision in Files](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-files-details.json) and [creating every new document in BYUF](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BYUF.md) have different evidence.

The [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) records integration work. The [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json) and [progress guide](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) describe formal acceptance. The [full release requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md) describe the product still to be demonstrated. Read [licensing](https://github.com/BaryonOS/BaryonOS/blob/main/LICENSING.md) and the [security policy](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md) before using a build.

[Source code](https://github.com/BaryonOS/BaryonOS/tree/main) · [Decisions](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DECISIONS.md) · [Issues](https://github.com/BaryonOS/BaryonOS/issues) · [Pull requests](https://github.com/BaryonOS/BaryonOS/pulls) · [Actions](https://github.com/BaryonOS/BaryonOS/actions)
