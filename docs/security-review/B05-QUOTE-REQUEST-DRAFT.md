# B05 and S09 quote request (DRAFT — NOT SENT)

**Do not send.** This is a template for the project owner (owner decisions O5 and
S09-R8, 2 December 2026). Only the project owner sends it, after choosing recipients,
adding contact details and approving the text. Specialists and agents never
send it, attach it to a form or contact a reviewer (ADR-HW-PRIVACY-ISOLATION-20261202).
The text names no budget; the owner decides whether to state one. The owner
authorised a free, non-binding quote request. If sending it, or any form or
platform used to send it, costs money, it goes back to the owner first.

Placeholders in `[brackets]` are filled in by the owner.

---

**Subject:** Request for quotation — independent security review of an open-source Rust OS kernel (QEMU test profiles), two separately priced parts

Dear [recipient],

Baryon OS is an independent, open-source operating-system research project
with its own x86_64 kernel written in Rust (`no_std`), an own UEFI loader and
capability-based IPC. The public repository is
<https://github.com/BaryonOS/BaryonOS>. No external human security review has
taken place yet. We are requesting a quotation for one.

**Part A scope.** Seven required trust boundaries and three optional ones, defined in
the review package
(`docs/security-review/B05-EXTERNAL-REVIEW-PACKAGE.md`, machine-readable
inventory `docs/security-review/scope.json`, baseline commit `6d1cfe01`):

- **Required:**
  - system calls and usercopy;
  - IPC message bounds;
  - the capability engine;
  - the VirtIO/DMA kernel transport;
  - DHCP, DNS and ARP parsers;
  - the ELF loader;
  - keyring recovery.
- **Optional (please price separately):**
  - the TPM 2.0 boot path (loader and CRB driver);
  - the cold-freshness anchor authority (host model);
  - the keyring LOCK syscall and its key-state commit relay.

All work uses public source code and QEMU/OVMF/swtpm test profiles. There is
no production deployment, no production key and no physical hardware in scope.

**Part B scope (please quote separately).** S09 backup, recovery and data
export: the destination service, the volume-service bindings, the binding and
revocation lifecycle, the trusted consent dialog, owner binding per backup
registration, the FORMAT entropy route with the kernel write latch, and the
independent test oracle (`docs/security-review/S09-REVIEW-SCOPE.md`). Part B
is still being implemented. We ask for an indicative quote and an
availability window now; the review itself starts only on a frozen commit
that we name once the implementation and its QEMU evidence are complete.
Parts A and B may go to different reviewers and need separate conclusions;
part A does not wait for part B.

**Expected deliverables:**

1. a written report with methodology, depth per boundary and reproducible
   findings;
2. each finding classified as blocking or non-blocking (your severity scale
   welcome);
3. a retest of blocking findings after our fixes;
4. your selection of invariants that need stronger machine checking;
5. a summary suitable for publication. Publication terms are agreed in
   advance;
6. a separate conclusion for part A and for part B.

**Please include in your quotation:**

- methodology and tools;
- the team and its relevant experience (Rust, kernels, capability systems,
  TPM, parsers), with links to public reports you may share;
- a written conflict-of-interest declaration;
- estimated effort per boundary (person-days), separately for the optional
  boundaries, for part B and for each retest;
- earliest start date and duration;
- price and payment terms, or eligibility for a funded or pro-bono programme;
- disclosure handling (we use GitHub private security advisories) and
  publication terms for the report;
- data handling: we share public source only. We provide no remote access to
  private systems and exchange no personal data beyond the contact needed for
  this request.

This request implies no commitment. Any engagement follows a separate written
agreement.

Kind regards,
[owner name and contact, added by the owner]

---

## Recipient shortlist

The project owner chooses the recipients. Candidates and their independence
and quality notes are in [B05-AUDIT-ROUTES.md](B05-AUDIT-ROUTES.md). Contact
details are not recorded in the repository. Reviewer orientation by category
(commercial, academic, open source) for both parts is in the same file.
