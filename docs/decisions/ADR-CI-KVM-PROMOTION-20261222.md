# ADR-CI-KVM-PROMOTION-20261222 — Promotion of single merge-group gates from TCG to KVM

**Status:** proposed. The project owner authorised a phased transition on
22 December 2026
([#494](https://github.com/BaryonOS/BaryonOS/issues/494#issuecomment-7948028634)).
The numbers and the procedure below are the CI workstream's proposal and take
effect after independent D2 review. This ADR promotes no gate.

## Context

Every required native gate runs under TCG. The only required KVM job is the twin
of `native-scale2`, which runs beside its TCG leg and does not replace it.

- **Fault detection is not demonstrated.** Over 3 to 22 December one failure
  inside `native-scale2` was rejected by both accelerators (run 49003745140).
  In run 47142477770 TCG hit its 2,700 s deadline while KVM passed. No phase stuck:
  the 59 phases it reached were spread over 2,662 s, against 518 s in a passing TCG run
  (47188625510) and 1,495 s in a slow passing one (47187988088). The evidence points to
  a slow runner, not to a behavioural difference; the runner itself was not measured.
- **The `system` difference of 10 December was a pilot fault, not a KVM one.** In run
  48541670965 the gate itself passed under KVM. The pilot's report check then expected
  2 reports, while the gate had grown to 6. The relay-count messages in that log are the
  gate's own cross-checks, which must reject each log under another case's evaluator.
  Run 51051559610 shows the same on `2b3cee2ca`. The count is now pinned to the gate.
- **Promotion helps only on the critical path.** In 35 clean merge groups of 20 to
  22 December the last gates were the window session workflow (15), the volume
  acceptance (10), CodeQL (9) and CI (1). `native-scale2` itself was never the
  limit in the groups examined job by job, so promoting it would save no lead time.

**Decision:**

1. **One gate at a time.** Each promotion is its own pull request, names one job
   and links the evidence below. Gates that must stay on TCG are deterministic and
   instruction-count tests, CPU- and architecture-specific emulation, and tests
   whose timing, interrupts or fault injection depend on TCG.
2. **Promotion criteria.** All of them hold for that gate:
   - *Same test.* Both accelerators run the same command, image, stages and
     assertions. Every KVM report shows `-accel kvm`; a report without it fails.
   - *Agreement.* At least 100 consecutive pairs on identical commits, over at
     least five days, without an unexplained difference in verdict. A difference
     is explained only by a root cause in an issue. After a fix that touches the
     gate, the count starts again. A hundred pairs without a difference bound the
     rate of differences at about 3 % (95 % confidence). That supports the other
     criteria; it does not prove equivalence.
   - *Fault detection.* A set of seeded faults covers every class of assertion in
     the gate and includes a guest that hangs, not only guests that report a wrong
     result. Both accelerators reject each fault for the same reason; the exit
     status alone is not enough. Seeded commits never become a pull request.
   - *Difference review.* CPU features, timing, interrupts, TPM and memory
     management are assessed for that gate, with the outcome recorded.
   - *Independent TCG.* The same gate runs under TCG on pushes to `main`, nightly
     and for a release, and its failure is reported, before the promotion lands.
   - *Benefit.* Measurements show the gate on the critical path of merge groups.
   - *D2 review* by someone other than the author of the promotion.
3. **Fallback.** A promoted job may run TCG instead only when its accelerator check
   fails before the first guest starts (`/dev/kvm` absent, not readable or not
   writable). The same job then runs the full gate under TCG on the same commit and
   records the reason. After a guest has started there is no fallback: a failure,
   timeout or missing report fails the job. The job's time limit must fit the full
   TCG run, or every fallback would end as a timeout. Jobs that are not promoted keep the
   rule in `docs/CI-KVM-PILOT.md` that KVM never falls back.
4. **After promotion.** Lead time, failures and fallbacks are compared with the
   baseline after two weeks, and the result is recorded in #494.

## Consequences

- `volume-acceptance.yml` and `storage-resilience.yml` have no push or nightly run
  today. Either needs one before its gate can meet the independent-TCG criterion.
- The volume gate is the first candidate with a measurable benefit. The known `system`
  difference is explained, and the TCG timeout in run 47142477770 fits a slow runner.
- Until a gate meets every criterion, its required pre-merge TCG run stays.

**Rollback:** a pull request that restores the TCG job and its catalogue entry; no
stored state is involved. It is opened without further approval when TCG on `main`
rejects a commit that the promoted gate accepted, when a difference in verdict stays
unexplained for two working days, or when more than 5 % of the runs in a week fall
back. An open pull request changes no required check, so until the rollback lands
only the rollback may enter the merge queue:

- Queued entries that the promoted gate judged are taken out.
- Every other open pull request gets `acceptance-pending`, which `merge-hold` refuses.
- A pull request whose head already has an `acceptance-released` comment also becomes a
  draft, because `merge-hold` accepts that comment despite the label. A draft cannot
  enter the queue.
- The rollback pull request lists which pull requests already had the label and which
  ones it turned into drafts.

When the rollback is on `main`, the label is removed only where the rollback added it,
and only the drafts on that list become ready again. An earlier hold stays until its own
acceptance is complete. The released pull requests then run the restored TCG gate.
