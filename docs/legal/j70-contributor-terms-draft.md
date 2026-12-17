# J-70 contributor terms — draft (D-6)

> **DRAFT — not in force and not legal advice.** Prepared by Specialist J
> (AI-assisted). Until the owner approves terms, contributions from persons
> other than the project owner are not accepted (`LICENSING.md`). Bug
> reports, feedback, suggestions and vulnerability reports remain welcome and
> need no terms.

## 1. Design choices (`judgement`)

| Choice | Proposal | Reason |
|---|---|---|
| Licence or assignment | A broad **licence** from the contributor, not a copyright transfer | A transfer under Dutch law needs a deed (Auteurswet art. 2(2)); a licence is simpler and enough for commercial distribution |
| Scope of the licence | Perpetual, worldwide, irrevocable, royalty-free, sublicensable, including the right to distribute under any terms, open or proprietary | Keeps the source-available and paid model possible, including later licence changes |
| Patents | Licence to patents that the contribution necessarily infringes | Standard practice; prevents patent claims on accepted code |
| Origin | Contributor confirms the work is theirs or may be submitted, and names third-party material and its licence | Replaces a heavy audit; mirrors the Developer Certificate of Origin |
| Employer | Contributor confirms an employer or client has no rights in it, or has consented | Covers Auteurswet art. 7 |
| AI assistance | Contributor states material AI assistance and confirms the tool's terms allow the submission | Consistent with the owner's own records (D-3, D-4) |
| Moral rights | Untouched; attribution in the history is kept | Moral rights cannot be waived in full under Dutch law (*to verify*) |
| Retroactivity | None: applies only to contributions submitted after publication | Owner instruction; earlier MPL-2.0 grants stay as they are |
| Process | One-time acceptance by a statement in the first pull request, or a sign-off line per commit | No paid service or GitHub App is needed; a CLA app needs owner approval |

## 2. Draft terms

**Baryon OS Contributor Terms, version 0.1 (draft)**

1. These terms apply to any code, documentation, design or other material
   ("Contribution") that you submit to the Baryon OS repository after
   [publication date]. They do not apply to earlier contributions.
2. You keep the copyright in your Contribution.
3. You grant [LICENSOR LEGAL NAME] ("we") a perpetual, worldwide,
   non-exclusive, royalty-free, irrevocable licence to use, reproduce,
   modify, distribute, publish and sublicense your Contribution, under any
   terms we choose, including proprietary and commercial terms.
4. You grant us and recipients of Baryon OS a perpetual, worldwide,
   royalty-free, irrevocable licence under any patent you own or control
   that your Contribution, on its own or combined with Baryon OS as
   submitted, necessarily infringes.
5. You confirm that:
   a. you created the Contribution, or you have the right to submit it under
      these terms;
   b. any third-party material in it is identified with its licence, and that
      licence allows its inclusion;
   c. no employer, client or other person has rights in the Contribution that
      conflict with these terms, or that person has consented in writing;
   d. you have disclosed material use of AI tools and their terms allow you
      to submit the output.
6. We may decide not to use your Contribution. We have no obligation to pay
   for it, unless agreed otherwise in writing [counsel: Auteurswet
   art. 25c on fair remuneration, Q-19].
7. Dutch law applies. Mandatory consumer and author protections are not
   affected.

Acceptance: "I accept the Baryon OS Contributor Terms version [x]" in the
first pull request, and `Signed-off-by:` on each commit.

## 3. Open points

| ID | Point |
|---|---|
| Q-19 | Counsel: do the Dutch author-contract rules (Auteurswet art. 25b–25h, including fair remuneration and the non-use dissolution right) apply to free inbound licences of this kind, and does that affect clause 3? |
| — | Owner: approve the terms, the acceptance process and the date they take effect; until then the pause in `LICENSING.md` continues. |
