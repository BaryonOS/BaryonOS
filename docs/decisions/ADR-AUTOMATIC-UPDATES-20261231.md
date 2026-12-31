# ADR-AUTOMATIC-UPDATES-20261231 — Security updates by themselves, new functions by choice

**Status:** Proposed, 31 December 2026, by the Builder role. Nothing here is built. Three choices are
open for the project owner. Source: [#1258](https://github.com/BaryonOS/BaryonOS/issues/1258#issuecomment-8252817810).

## Context

Signed updates, trial starts and the version floor exist. A person still has to start every update, and
nothing tells a security update from new functions.

**Decision:**

**1. Three parts.** A fetch process may reach one address and has no files, accounts or other
destination. The update service checks everything and writes the inbox; it has no network. The loader
checks again and starts the new version as a trial. The old version stays until the new one has proved
itself.

**2. The source is not trusted.** It offers the same files to everyone: the images, the signed policy
(ADR-B03-PRODUCT-POLICY-20261231) and a signed list with the newest versions, their kind, size and
digest, a note in plain language, the end of support and the date before which a next list appears.
Both signature algorithms are required for each. The computer chooses for itself and sends no number,
version or other property of itself. The source does see its network address. An image is limited to
the size of a slot and checked in full before it is offered.

**3. Version numbers.** One number holds the line and the correction: line × 2³² + correction. The rule
against older versions keeps working without a change of format. A security update raises only the
correction and brings no new functions; a new line is a feature update. One exception: the first
release of a reserve key starts a new line, brings no new functions, and the list calls it a security
update. The signed list names the kind; the number alone does not. This starts with the first public
release.

| | Security | New functions |
|---|---|---|
| Fetch | By itself | By itself |
| Install | By itself; can be switched off, with the consequence stated | Only after the person chooses it |
| Postpone | At most 7 days | Without limit while the line is supported |

**4. Restart.**

- The new version is used at the next restart or start that the person makes, without a question at
  that moment. A notice says that a security update is ready and until when it can wait.
- After 7 days the system may restart by itself, only when the session is locked or nobody is signed
  in, every app has confirmed that its work is saved, and no copy, backup, download, call or
  calculation runs. A notice comes at least one hour before.
- While one of these conditions is not met there is no restart, and the notice stays.
- After such a restart the sign-in page appears. The update counts only after a real sign-in (#1905).

**5. Failure.** The old version comes back by itself. The failed version is not tried again; a newer one
is. The person sees one message. An update never starts while no account exists.

**6. Without a network** everything keeps working, without a limit. The Updates page shows the last
successful check, and after the date in the list it says that it cannot confirm that the system is up
to date. That never refuses a start.

**7. Without a verified TPM** ADR-B03-PRODUCT-TPM-20261217 stays: a security update is fetched but not
used, and the page says so. That holds until the separate route that the project owner required there
exists.

## Open for the project owner

Where updates are downloaded from; how long an older line receives security updates; how often lists
and policies are signed.

## Limits

Somebody who blocks the connection can hold an update back; the date in the list only makes that
visible. The clock is not proof of time. The loader itself is not replaced by this route (#2418).

## Order and required tests

After the first installable image: the policy and the version numbers, which must be right before the
first public release; then the fetch process against a local test server; then the pages.

- A correction installs while the line stays the same. The first release of a reserve key counts as a
  security update.
- Security updates are on by default. Switching off, the notice and postponing work in the product;
  after 7 days postponing ends; with unsaved work no restart follows.
- Refused: a changed list, an older list, one missing signature, a file that is too large, a cut
  connection at every stage, another address.
- The requests of two different computers contain no property of either.

**Rollback:** Switch the fetch process off; updates from an existing inbox keep working. The version
numbers cannot return to the old form after the first public release.
