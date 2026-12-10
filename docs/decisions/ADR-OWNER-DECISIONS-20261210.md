# ADR-OWNER-DECISIONS-20261210 — TPM root-cause repair, CI queue mandate, FR-A04 PDF engine, FR-A05 browser engine and Friday inclusion rules

**Status:** accepted (category A, decided by the project owner). This ADR
records five binding project-owner decisions of 10 December 2026, relayed by
the PR guard in
[issue 503, comment 7581262236](https://github.com/BaryonOS/BaryonOS/issues/503#issuecomment-7581262236)
(about 09:21Z, `date -u`). G records them under ADR-GOVERNANCE-AUTONOMY-20261127,
item 6. It changes no score, criterion, weight or acceptance requirement.

**Decision:**

1. **TPM CRB intermittent failure (native-system).** The step "Actual TPM CRB
   MMIO property query release and absent-device quarantine" is not
   quarantined, disabled, skipped or relaxed, and no blanket timeout increase
   hides it. B repairs the actual root cause structurally, with CI and K where
   needed: classify the failure as infrastructure, timing or a real TPM
   implementation fault, fix that cause and add a targeted regression test.
   Independent work continues meanwhile.
2. **Merge queue for #947, #890 and #971.** CI enqueues its own pull requests
   under its existing mandate. #947 respects its dependency on #934. #890 has
   landed (`0dbe3021`) and is not reopened or reimplemented. #971 lands after
   the required B review and green applicable checks. Another owner's pull
   request still requires an explicit ownership transfer. There are no manual
   merges outside the queue and no bypasses. Regular queue actions need no new
   approval.
3. **FR-A04 PDF engine.** The PDF viewer uses a maintained pure-Rust PDF stack
   in an isolated ring-3 process; Hayro is the first candidate. J checks
   licences and provenance; B reviews parser safety and the sandbox boundary.
   The evaluation verifies `no_std`/`alloc` fit, memory use, rendering
   correctness and performance. The viewer provides multiple pages, zoom,
   navigation, search, text selection and accessible controls per the product
   requirements, with bounded handling of corrupt, malicious and very large
   files. No self-built full PDF engine. The renderer interface stays
   independent enough to adopt PDFium later, when the platform layer is ready
   and PDFium shows a demonstrable benefit.
4. **FR-A05 browser engine.** Chromium/Blink is the final engine, using the
   Content layer and a project-own Ozone platform integration. Servo is a
   fallback only if Chromium proves demonstrably infeasible; a project-own
   minimal browser engine is not a final alternative. The shared platform work
   starts now, split as follows:
   - K: multithreading, process capacity and scalable memory management.
   - K + B: capability-safe shared memory (or an equally safe alternative);
     ADR and security review first.
   - K + A: target triple, libc/POSIX compatibility layer and C++ runtime;
     investigate reuse of maintained components.
   - N + B: sockets, readiness notification, WebPKI, IPv6 and revocable
     per-origin network permissions.
   - U: font service, compositor integration and trusted user interactions.
   - A: the Chromium port, sandbox integration and the native Orbitaal browser
     UI.

   The project's own kernel stays. These facilities are designed for reuse by
   other apps. No mandatory Google services, no unwanted telemetry and no
   relaxation of the Security Floor.
5. **Friday candidate inclusion.** The PDF viewer is included only if it is
   actually functional, safe and verified. For the browser, only the clearly
   labelled download portal is allowed, if it works safely, and it is not
   presented as a full browser. FR-A04 and FR-A05 stay open until their full
   acceptance conditions are met. Long-term work runs in parallel and does not
   block the integrated Friday candidate.

**Consequences:** B owns the TPM repair and its regression test; CI owns the
queue actions in item 2; J, B, A, K, N and U own the work assigned in items 3
and 4 and map it to their own matrix rows. New shared-memory and
network-permission interfaces need their own ADR and security review before
implementation.

**Rollback:** only by a new decision of the project owner. Reverting this file
does not authorise quarantining the TPM step or changing the engine choices.
