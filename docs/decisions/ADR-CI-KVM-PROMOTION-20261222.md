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
  In run 47142477770 TCG hit its deadline while KVM passed; the cause is unknown.
- **The `system` gate differed** under KVM on 10 December (keystate relay counts,
  run 48541670965).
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
     gate, the count starts again.
   - *Fault detection.* A set of seeded faults covers every class of assertion in
     the gate. Both accelerators reject each fault for the same reason; the exit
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
   timeout or missing report fails the job. Jobs that are not promoted keep the
   rule in `docs/CI-KVM-PILOT.md` that KVM never falls back.
4. **After promotion.** Lead time, failures and fallbacks are compared with the
   baseline after two weeks, and the result is recorded in #494.

## Consequences

- `volume-acceptance.yml` and `storage-resilience.yml` have no push or nightly run
  today. Either needs one before its gate can meet the independent-TCG criterion.
- The volume gate is the first candidate with a measurable benefit. The `system`
  difference is investigated first, as the owner's first condition requires.
- Until a gate meets every criterion, its required pre-merge TCG run stays.

**Rollback:** a pull request that restores the TCG job and its catalogue entry; no
stored state is involved. It is opened without further approval when TCG on `main`
rejects a commit that the promoted gate accepted, when a difference in verdict stays
unexplained for two working days, or when more than 5 % of the runs in a week fall
back. While that pull request is open, the TCG job is required again.
