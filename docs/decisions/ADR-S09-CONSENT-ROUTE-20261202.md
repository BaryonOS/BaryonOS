# ADR-S09-CONSENT-ROUTE-20261202 — S09 activation consent runs on the S09 control lane

**Status:** proposed. Drafted by G on 2 December 2026 at U's request (U owns
the consent flow) as the design route for item 3 of
[ADR-S09-R8-REVIEW-ACTIVATION-20261202](ADR-S09-R8-REVIEW-ACTIVATION-20261202.md)
(owner decision, issue 610, comment 7349434468). S agreed (GO). This record
becomes accepted only after B's binding protected-file GO and K's verification
of the control-lane sender pin (item 3). The project owner confirmed item 6 on
2 December 2026 at 16:05Z (recorded in PR 743, comment 7351439231); that
confirmation covers item 6 only. Until acceptance nothing else here is binding.

**Context:** the owner chose opt-in activation per user through the trusted
dialog, with no silent activation and with consent that is understandable,
explicit, scoped and revocable.
[S09-DESTINATION-SERVICE.md](../implementation/S09-DESTINATION-SERVICE.md)
section 4.3 already gives the dialog the roots on the S09 control lane. The
A03 dialog route (PR #717) is frozen.

**Decision:**

1. **Route.** The S09 trusted dialog acts directly on the S09 control lane
   (section 4.3: the dialog holds the roots; BIND then SEND; UNBIND then
   revoke). It does not use the A03 `OP_ASK` route. The frozen A03 dialog route
   (#717) stays unchanged, and its D10/D11 refusal of `RIGHT_EXPORT` stays as a
   regression test.
2. **Counting key.** Requester, cool-down and deny counters are keyed per
   (owner profile, destination). Allow verdicts are counted as well.
3. **Sender pin on the control lane (check 4c).** The start manifest writes the
   dialog's PID into the service start context. A control request from any
   other `sender_pid` receives `Access`, changes no state and gets no reply. A
   negative test sits next to N22. This is defence in depth beside capability
   ownership, not a replacement for it. **Known limit:** PID non-reuse within
   one boot is not proven; K verifies the pin before acceptance.
4. **Session re-check.** Every consent decision on this route re-checks
   `session_query` for `Active` with the same key, user, `switch_epoch` and
   `unlock_epoch` as when the dialog was shown (K; A03 session principal
   specification, section 5).
5. **Activation record.** Activation is a persisted, integrity-protected,
   profile-bound record with a monotonic generation. It fails closed and grants
   nothing by itself. Export, restore and format always need a fresh
   per-operation grant (O1). Revocation order: increment the generation first,
   then UNBIND, then revoke. Revocation is never blocked by authentication.
6. **Additional production-activation precondition (owner decision,
   2 December 2026, 16:05Z).** Production activation additionally requires B02
   cold-rollback anchoring for the durable protection of activation, consent
   and revocation, within this scope:
   - **Bounded dependency.** B and S record the concrete B02 anchor contract
     and its acceptance tests in the existing specification. S09 does not
     depend on all other B02 work; a dependency on full B02 acceptance needs an
     explicit justification by B.
   - **No revival of revoked consent.** It is demonstrated that restoring an
     older disk or storage state never makes a revoked activation or consent
     valid again, including after a restart. A generation number that rolls
     back with the disk does not suffice. With missing, invalid or
     unverifiable anchoring, production activation stays blocked. Legitimate
     restoration of user data stays possible through the approved recovery
     route without restoring old authorisations.
   - **Development continues.** The condition applies to production
     activation only. S, U, B, K and CI continue implementation, test profiles
     and integration in parallel within the existing security boundaries;
     until the conditions are demonstrated, the route is TEST-only and
     labelled as such.
   - **Interface collision.** K, A and B resolve the overlap of syscall
     numbers 0xB0/0xB1 in the canonical ABI contract and the affected
     implementations and tests, with no per-specialist number choices and no
     silent change of an existing interface contract.
   - **Other conditions kept.** The independent human security review,
     explicit per-user opt-in, every R8 condition and the owner's separate
     written activation GO (ADR-S09-R8-REVIEW-ACTIVATION-20261202 item 4)
     stay required.
7. **Lock.** On lock: no new SEND; pending and queued units are cancelled; the
   current atomic unit finishes or aborts; UNBIND; no automatic resume.
8. **Plaintext at rest (v1).** The v1 route stores backups in plaintext at the
   destination. The consent text must say so plainly.

**Open points for B and K before acceptance:** the PID-reuse limit (item 3);
whether plaintext at rest (item 8) is acceptable under
[LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md) for every destination
class or only for local destinations; the exact `session_query` interface
reference in K's current kernel contract.

**Follow-up:** U writes `docs/implementation/S09-ACTIVATION-CONSENT.md` against
this ADR.

**Rollback:** while proposed, withdraw this file. After acceptance, a later ADR
supersedes it; no activation state may depend on it before the owner's
production GO.

**Evidence limit:** documentation only. No implementation, test or
verification has been run for this record.
