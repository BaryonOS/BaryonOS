# Native SSE2 AI job

This is the first ring-3 AI process using compiler-generated SSE2. It runs a tiny
two-layer Qwen2-style decoder fixture (the `reference-forward` engine on generated
BF16 weights) repeatedly under PIT preemption and publishes the logits' bit patterns
in its private report page. A host run of the same code (`ai-job-expected`) gives
the expected bits. Any difference indicates FPU/SSE state corruption or a
numeric-profile mismatch.

- Target: `x86_64-unknown-linux-gnu`, used only for its hard-float SSE2 ABI. The ELF
  is freestanding and static, with no libc and no Linux syscalls. The only trap is
  `int 0x80`, using yield (1), exit (2) and monotonic ticks (3).
- `build.py` gate: the linked ELF has no undefined symbols. After REX, address-size
  and other prefixes are stripped, every mnemonic must be on a positive allowlist of
  baseline x86-64 integer and SSE/SSE2 instructions. Anything else is rejected,
  including x87, MMX, SSE3+, BMI/POPCNT/LZCNT/TZCNT, any VEX/EVEX form, privileged
  and system instructions, and `syscall`. `int3` is accepted only as linker padding
  between functions: after `ret`/`jmp`, or after a call whose exact target is a
  `core::panicking` item or `rust_begin_unwind`. A call through a RIP-relative slot
  counts only when the slot's link-time value resolves to such a symbol; the slot
  is writable, so this binds the linked image only. This is a bounded
  decoded-mnemonic check, not a formal proof.
- Provenance: the build report records a SHA-256 of this directory and of
  `reference-forward`. The runner recomputes it before launch and after the run,
  because the kernel source fingerprint does not cover these trees.
- Memory quota (L01 R9, slice 3): working memory comes only from kernel heap
  growth (syscall 4, enabled in this profile by `process-memory`). Each job lifetime
  asks for `USER_QUOTA` (2816) more pages. The kernel refuses this with -7 before
  allocating any frame, so no decoding starts and nothing is published. The job
  then asks for one page, which the kernel grants at the first address after the
  16 initial heap pages; the job checks that the page reads zero and accepts a write.
  The observer gets each syscall 4 result from the kernel dispatch, not from the job.
  It requires one refusal followed by one grant per lifetime, `heap_pages == 17` at
  exit, and full frame recovery. In this profile the ABI info word is now 7; the
  `fpu-b` canary accepts 7 as well as 6 and 10. System-wide frame exhaustion (-16)
  is not exercised.
- `mem*` and `rust_eh_personality` are supplied in `src/main.rs`, because the
  target's precompiled `core` expects them from libc.
- Failure paths (L01 R9, slice 1): before its timed loop each job lifetime sends two
  requests through `request()` that must be refused without output. One has more
  tokens than the fixed KV capacity (`CONTEXT`) and is refused with `ContextLimit`
  before any decoding, with zero budget polls. The other is cancelled mid-decode:
  at budget poll 300 of 556 (inside the third token) the job sets a request word
  and yields, the kernel observer writes a cancel word into the job's report page,
  and the engine's `Budget` returns `Cancelled`. `request()` stages rows and copies
  them only on success, so neither refused request changes the caller's buffer.
  The wait for the cancel signal is bounded. The observer runs after every trap,
  so the signal arrives at the job's first yield; after 10,000 yields without it
  (`MAX_CANCEL_WAIT`) the job fails with code 8, and the kernel prints
  `AIJOB:JOB_FAILURE_CODE` and `AIJOB:FAIL:JOB_REPORTED_FAILURE` and exits with a
  failure. The kernel's `BOUNDED_RUN` check (2000 ticks, 20 s) is a second bound
  below the runner's 60 s timeout, so a missing signal ends in a failure word,
  not a gate timeout. The
  kernel prints `AIJOB:RUNn:REFUSED:CONTEXT_LIMIT` and `AIJOB:RUNn:CANCELLED` for each
  run, and only after it has checked the job's outcome words and its own count of
  signals. The kernel does not observe the token count or the decode position:
  "over the context limit" and "mid-decode" rest on the job's own report words,
  and only the cancel signal and its count are kernel-side evidence. The cancel
  word is a test signal from the observer, not a product
  cancellation API. Out-of-memory, a missing model and a wrong digest are not covered.
- Forward pass (L01 R5a): after the refusals, each lifetime runs the
  `reference-forward` model (`src/forward.rs`) over a generated synthetic model:
  2 layers, hidden 32, 4 heads, 2 KV heads, intermediate 64, vocabulary 256, on the
  six byte tokens of "Hello!". Its 53,824 bytes of BF16 weights live in the 16
  initial heap pages, because the report page and the 64 KiB stack cannot hold them;
  a hidden-64 model does not fit that heap. The pass runs 128 times between two tick
  reads, every repetition must give the same digest, then one weight's sign is
  flipped and the digest must change (job codes 11-13 otherwise). The kernel prints
  `AIJOB:RUNn:FORWARD:CORRUPTION_DETECTED` and the `FORWARD_*` words, requires both
  lifetimes to agree and prints `AIJOB:FORWARD:PASS`; the runner requires the clean
  digest, argmax ids, corrupted digest and work to equal the host oracle bit for bit.
  Host tests (`tests/forward.rs`) check the same output bit-exactly against
  `reference-forward` driven directly, and within 1e-5 relative (measured 5.1e-7)
  of an independent f64 implementation; a reversed RoPE rotation or a wrong KV-head
  mapping in that reference fails it. The weights are generated, not loaded: this is
  no Qwen, tokenizer, artifact-verification or quality evidence.
- Capabilities: none. The process has no IPC endpoint or network authority.

Evidence: `native-ai-job` passed natively in QEMU (raw exit 33, `AIJOB:PASS`) locally
on b84c9a21 and in the hosted `native-system` job (run 45895542890) on 00ef4016,
both before the gate hardening in this revision. With the R9 refusal paths it passed
natively in local QEMU TCG (raw exit 33, both refusal markers in each run, run bits
equal to the host oracle) on a working tree based on 99ebae84. A hosted run is pending.
With the observer's cancel write removed, the same run fails (job code 8, raw exit 35);
a rerun of this negative on 27f6bb51 (2026-12-03, local QEMU TCG) printed
`AIJOB:FAIL:JOB_REPORTED_FAILURE` after job code 8, with raw exit 35 and no runner timeout.

Evidence limits: QEMU only, no physical hardware. A single CPU only, with no
SMP or sleep/wake claim. Full Qwen does not fit `USER_QUOTA` (11 MiB per process).
