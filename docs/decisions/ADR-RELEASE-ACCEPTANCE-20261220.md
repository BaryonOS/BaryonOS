# ADR-RELEASE-ACCEPTANCE-20261220 — Daily use, migration and maintenance

**Status:** The project owner requested four refinements and three additions
on 20 December 2026. All seven work packages are open. This record defines
acceptance requirements and grants no operational authority.

**Decision:** Extend the [existing release tasks](../FULL-TEST-RELEASE.md#release-tasks-20261220)
under the [release scope](ADR-RELEASE-SCOPE-20261203.md). A component test alone
cannot establish that a user can withdraw access, move data or recover after an
upgrade. Each affected row requires the applicable checks below. Keep its
profiles, evidence levels and existing failure cases. Keep the 62 row IDs,
rubric and weights unchanged.

Use the existing task record for each implementation. Name the result owner,
interface owners, executor and PR owner under the
[collaboration rules](ADR-DOMAINS-COLLABORATION-20261203.md). Record the
source, builds, inputs, expected and observed outcomes, failures and remaining
evidence against the linked rows. Use synthetic data. Apply FR-U05 to user
interactions and FR-B04 to permissions, metadata and connections. Reuse
FR-R01 for integrated use and U06 for the final human evaluation.
UC and route identifiers below refer to the
[existing task mappings](../handoffs/G/RUBRIC-V3-PROPOSAL.md).
The proposed scoring changes remain undecided.

## Refined requirements

### TASK-APP-RIGHTS

From [Settings](../implementation/DESKTOP-SHELL.md), show the current user's
grants grouped by app, including stopped apps. Distinguish current use from
permission to use a file, device or network destination. Show scope and expiry
where applicable. Reuse the authority behind the existing privacy indicator
and file inspector. An unavailable service must be visible as unknown.

Grant access to two resources, stop the app and revoke one grant. Relaunch,
restart the service and cold boot. Check the displayed state against actual
operations at each step. The withdrawn access must remain denied, including
through a retained handle. The other grant follows its original lifetime.
Repeat during active use, including a live connection. Switching accounts
must reveal no other user's grants. Explain that revocation cannot recall
copies already sent.

### TASK-HARDWARE-SUPPORT

Use the H06 inventory and R03 maintenance policy to show the tested model,
relevant component variants, OS version, limitations and support status in
the [installer](../product/new-os-installer-spec.md) and offline help.
Show known limitations before target selection and before applying an
affected upgrade. Include the support end date when established. Never infer
support from a similar model or upload device identifiers for this check.

Compare a tested configuration, a different component revision and an
unverified configuration against the recorded hardware evidence. Repeat
after an update changes support for one component. Missing or stale evidence
must not produce a verified claim. Preserve installation safety checks.
An advisory must not prevent a permitted security update or recovery.

### TASK-PATCH-DELIVERY

Extend the [private reporting exercise](../implementation/FR-R01-R04-INPUTS.md#private-reporting-check)
through a signed test update on a disposable installation. Respect the
existing authorization and [internal response targets](../legal/j70-owner-decisions.md).
Use a synthetic report and a test channel. Record UTC times for receipt,
acknowledgement, triage, verified fix, package availability and confirmed
installation after reboot. Report each interval and total elapsed time.

Interrupt delivery and retry. A published, downloaded or staged package
must remain distinct from a running fix. Confirm the installed version and
the regression check locally. Record missing observations and blocked states,
including the [TPM hold](ADR-B03-PRODUCT-TPM-20261217.md). Keep reports
private and export only sanitized timing and outcome evidence. This exercise
introduces no OS telemetry, deployment authority or public response guarantee.

### TASK-DOCUMENT-FIDELITY

For UC01 and UC05, define representative fixtures for each supported
import and export direction and expected results before testing.
Cover text styles and layout,
spreadsheet formulas and recalculated values, slide order and placement,
reading order and alternative text where applicable. Specify exact semantic
checks and any justified visual tolerances per format.

Edit, export and reopen in the native app and an independent compatible
reader for exchange formats. Change an input to distinguish a working formula
from a cached result. Check the accessible output alongside the rendering.
Record discrepancies per feature. An unexpected loss fails the case.
For unsupported features, disclose the loss before committing, allow
cancellation and preserve the original. Include a malformed file and an
interrupted export. Claim only the tested formats and directions.

## Additional work packages

### TASK-UPGRADE-RESTORE

Extend [independent recovery](../implementation/S09-ARCHIVE-V2.md) across
two successive supported upgrade steps. Pin the three builds, formats and
fixture hashes. On the first build create documents, an export and an
encrypted independent backup. Upgrade the installation twice. Reopen the
documents and export on the final build. Separately restore the original
backup on a clean final installation with authorized recovery material,
without the original disk, NAS or vendor service.

Compare content, supported metadata and document fidelity. Check that the
restored user can access the data and another user cannot. Do not revive
obsolete grants. Exercise interrupted migration, corrupt copies, wrong
recovery material and an unsupported format. On refusal preserve the source
and existing destination data. Explain safe next steps without promising
recovery after loss of every key. Record untested version pairs explicitly.
This test does not set a support lifetime or release the
[S09 activation conditions](ADR-S09-R8-REVIEW-ACTIVATION-20261202.md).

### TASK-MIGRATION-UNDO

Extend route R78 for [work folders, contacts and calendars](ADR-RELEASE-SCOPE-20261203.md)
with a preview of additions, replacements, conflicts, skipped items and
unsupported fields. Leave the source unchanged. Cancellation before import
must leave user data untouched. Recheck destination revisions and permissions
before writing. Report actual results against the preview.

After a cold restart, undo one completed import. Remove only unchanged
additions from that import and restore replaced items to their prior state
where still safe. Preserve unrelated data and subsequent edits. Resolve
ambiguous changes explicitly without silently deleting or overwriting data.
Show the scope and limits of undo before import, including effects on copies
already shared. Test duplicate names, changed permissions, full storage and
interruption during import and undo. Retrying must not duplicate records
or lose a newer revision.

### TASK-WEB-PASSKEYS

Extend FR-A05 with a controlled HTTPS site and test accounts. Reuse the
maintained browser engine and the existing [FIDO2 design](../implementation/SESSION-AND-DESKTOP.md).
Keep website credentials separate from OS sign-in. Preserve the existing
UC02 test, including its one-time code and prohibition on financial actions.

Register a passkey, sign in after a browser restart, cancel a request and
remove the credential from its supported authenticator. Distinguish local
removal from removing the site's registration. Check that the removed
credential is unavailable on that authenticator. Test another OS user,
an unrelated site, a locked session and an unavailable or lost authenticator.
No unauthorized sign-in or silent enrollment may occur. Explain available
account recovery without promising restoration of lost credentials.
Require no vendor account or implicit cloud synchronization. Keep credentials
and personal identifiers out of diagnostics and evidence.

**Rollback:** A superseding project-owner decision may revise these checks.
Update the release links and affected task records together. Preserve prior
requirements, recorded failures and the original evidence for each version.
