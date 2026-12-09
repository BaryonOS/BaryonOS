# Exact-image named symbol screen

Selected source commit:
`7c42143e63d06b5487a0a48542f97f59f6082bb0`. The
[record](../../legal/j20-linked-symbols.json) is derived from the exact
published outer artifact SHA-256
`d288a6a4349ff616139060a70c32f4d5a9cff21d4249f7dbb40a557229d20ab2`.
It checks the package's 20 files and seven embedded ELF spans before running
`nm -C --defined-only` on the kernel, those seven ELFs and the UEFI loader PE.
Candidate crate names and explicitly declared library/binary target names
come from the 55-package Cargo graph at the selected source commit. The audit
separates a namespace at the start of a defined symbol from a namespace
mentioned only inside another symbol's generic type.

On 2026-12-04 UTC, both commands exited **0**:

```sh
python3 -B docs/verification/j-linked-symbols-2026-12-04/audit_symbols.py SOURCE_CHECKOUT ARTIFACT_ZIP --write
python3 -B docs/verification/j-linked-symbols-2026-12-04/audit_symbols.py SOURCE_CHECKOUT ARTIFACT_ZIP --check
```

They reported `executables=9 candidates=55 direct=38 mentions_only=5`.
Direct defined symbols were found for 28 project packages, eight registry
candidates and both vendored candidates. Five further registry namespaces
occur only in another symbol's type; this is weaker evidence. The exact
keyring-service ELF has three direct `chacha20poly1305`, four `poly1305`, six
`hkdf` and two `hmac` matches. The native-compositor ELF has three direct
`noto_sans_mono_bitmap` matches. The loader PE yielded zero named symbols.
The 12 candidates without any namespace matches remain unresolved, as do
the exact package versions and any code inlined into other symbols. This is
positive namespace evidence for 38 candidates, not a complete link graph or
a final bundled/build-only classification.

Negative checks used an incorrect source checkout and an incorrect artifact;
each exited **1** as expected. The first rejected the source HEAD; the
second rejected the outer SHA-256. `python3 -B tools/progress.py --check` and
the privacy scan are recorded in the PR verification table.

**NOT RUN:** DWARF-based provenance (the images have no DWARF sections),
instruction-level source matching, analysis of inlined/stripped code,
verification of each candidate's final version and licence election, or a
complete image component classification. A missing symbol cannot prove a
component was omitted.
