# ADR-WORK-AREA-ACCESS-20261224 — Opening the work area of an absent employee

**Status:** The limits under "Decision" are a project-owner decision of 23 December 2026. The key arrangement is a Builder proposal for independent review. Nothing is built, and managed deployment is outside the first release ([ADR-RELEASE-SCOPE-20261203](ADR-RELEASE-SCOPE-20261203.md)).

**Decision:** An organisation may open work files when the employee is no longer available, but only the organisation's work area, by two people together, with a stated reason, a record of each case and notice to the employee. Private files always stay closed.

**Which contract wins:** For everything outside a work area, [LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md) and [PROFILES-AND-USERS.md](../implementation/PROFILES-AND-USERS.md) stay in force unchanged: no administrator, server or organisation reads another user's content, names or keys. This record adds one exception, for the work area only. Until a work area exists as a separate area with its own keys, there is no exception.

## Proposed key arrangement

- A work area is created as such, with its own keys. A private profile or an existing file never becomes a work area, and private keys never go under a work-area key. Moving a file into the work area is an act of the employee.
- The work-area key is split when the area is created: each named person holds one share on their own device, and two shares are needed. One person, an administrator, the server or Baryon cannot open it. An established, reviewed secret-sharing construction is used, not one of our own.
- This is recovery access that the organisation holds. The product calls it that, and shows the employee before first use who holds the shares and what they can open.
- Opening needs both people, a reason, and a stored record before the first file is shown. If the record cannot be stored, nothing opens. The employee gets the notice at the next sign-in, and it cannot be switched off.
- Replacing one of these people makes new shares and a new area key. Old shares do not open what is written afterwards.

## Limits

- Two people who both misuse their share can rebuild the key outside the product, without a record or notice. The split prevents one person from doing this, not two. The product must say so.
- If fewer than two shares are left and the employee is gone, the files stay closed.

## Open for the project owner

How many people hold a share. With exactly two, one lost share closes the area for good. A third holder prevents that, but more people can then open it together.

## Before implementation

A legal check of notice, reasons and retention; a threat model; and an independent review of the key arrangement.

**Rollback:** Revert this record. No code, key or disk format depends on it.
