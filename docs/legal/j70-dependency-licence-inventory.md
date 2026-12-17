# J-70 Rust dependency licence inventory

> **DRAFT — inventory, not legal advice.** Prepared by Specialist J
> (AI-assisted). The scan is a deterministic tool result (`j-observed`). The
> conclusions are `judgement`.

**Recorded:** 2026-12-16. Source: `main` at `9d4a0738a` plus the #1200 branch,
which changes no manifest or lockfile.

## 1. Method

`cargo +1.90.0 deny --manifest-path <workspace>/Cargo.toml --offline list -l license -f json`
(cargo-deny 0.22.3, default configuration, no `deny.toml`) was run for every
tracked `Cargo.lock` with a sibling `Cargo.toml`, outside vendored and
third-party trees. All 79 workspaces were scanned; none failed.

Limits:

- The list covers all dependency kinds and targets, including build,
  development and host-only test dependencies. A crate in the list is not
  necessarily in a shipped image.
- A licence expression with alternatives (`A OR B`) is reported once per
  alternative.
- Vendored trees (`services/*/vendor/`, `experiments/quantum/third-party/`) are
  covered by `THIRD-PARTY.md` and their own notices, not by this scan.

## 2. Third-party licences found

| Licence | Crates (incl. alternatives) | Obligation for a binary release |
|---|---|---|
| MIT | 268 | include the copyright and licence notice |
| Apache-2.0 | 224 | include the licence and any NOTICE file |
| Zlib | 12 | no notice duty in binaries; do not misrepresent origin |
| Unlicense | 7 | none |
| Unicode-3.0 | 5 | include the notice |
| BSD-3-Clause | 5 | include the notice; no endorsement |
| ISC | 5 | include the notice |
| Apache-2.0 WITH LLVM-exception | 4 | as Apache-2.0; the exception relaxes binary notice duties |
| 0BSD, MIT-0, CC0-1.0 | 3, 3, 2 | none |
| BSD-2-Clause, BSD-1-Clause | 2, 1 | include the notice (BSD-1-Clause: source only) |
| BSL-1.0 | 1 | none for binaries |
| LGPL-2.1-or-later | 2 (`r-efi` 5.3.0, 6.0.0) | none: `r-efi` is offered as `MIT OR Apache-2.0 OR LGPL-2.1-or-later`, and the release elects MIT or Apache-2.0 |

No GPL, AGPL, MPL, EPL, CDDL, SSPL, BUSL or unknown third-party licence was
found in the Rust dependency graph. The only copyleft duties for a binary
preview remain QEMU and SeaBIOS when bundled
([binary-preview distribution](j70-binary-preview-distribution.md)).

## 3. First-party crates without licence metadata

105 first-party crates have no `license` or `license-file` field. cargo-deny
reports them as unlicensed, and `tools/sbom.py` reports most SBOM components
as licence-unrecorded. Many of these crates still carry the former project
name in their package name (`nieuw-os-*`).

Effect: no legal defect, because the repository licence applies. The gap shows
up in SBOMs and in any future registry publication.

Proposal, smallest first (no change made):

1. Let `tools/sbom.py` record workspace path crates as first-party under
   `LicenseRef-BaryonOS-Proprietary`. That is one tool change, no manifest
   churn and no native CI fan-out (owner of the tool: CI).
2. Add `license-file` or `publish = false` only when a crate is first published
   or packaged on its own.
3. Rename `nieuw-os-*` packages only as part of ordinary engineering work; the
   old name has no legal effect, but the product name is exactly "Baryon OS".

## 4. Next checks

- Release SBOM per shipped image: only crates actually linked into the image,
  with their notice files (release-engineering requirements R-3 and R-6;
  CRA technical documentation).
- Apache-2.0 NOTICE files: collect them during the release build.
- Repeat this scan when a lockfile changes; a `deny.toml` licence allowlist in
  CI would make it automatic (proposal to CI, no cost).
