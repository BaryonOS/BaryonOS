# English GitHub Wiki source

The [public Wiki](https://github.com/BaryonOS/BaryonOS/wiki) introduces the system in English. Its [original brief](https://github.com/BaryonOS/BaryonOS/issues/277) separates explanations from the repository's versioned specifications, acceptance register and evidence. The index includes both the original concept pages and the longer guides previously maintained only in the Wiki. Wiki text follows the [editorial standard](EDITORIAL-STANDARD.md).

## Review locally

### Start here

- [Home](wiki/Home.md)
- [What is Baryon OS?](wiki/What-is-Baryon-OS.md)
- [Why Baryon?](wiki/Why-Baryon.md)
- [FAQ](wiki/FAQ.md)
- [Glossary](wiki/Glossary.md)
- [Project status and roadmap](wiki/Project-status-and-roadmap.md)

### Desktop and applications

- [Desktop and Files](wiki/Desktop-and-Files.md) — Find a document, inspect its history and understand what survives a restart.
- [Material](wiki/Material.md)
- [Baryon Universal Format](wiki/Baryon-Universal-Format.md) — Understand first save, existing files, mixed projects and export.
- [Everyday applications](wiki/Everyday-applications.md) — Identify the basic application requirements and the evidence behind each example.
- [Professional applications](wiki/Professional-applications.md) — Browse the 32 application areas and 401 workflow checks.
- [Apps, installation and the SDK](wiki/Apps-and-permissions.md) — Separate installation from permission to use a file, helper or network destination.
- [Orbital v2 and accessibility](wiki/Orbital-and-accessibility.md) — Follow the design, keyboard, assistive technology and sound requirements.

### Data and trust

- [Privacy and Local-first](wiki/Privacy-and-Local-first.md)
- [Privacy and security](wiki/Privacy-and-security.md)
- [Storage, backup and recovery](wiki/Storage-and-recovery.md) — Distinguish a saved revision, an independent backup and restoration after a failure.
- [Personal storage and synchronisation](wiki/Personal-storage.md) — Follow pairing, offline changes, shared space and the limits of revocation.
- [Networking and privacy](wiki/Networking-and-privacy.md) — Distinguish connectivity, server identity, permission and what an observer can infer.
- [Security Model](wiki/Security-Model.md)
- [Updates, startup and recovery](wiki/Updates-and-trust.md) — Understand signed updates, trial boot and the limits of technical review.

### Technology and research

- [Architecture Overview](wiki/Architecture-Overview.md)
- [Architecture and code map](wiki/Architecture-and-code-map.md)
- [Hardware, drivers and power](wiki/Hardware-and-power.md) — Trace input, display, networking, sleep and the limits of VM evidence.
- [Local AI and quantum execution](wiki/Local-AI-and-quantum.md) — Compare local inference, the native simulator and research on physical hardware.
- [UI and UX research](wiki/UI-and-UX-research.md) — Read the illustrated report and trace a forecast to a testable design question.
- [Research Tracks](wiki/Research-Tracks.md)

### Release and evidence

- [Roadmap Explained](wiki/Roadmap-Explained.md)
- [Release and acceptance](wiki/Release-and-acceptance.md) — Distinguish release profiles, acceptance criteria and the seven cross-system checks.
- [Product tasks and privacy checks](wiki/Product-tasks.md) — Look up a numbered case, its profile and the outcome to verify.
- [Testing and Evidence](wiki/Testing-and-Evidence.md)

### Development

- [Repository Guide](wiki/Repository-Guide.md)
- [Build and Run](wiki/Build-and-Run.md)
- [Building and testing](wiki/Building-and-testing.md)
- [Development workflow](wiki/Development-workflow.md)
- [Licensing and contributions](wiki/Licensing-and-contributions.md) — Find the terms for a revision, third-party notices and the contribution process.
- [Sources and wiki maintenance](wiki/Sources-and-wiki-maintenance.md)

[Sidebar](wiki/_Sidebar.md) · [Footer](wiki/_Footer.md)

## Publication after review

The Markdown files under `docs/wiki/` are the reviewable page sources. Page links use the published Wiki URLs. Repository links to `main` follow current contracts. Historical evidence keeps its source revision or links to a dated record.

1. Check the relevant changes on `main` and compare the current Wiki head with the last published revision. Preserve edits made directly in the Wiki.
2. Check Home and sidebar coverage, compatibility links, repository paths, heading anchors and the limits of each claim. Review the source change through the usual pull request process.
3. After integration, copy only the reviewed `docs/wiki/*.md` files to the root of the separate Wiki checkout. Preserve the six compatibility pages under their original names. Do not copy this index, entire specifications or reports.
4. Review the Wiki diff and publish by a normal fast-forward update. Verify the remote revision and compare its blobs with the reviewed source. A change to this repository does not publish to the Wiki automatically.
