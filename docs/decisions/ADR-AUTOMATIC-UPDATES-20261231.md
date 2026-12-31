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
Both signature algorithms are required for each. A release key signs the list and the images; the root
key signs the policy. The computer chooses for itself and sends no number,
version or other property of itself. The source does see its network address. An image is limited to
the size of a slot and checked in full before it is offered.

The list is judged under the policy in force. The computer remembers the highest list number for each
signing key, and a list from the key with the higher range of versions goes before one from a lower
range. When a key is revoked, its lists, numbers and dates no longer count.
From the moment the update service has a policy with valid root signatures that revokes a key, also a
postponed one, it uses no list and no image of that key. A new policy is fetched and
offered to the loader also when there is no valid list, so a thief who signs a list with the highest
number and a date far ahead cannot hold back the revocation.

**3. Version numbers.** One number holds the line and the correction: line × 2³² + correction. The rule
against older versions keeps working without a change of format. A security update raises only the
correction and brings no new functions; a new line is a feature update. The first release of a reserve key
starts a new line without new functions. For each version the signed list therefore names the lowest
version from which it counts as a security update; the number alone does not decide. Every
later correction in that line names the same lowest version, so a computer that missed the first release
of the line does not take the next one for a feature update. This starts with the
first public release.

**One supported line.** The first public release supports one line at a time. Once a new line is out,
security fixes appear only in that line. A computer on an older line keeps working. Its Updates page then
says plainly that it receives no more security fixes until the person chooses the new line, and that a
postponed revocation waits for the same choice. Fixes for an older line beside a newer one need more
design first: a version registry that rises for each line, a minimum for each line in the policy, and a
continuation of each line under the reserve key.

| | Security | New functions |
|---|---|---|
| Fetch | By itself | By itself |
| Install | By itself; can be switched off, with the consequence stated | Only after the person chooses it |
| Postpone | At most 7 days | Without limit; security fixes stop once a new line is out |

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

Where updates are downloaded from; whether an older line must receive security fixes beside a newer one,
and for how long, which needs the extra design of item 3 before the first public release; how often lists
and policies are signed. Whether one supported line satisfies the legal requirement on separable security
updates (#1258) is not assessed here.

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
- A list from a stolen key with the highest number and a late date: the policy that revokes the key is
  still fetched and accepted, and a list from the next key counts.
- A postponed policy that revokes a key: nothing that this key signed is offered or installed any more.
- A computer that missed the first release of the reserve key takes the next correction as a security
  update.
- On an older line: the page says that fixes have stopped, and nothing of the new line installs by itself.
- Refused: a changed list, an older list of the same key, one missing signature, a file that is too large, a cut
  connection at every stage, another address.
- The requests of two different computers contain no property of either.

**Rollback:** Switch the fetch process off; updates from an existing inbox keep working. The version
numbers cannot return to the old form after the first public release.
