# ADR-PRODUCT-TASKS-20261220 — Product tasks and privacy defaults

**Status:** Open product assignments requested by the project owner on
20 December 2026. No implementation or acceptance is recorded here.

**Decision:** Extend the [release assignment](../FULL-TEST-RELEASE.md#release-tasks-20261220)
with the [product tasks](../implementation/PRODUCT-TASKS.md). The review
covered 220 related items and 79 previously unspecified outcomes. A matching
topic in a design or proposal may still leave a user action, privacy boundary
or failure untested. The linked checks state the remaining work.

Use the existing result owner and task record for each outcome under the
[collaboration decision](ADR-DOMAINS-COLLABORATION-20261203.md).
Reuse a single implementation and evidence set for shared behaviour.
For example, the batch renamer handles tag conflicts, the backup route
supplies screen-reader recovery evidence and the print queue handles jam
recovery. Retain the [earlier seven packages](ADR-RELEASE-ACCEPTANCE-20261220.md)
and all existing FR, UC, suite and integration requirements.

## Scope and consequences

The [release scope](ADR-RELEASE-SCOPE-20261203.md) determines the release
profile. The cases assign work across profiles with these rules.

- Base checks apply within the agreed functions, formats and hardware.
  Include recognition of file suffixes (034), airplane mode on supported
  radios (118) and transfer policy on metered connections (122).
- Option cases specify the outcome when that feature or device is offered.
  Keep them out of compulsory setup. A pre-existing mandatory requirement
  remains mandatory even if a related extension is optional.
- Later cases retain their separate delivery profiles, including managed
  deployment, developer environments, remote control and wider display
  sharing. They create no new blocker for the current 100-point release.
  No optional or later case can replace a required result.

The profile allocation is a planning choice within the existing boundaries.
Record any change to the agreed release scope through its existing decision
route. Keep all 62 release rows, weights, sign-off requirements and execution
holds. Keep unsupported combinations visible and open. A linked proposal
does not authorise a new authentication method, hardware operation, provider,
dependency, protocol, financial action or broad permission.

## Verification

Apply the [shared privacy checks](../implementation/PRODUCT-TASKS.md#privacy-checks-for-every-case)
to every delivery and retain the [privacy contract](../LOCAL-PRIVACY-CONTRACT.md).
Combine positive behaviour, denial, withdrawal, failure and recovery in
the owning test. Check actual device, storage and network effects where
applicable. Retain independent review and existing evidence levels. Report
outstanding differences in the same task and reuse verified results in
FR-R01 and FR-R04. Neither a case count nor a written plan earns points.

**Amendment of 23 December 2026:** the
[scope amendment](ADR-RELEASE-SCOPE-20261203.md#amendment-20261223-functions)
puts cases 404 to 408 in Base for the first complete PC version. Remote control
of an own PC therefore no longer belongs to the Later examples above. The other
examples are unchanged. The
[amendment of 1 January 2027](ADR-RELEASE-SCOPE-20261203.md#amendment-20270101-games)
moves case 405 to Later.

**Rollback:** Revert this assignment and its links together if the mapping
is superseded. Preserve previous requirements, test evidence, privacy defaults
and release boundaries. Transfer open case numbers to any successor mapping.
