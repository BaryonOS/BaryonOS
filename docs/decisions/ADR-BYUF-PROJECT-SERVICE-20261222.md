# ADR-BYUF-PROJECT-SERVICE-20261222 — Confined project service for BYUF in the native release

**Status:** The project owner allowed the service in the native release on 22 December 2026, under the conditions below. Builder decided items 1 to 9 the same day; this text is proposed for Builder's review. The open items are not decided. No service code exists yet.

**Decision:** One confined ring-3 process holds the project keys and performs every cryptographic project operation. Files and other applications use projects only through it. The earlier limit to a local integration branch ends.

## Owner conditions

- Files and other unauthorised applications get no direct access to cryptographic keys.
- Key management, storage, access control and cryptographic operations go through the confined service.
- Least privilege, process isolation and explicit authorisation apply.
- Protection against unauthorised access, key loss, data corruption, tampering and unintended disclosure is verified.
- Recovery is safe and understandable, without back doors or weaker encryption.
- Tests also cover crashes, power loss, restart, concurrent access, damaged files and an unavailable service.
- Existing proven cryptographic primitives are used and the Security Floor holds.
- Saving, opening, editing and restoring projects is verified inside the native OS.
- The service enters the final release only after all applicable security and acceptance gates pass.

Regular implementation within these conditions needs no further owner approval.

## Architecture

1. **Process.** A resident ring-3 process of its own, not code inside Files, the volume service or the key service. The kernel side follows `kernel/src/m2/m3/window_settings.rs`: an own slot after the existing ones and exact grants. A fault ends only this process. The core is `sdk/byuf-project`.
2. **Client.** Files is the only client at first. Its identity is the endpoint minted by the kernel plus the process ID that init names, never a message field. Another client needs a separate decision.
3. **Interface.** A typed protocol: create, open, read part, save with expected revision, search, export, close and lock. It has no generic seal, unseal, sign or key operation. It never returns keys, key indexes, nonces or key records.
4. **Handles.** A handle is bound to sender, session epoch, object and revision. It ends on lock, close, service restart or a revision change.
5. **Keys.** The service has its own exclusive KEY1 session and entropy endpoint. It does not share the volume service's ingress. Project keys stay separate from volume keys.
6. **Durability.** Without durable key state the service refuses to create or save a project and states the reason. The first profile is an additive test profile on `native-window-session-apps`, which has durable key state. The product profile follows after the gates pass.
7. **Data transfer.** Chunked IPC with the framing style of the existing volume session. The total length is bounded before the first chunk. Every chunk is bound to the handle and revision. No byte of a part is returned before the whole part is authenticated.
8. **Failure.** When the service is absent, crashed or locked, Files shows the project as a locked item and offers a retry. The stored bytes stay unchanged. There is no fallback to plaintext or to the text editor.
9. **Kernel ABI.** No change, unless a need is demonstrated.

Restoring an older version additionally needs a one-use recovery grant that names the object, its current revision and the version to restore. The service may create that grant only after an explicit user choice.

## Verified limits of the current services

- **The volume service cannot limit an endpoint to one existing object.** Its bindings (`Full`, `ReadOnly` and `CreateOnly` in `services/volume/src/service.rs`) apply to a whole domain of eight objects. The project service must therefore enforce the granted object itself, on every request.
- **Files can still overwrite or delete the stored project bytes**, because it holds a volume endpoint for the same domain. The project's encryption keeps the contents confidential, and authentication detects changed bytes. Neither preserves availability. The rule that Files only lists, renames, moves to Recently deleted and deletes a project is a rule in Files, not an enforced boundary. Enforcing it needs a change in the volume service.
- **Space.** One object holds at most 65,536 bytes and the whole volume 262,144 bytes. The volume keeps two older versions, so three retained versions of one maximum-size project use 196,608 bytes. A project format limit of 64,896 bytes already applies.
- **Messages.** One IPC payload is 256 bytes. The volume protocol carries 160 data bytes in each, so 64 KiB needs 410 messages.

## Open items

### A. Key domain

The key service has two domains with 16 key indexes each. An index is never reissued. Every endpoint of a domain can use every index in it, so a shared domain gives no separation of authority.

| Option | Key-state blob | Recovery blob | Consequence |
|---|---|---|---|
| Reuse an existing domain | 120 bytes, unchanged | 76 bytes, unchanged | No migration. The project service and that domain's present user can use each other's keys. Domain 1 also collides with a second user. This conflicts with item 5. |
| Three domains | 124 bytes | 78 bytes | Separate project keys. Two users would share the project domain. |
| Four domains | 128 bytes | 80 bytes | Separate project keys for each of two users, with one migration. |

The sizes follow from the constants in `services/keyring/src/lib.rs` and `persistent.rs`. In a scratch copy, the key service's 139 tests pass with two domains. With three or four domains the library compiles, but three test files do not, because they compare two-element arrays. Existing key state is accepted only at exactly 120 bytes, so more domains need a second blob version, a reader for the first version and a test that an interrupted migration keeps the old state. Key derivation includes the domain number, so existing keys keep their values.

**Proposal:** four domains: 0 and 1 stay as they are, and 2 and 3 hold the project keys of the first and second user.

**One key per project does not fit.** A project uses three keys (content, metadata and search), so 16 indexes allow five projects over the lifetime of a domain, including deleted ones. The proposal is three fixed indexes per user. Every save already creates three new random secrets, sealed under those indexes and bound to project, object and revision. The remaining indexes allow four later key rotations.

### B. Transfer performance

A 64 KiB part must be measured natively before any faster mechanism is considered.

### C. Restart

Whether a supervisor may restart the service is undecided. In each case an unsaved edit stays in the client, a staged upload is discarded and no old handle works again.

### D. Recovery after key loss

Project keys derive from the key service's master key, so the existing account recovery also restores access to projects. A separate copy of project keys would add another way in and is not proposed. If the device state and the recovery key are both lost, projects are unreadable. The product must say so before the first project is created. An exported copy remains usable on its own terms. The native recovery path and its wording are undecided.

## Verification

Host tests cannot replace the native acceptance cases in [BYUF.md](../implementation/BYUF.md). Before the product profile includes the service, the evidence must cover every owner condition above in a packaged guest, including power loss before and after a commit, a service crash with an open project, a second client, a forged or stale handle, and a cold restart followed by reopening.

**Rollback:** Remove the service from the profile. Projects then appear as locked items with their bytes unchanged. A key-state migration, if accepted, needs its own rollback rule before it is implemented.
