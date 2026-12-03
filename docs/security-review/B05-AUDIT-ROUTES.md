# B05 audit routes: free and low-cost options (research, 2 December 2026)

**Status: desk research only.** Prepared under owner decision O5 (investigate
free academic and open-source audit options without lowering independence or
quality). Nobody was contacted, and no form, account or application was
created. Public pages were read on 2 December 2026; programmes change, so
recheck every item before relying on it. The project owner chooses routes and
recipients. A route that lowers independence or quality does not satisfy B05,
and AI review never counts.

## Ranked routes

### 1. NLnet "Restack" grant with a security audit as a support service: best match, but there is a likely eligibility blocker

- **What it is.** NLnet runs Restack, the second call of the EU Open Internet
  Stack. The current call closes on 3 January 2027 at 12:00 CET; NGI Zero
  Commons had its final call on 1 June 2026. First grants run from EUR 5k to
  50k, and individuals may apply. All results must be free and open source,
  and the project needs a European dimension. NLnet lists a security audit by
  Radically Open Security (ROS, a non-profit) among its support services.
  Results go to the team confidentially and then through coordinated
  disclosure. Grants above EUR 50k may require a full independent audit by a
  party that Restack allocates.
- **Quality signal.** ROS audits of Rust projects have been published, for
  example sudo-rs (2023: crystal-box review plus fuzzing).
- **Independence.** The funder assigns the auditor, and ROS is a partner of
  the funder. The auditor is independent of the project but not of the
  funder, and the audit scope follows the funded milestones rather than all
  seven boundaries.
- **Blocker to resolve first.** NLnet's generative-AI policy version 2.0
  (20 October 2026) restricts generative AI to read-only use:
  - the proposal and the answers to evaluation questions must be written
    without generative AI, apart from a disclosed accessibility exception;
  - funded work may not use generative AI to produce artefacts of any kind
    (code, design or documentation); read-only use, such as an AI that points
    out issues which humans then fix, is allowed and must be disclosed;
  - the proposal must disclose whether it builds on an existing codebase with
    significant AI-generated code;
  - public disclosure of past and present AI use is the stated minimum.

  This project is developed largely by AI agents under human ownership, so
  the funded milestones would need a human-only authoring workflow. Whether
  NLnet accepts a proposal on top of this existing codebase is not verified.
  B does not judge eligibility; it is the project owner's decision.
- Sources: <https://nlnet.nl/restack/>, <https://nlnet.nl/restack/eligibility/>,
  <https://nlnet.nl/NGI0/services/>,
  <https://nlnet.nl/foundation/policies/generativeAI/2.0/>,
  <https://tweedegolf.nl/en/blog/106/sudo-rs-first-security-audit>.

### 2. University MSc thesis or research internship (Netherlands, Belgium): strong second route, for targeted depth

- **Programmes.** Several groups accept external or commissioned final
  projects with a faculty supervisor and a formal assessment:
  - VU Amsterdam VUSec: 30 EC MSc projects, internal and external;
  - TU Delft Cyber Security: commissioned assignments allowed under the 4TU
    final-project rules;
  - University of Twente (SCS, DACS);
  - Radboud Digital Security: 15 EC internship or 30 EC thesis;
  - UvA SNE/OS3 short research projects. The newest listing read is from
    2023–24.

  No public external-proposal route was found for KU Leuven DistriNet/COSIC.
- **Fit.** These are research questions, not exhaustive audits. Suitable
  topics: fuzzing the DHCP/DNS/ARP parsers or the ELF loader; checking
  capability and IPC invariants; an analysis of the TPM boot path.
- **Cost.** Usually none to the project.
- **Independence and quality conditions:**
  - a university staff member is the first supervisor and the assessor;
  - the project owner is never the supervisor or co-supervisor, which would
    be a conflict of interest;
  - the thesis or a findings report is public;
  - blocking findings get a retest.
- Sources: <https://www.vusec.net/student-projects/>,
  <https://www.4tu.nl/cybsec/course-program/fyp/>,
  <https://rp.os3.nl/2023-2024/index.html>.

### 3. Open Technology Fund Security Lab: weak fit

- **What it is.** Free code, design and cryptography reviews by
  vendors that OTF assigns (for example ROS, Include Security, SRLabs,
  7ASecurity). Reports are published after a disclosure period. Eligibility:
  OTF-funded projects, or projects relevant to internet freedom. A QEMU-only
  research OS is a weak fit. OTF's funding continuity in 2026–27 is uncertain.
- Sources: <https://www.opentech.fund/labs/security-lab/>,
  <https://docs.opentech.fund/otf-application-guidebook/our-labs/security-lab>.

### 4. SIDN fonds "pioniers" grant: possible funding for a small paid review

- **What it is.** Rolling intake of up to EUR 10,000; individuals allowed. The
  2026 theme is "Sterk internet", the impact must be mainly in the
  Netherlands, and the project must finish within six months.
- **Use here.** It could fund a small, scoped paid review, for example of the
  network parsers. The project then chooses and pays the reviewer, so choose
  a firm that publishes its reports. Whether audit costs qualify is
  unverified.
- Source: <https://www.sidnfonds.nl/aanvragen/pioniers>.

### 5. OSTIF: unlikely now

- **What it is.** Managed audits: scoping, a request for proposals, vetted
  firms, quality control, and publication after fixes with a 90-day
  disclosure window. Costs run from USD 30k to 200k, and OSTIF helps find
  sponsors. A sponsor is unlikely without users.
- Sources: <https://ostif.org/get-an-audit/>, <https://ostif.org/category/audits/>.

### Not eligible now (revisit if adoption grows)

These require established use, critical-infrastructure status or a community,
or they include no audit:

- Sovereign Tech Resilience and Sovereign Tech Fund;
- OpenSSF Alpha-Omega (next window 1–31 January 2027);
- the GitHub Secure Open Source Fund.

Sources: <https://www.sovereign.tech/programs/bug-resilience>,
<https://www.sovereign.tech/programs/fund>,
<https://alpha-omega.dev/grants/how-to-apply/>.

## Assessment for the project owner

- **Most promising zero-cost combination:** an NLnet Restack proposal with an
  explicit hardening milestone and a request for the ROS audit, plus one or
  two university thesis topics for boundaries the audit does not cover. The
  NLnet route depends on the generative-AI eligibility question above and
  needs proposal and funded work written without generative AI. If it
  fails, the thesis route remains, and a paid quote (the
  [quote request draft](B05-QUOTE-REQUEST-DRAFT.md)) covers the full seven
  boundaries.
- **Independence safeguards for every route:**
  - fix the scope (`scope.json`) and threat model in writing before the
    review starts;
  - the reviewer declares conflicts of interest;
  - the report is published (after sanitisation under
    ADR-HW-PRIVACY-ISOLATION-20261202), with a retest of blocking findings;
  - AI review stays out of the acceptance evidence.
- **B05 coverage.** A milestone-bound audit or a single thesis may cover only
  part of the seven required boundaries. B05 is met only when every required
  boundary has been externally examined; partial reviews add up.

## Reviewer orientation for the combined package (S09-R8)

Owner decision S09-R8 (2 December 2026, #610) adds S09 as part B of one
external review package ([S09-REVIEW-SCOPE.md](S09-REVIEW-SCOPE.md)) and asks
for orientation across commercial, academic and open-source reviewers. This
is orientation only: nobody was contacted. A free, non-binding quote request
is authorised; anything that costs money, including a paid submission form,
goes to the project owner first.

| Category | Routes | Part A (B05) | Part B (S09) | Cost and independence |
|---|---|---|---|---|
| Commercial | Independent security firms through the [quote request draft](B05-QUOTE-REQUEST-DRAFT.md); Radically Open Security also through route 1 | All seven required boundaries in one engagement | Indicative quote and availability now; audit after the freeze | Paid: every engagement needs separate owner approval; the quote request itself is free |
| Academic | Route 2 (MSc thesis or research internship) | One boundary per thesis, so partial coverage that adds up | A bounded topic such as crash and cache-loss ordering (N11, N12, N25) or the oracle differential (R3) | Free; supervisor declares conflicts; months-long timelines must meet the freeze |
| Open source | Route 1 (NLnet Restack with an audit), route 4 (SIDN fonds funding for a small paid review), route 5 (OSTIF, later) | Milestone-bound audit | A separate milestone after the freeze | Free or grant-funded; the eligibility questions above apply to both parts |

**Selection criteria for both parts:**

- a written conflict-of-interest declaration and public prior reports;
- part A: Rust, kernel, capability-system, TPM and parser experience;
- part B: storage and crash-consistency experience, and review of consent and
  trusted-dialog properties;
- acceptance of a public-source-only engagement, private disclosure through
  GitHub security advisories and a retest of blocking findings.

**Sequencing.** Part A goes first when it is ready. Part B gets an indicative
quote now; its audit runs only on the frozen commit defined in
[S09-REVIEW-SCOPE.md](S09-REVIEW-SCOPE.md). A reviewer for part A is not
required to take part B.

## Not verified on a primary source

- Whether ROS audits are free for Restack grantees, and how deep and long
  they typically are.
- How NLnet applies generative-AI policy 2.0 to a proposal that builds on an
  existing codebase with significant AI-generated code (the FAQ was not read).
- Whether NLnet funds further work on an existing codebase of this kind.
- OTF's 2026–27 operating status and Security Lab timelines.
- Whether the named university groups would host a single-maintainer project,
  KU Leuven's process, and the current OS3 listing.
- Whether SIDN fonds pays for audit costs and whether this project fits its
  theme.
- The traction thresholds of OSTIF and GitHub, and whether Alpha-Omega funds
  audits for new applicants.
- Whether any of the routes covers storage and consent review (part B) as
  well as kernel review.
