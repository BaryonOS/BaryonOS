# ADR-INCIDENT-LOG-20261222 — Lasting log of failures

**Status:** Proposed with its implementation in the profile `native-window-session-net` and its variants. Native evidence is local.

**Decision:** The settings service keeps one bounded log of failures as object 2 of the system domain of the volume. The kernel reports each failure to it. The record types come from `crates/system-journal`.

**Rollback:** Revert the change. The object then stays on the volume as an unused object of the system domain. The settings do not depend on it.

## Context

A restart erased every trace of a failure. The kernel printed a code on the serial line, and the loader handed the code of the last session to the next one, which only used it for its limits. The [service state contract](../implementation/SERVICE-STATE-CONTRACT.md) asks for a bounded record that survives a restart, holds no content and stays on the device.

## What is recorded

| Event | Source | Service and kind of fault | Result |
|---|---|---|---|
| A session ended by itself | the kernel record that survives a reset | none; `KernelPanic` with the failure code, or `Timeout` without a code | `Restarted`, number of the restart |
| A service or the compositor group was replaced | kernel, after the replacement | the service; exit, invalid instruction, protection fault, page fault or other | `Restarted`, number of the attempt |
| The limit refused a replacement | kernel | the service | `SuppressedByPolicy` |
| A replacement failed to start, or was refused because its device is gone or space is short | kernel | the service | `Failed` |

An entry holds the time of the first and the last occurrence, the number of occurrences, the length of the session in seconds and the identity of the image. It has no content, no file name, no address and no identity of the device or the user.

A session that the user ended is not a failure. A reset without a code can be a hang, the watchdog or the reset button. The log does not tell them apart.

## Bounds

The log is one object of 3,544 bytes with at most 40 entries. A repeat of the same failure of the same image raises the count of its entry and keeps the time of the first occurrence. When the log is full, the oldest entry goes. A failure loop therefore cannot push out the other entries.

A checksum finds accidental damage. A damaged log is replaced by a new one whose first entry says so. The checksum does not protect against a writer that has the storage right.

A log of a later version stays unchanged, and the new incident counts as lost. An older image that starts after failures must not erase the entries that explain them.

The kernel keeps the last eight reports until the service has read them. Reports that are older count as lost.

## The settings go first

The log and the settings share one channel to the volume service. The service writes the log only when no request waits. When a log write gets no answer in time, its late answer is skipped by its request identity, so that it cannot be taken for the answer to a later settings request.

## Who may write

Only the settings service has the storage right for the system domain. No application has it. The kernel writes the report into the start and report page of that service, next to the existing words. The kernel keeps its own count, because the service can write to that page. The service gets no new right.

The kernel contains no storage code for this. It fills a fixed record of 64 bytes.

## Space

The system domain has eight blocks. The two settings records with their earlier versions can use all of them. When a write finds no space, the service drops the earlier versions of the system objects and tries once more. No reader uses these versions: the settings keep their previous record in the other slot. Domains with documents of the user are never cleaned this way.

## Alternatives

- **A separate log service:** one more process and one more storage right for a few writes per failure.
- **Writing from the kernel at the moment of the failure:** storage code in a kernel that just failed.
- **A raw area outside the volume:** a second format with its own rules for a power cut.

## Limits

- There is no screen to read, export or erase the log yet. The contract requires it, and it is a condition for a release: the log holds times and session lengths of the device without an age limit.
- A failure that stops the machine and is followed by a power cut is lost, because the kernel record is in memory.
- After the settings service itself ends, nothing is stored in that session.
- Failures of applications, updates and decisions about access are not recorded yet.
- When the loader chooses another image, the entry does not name the image that failed.
