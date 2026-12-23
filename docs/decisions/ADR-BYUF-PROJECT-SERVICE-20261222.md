# ADR-BYUF-PROJECT-SERVICE-20261222 — Confined project service for BYUF in the native release

**Status:** The project owner allowed the service in the native release on 22 December 2026, under the conditions below. Builder decided items 1 to 11, the key domains and the restart behaviour the same day; this text is proposed for Builder's review. The open items are not decided. No native service exists yet.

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
3. **Interface.** A typed protocol: create, open, read part, save with expected revision, search, list, rename, trash, restore from trash, purge, ask the user, close and lock. It has no generic seal, unseal, sign or key operation. It never returns keys, key indexes, nonces or key records.
4. **Handles.** A handle is bound to sender, session epoch, object and revision. It ends on lock, close, service restart or a revision change.
5. **Keys.** The service has its own exclusive KEY1 session and entropy endpoint. It does not share the volume service's ingress. Project keys stay separate from volume keys.
6. **Durability.** Without durable key state the service refuses to create or save a project and states the reason. No desktop profile has durable key state today: `native-window-session-keylock` only adds the lock, and the profiles that store key state use a public test secret. The first profile is an additive test profile on `native-window-session-net`. Only that labelled profile may create projects without durable key state, with synthetic data, the public test secret and no confidentiality claim. Durable key state on the desktop is a prerequisite for the product profile. Builder owns it.
7. **Data transfer.** Chunked IPC with the framing style of the existing volume session. The total length is bounded before the first chunk. Every chunk is bound to the handle and revision. No byte of a part is returned before the whole part is authenticated.
8. **Failure.** When the service is absent, crashed or locked, Files shows the project as a locked item and offers a retry. The stored bytes stay unchanged. There is no fallback to plaintext or to the text editor.
9. **Kernel ABI.** No change, unless a need is demonstrated.
10. **Authorisation.** Files never issues its own rights. Init grants the Files endpoint for each signed-in session, for that user's project domain only. Restoring an older version, replacing a damaged one and exporting each need the user's permission from the trusted shell, once per action. Admitting a second client does too. The service tells Files and the shell apart by the sender process ID from the kernel. A restore grant names the object, its current revision and the version to restore. The service compares these three with the volume when the request arrives, not with an earlier list reply. The same grant can replace a current version that is damaged or not authentic. An error that can pass, such as a device error or an unavailable key service, never allows that. Search-only is a separate right that cannot read parts. `SEARCH` does not use it: the service reads the stored text with the content key, and answers yes or no. Files may do that because it may already open and read every project of the user. A later client with only the search right must not get `SEARCH`; it needs a request on the index, which no request offers yet.
11. **Restart.** The first version has no restart within a session, like `window_settings`. Files shows the project as locked and says that the system must be restarted. Unsaved text stays in the client, a staged upload is discarded and no old handle works again.

## Key domains

The key service has two domains with 16 key indexes each. An index is never reissued. Every endpoint of a domain can use every index in it, so a shared domain gives no separation of authority.

| Option | Key-state blob | Recovery blob | Consequence |
|---|---|---|---|
| Reuse an existing domain | 120 bytes, unchanged | 76 bytes, unchanged | The project service and that domain's present user can use each other's keys. This conflicts with item 5. |
| Three domains | 124 bytes | 78 bytes | Separate project keys, but two users would share the project domain. |
| **Four domains (chosen)** | 128 bytes | 80 bytes | Separate project keys for each of two users. |

Domains 0 and 1 stay as they are. Domains 2 and 3 hold the project keys of the first and second user. The sizes follow from the constants in `services/keyring/src/lib.rs` and `persistent.rs`. Key derivation includes the domain number, so existing keys keep their values.

There is no migration reader. Builder found no product image that writes key-state version 1, only test profiles. The blob version is raised and version 1 is refused. If a shipped package that wrote version 1 is found, this decision must be reviewed first.

One key per project does not fit. A project uses three keys (content, metadata and search), so 16 indexes would allow five projects over the lifetime of a domain, including deleted ones. Each user therefore has three fixed indexes. Every save creates three new random secrets, sealed under those indexes and bound to project, object and revision. The remaining indexes allow four later key rotations. After that the service refuses a rotation and says so.

## Conditions for the integration

- **Confirmation.** Files asks the service, and the service asks the shell with facts that it took from the volume and the project itself: the action, the object, its revision, the wanted version, how many saves that version lies back, and the authenticated name. The message holds no text from the request of Files. Files can still choose the name: it can rename an open project and then ask. The name is therefore authentic but may mislead. Names have at most 32 bytes, without control characters and direction overrides, and the shell shows the name as quoted data on its own line, next to the action in its own words. A project without an authenticated name is shown under its neutral name and as unverified ([ADR-BYUF-PROJECT-NAMES-20261222](ADR-BYUF-PROJECT-NAMES-20261222.md)). The rules are:
  1. The service never waits for the shell. Files gets a question number at once and reads the outcome with a status request. Other requests continue. The shell confirms each question that it reads. The service sends nothing more before that, so the client can never fill the endpoint of the shell. Without the confirmation within ten seconds the service takes the question back, and nothing is allowed.
  2. There is one question at a time. Files cannot change one that has no answer. It can only end it under rule 4 and ask again. The shell counts that under rule 5, and the next one is a new question under rule 6.
  3. An answer counts only from the shell's process ID and for the current question number. It allows exactly that action, object, revision and version, one time. Any attempt to restore or recover uses it up.
  4. A question and an unused permission end with a new revision, a closed project, a lock, a request to move that project to the trash or to remove it for good while it is not open, also a refused one, and the end of Files, the shell or the service. The service notices the end of Files when a reply cannot be delivered. Until then a permission that is left is of no use, because the service hears no other client. The service tells the shell to remove a question that has no answer yet. It also repeats an open question every ten seconds, and the shell removes one that it has not heard of for 25 seconds.
  5. The shell limits how often Files can ask. It counts every question in a row that the user refused or that the service took back, because Files can cause the second by closing its project. A question that leaves the screen because the service is silent counts too, because Files can keep the service busy. A question that ends because the user changes window or locks the screen does not count. After three the shell refuses without a dialog for five minutes, with an answer of its own, so that Files can tell the user to try again later instead of reporting a refusal. Then it asks one question, and the next refusal starts a new pause. An allowed answer sets the count to zero. The pause is short because it also stops the export of files that are not damaged. The service has no limit of its own: a count that opening a project resets is no limit, and one that nothing resets would lock the user out. The count and the pause are in the memory of the shell, so a new shell starts at zero.
  6. The shell shows a question only while the window of Files is active, and withdraws it otherwise. "No" has the focus. Input from before the first frame of the dialog never answers it, and does not move the focus. The same holds for input on a black screen. An allowance counts only after the question was visible for one second, and that second starts again after a black screen. The name is on a line of its own, in quotation marks and without characters that steer text. A project without an authenticated name is shown as unverified.
  7. The shell sends its answers to the endpoint that also receives from Files. It can do nothing else in the service; it cannot list or open projects. The service sends its questions to the endpoint where the shell also receives from the settings service, because a process owns at most four endpoints. Every receiver looks at the sender's process ID from the kernel first, and then at the tag and the length. A message from another process is dropped and ends no wait.
  8. The service outlives the shell, and a new shell gets a new link. The kernel closes the old one, writes the new handle and process ID and then the number of the shell group. The service reads both again when that number changes, and ends an open question and an unused permission. It looks at that number after each wait, before it takes a message.
  9. For that link the service holds one more handle that is not on its startup page: send and transfer on its own request endpoint, and no other right. With it the kernel gives the new shell its send handle. A compromised service could give others access to its own queue. That is harmless, because only the process IDs of Files and the shell are heard. The kernel checks this right at every new link, and it ends with the service. The service can close this handle or fill its own handle table. The new shell then gets no link, so every question is refused, and the shell and the rest of the system start as usual.
- **Export.** Files writes the exported copy in the user's own documents after the user confirmed it in the shell. The service gets no right on those documents. The confirmation protects the user against an accident. It is not a barrier against a compromised Files, because Files already holds the text of the open project.
- **Trash.** Restoring from the trash authenticates the kept content and writes a new revision over the deletion in one commit. It needs no shell grant, because it only returns the version that was deleted.
- **Permanent deletion.** A purge frees the space but does not erase it. The encrypted bytes stay on the disk until the space is used again. The text that the user sees must say this and must not promise erasure. It works only on a project in the trash, at its current revision, and Files asks the user first. It needs no shell grant: a purge discloses nothing, and a grant would not stop a compromised Files from destroying a project, because three saves already replace the current and both older versions.
- **One user first.** The first product profile is for one user. A second user needs a separate volume domain, never a shared list. The volume process has no free incoming endpoint for that, so it needs its own design first.
- **Ending the service.** Only Files can send the lock request. A screen lock or sign-out must not depend on Files, so init or the shell must be able to end the service. In the first profile this ends the process.

## Verified limits of the current services

- **The volume service cannot limit an endpoint to one existing object.** Its bindings (`Full`, `ReadOnly` and `CreateOnly` in `services/volume/src/service.rs`) apply to a whole domain of eight objects. The project service must therefore enforce the granted object itself, on every request.
- **Files cannot reach the stored project bytes.** Projects are in a volume domain of their own, and Files holds no endpoint for it. Listing, renaming and deleting go through the project service.
- **Space.** One object holds at most 65,536 bytes. The project domain has 400 chunks of 4,096 bytes. That is room for eight projects of the largest size, two older versions of each and one save in progress.
- **Messages.** One IPC payload is 256 bytes. The volume protocol carries 160 data bytes in each, so 64 KiB needs 410 messages.

## Open items

### A. Transfer performance

A 64 KiB part must be measured natively before any faster mechanism is considered.

### B. Recovery after key loss

Project keys derive from the key service's master key, so the existing account recovery also restores access to projects. A separate copy of project keys would add another way in and is not proposed. If the device state and the recovery key are both lost, projects are unreadable. The product must say so before the first project is created. An exported copy remains usable on its own terms. The native recovery path and its wording are undecided.

### C. Protection of the stored bytes against Files

Files can overwrite or delete project bytes, as described above. This must be closed before the product profile includes the service. The costs below are estimates from the source; nothing has been built or measured.

| Option in the volume service | Effect | Cost |
|---|---|---|
| A volume domain for projects, with an endpoint for the project service only | Files has no access to the bytes. Listing, renaming and deleting go through the project service. | One more domain changes the object table and its on-disk layout. The service protocol gains list, rename and delete. Files must combine two lists. |
| A protected mark on an object, set only through the project service's endpoint | Files can list, rename and delete, but not write or restore contents. | A new field or bit in the object table, a new binding type and a check on every write path. Deletion by Files remains possible. |
| A content check that refuses writes by Files to objects that start with the project signature | The smallest change, without a layout change. | The volume service must recognise a file format. Any program can create a file with that signature, so the check protects by content, not by authority. |

Builder chose the first option: a volume domain for projects with the project service as its only client. Collections and the volume archive do not cover that domain, so a backup of projects is a separate condition for the product. Projects in the trash count toward its eight objects. When no object is free, the refusal says that the trash can be emptied.

**Condition for the product profile:** a corrupt read reported by the volume service must affect only that object. A corrupt answer to a read therefore no longer closes the document session. A project that only fails authentication or format checks already refuses itself alone.

### D. Space for larger projects

Settled with the project domain. The service refuses a project above 64,896 stored bytes at create, save and restore. A save of an allowed project does not fail for lack of space, and the service never drops an older version to make room. Host tests in `sdk/byuf-service` fill all eight objects with their older versions. The volume format has its own ADR, owned by Builder.

### E. Restart within a session

The first version does not restart the service ([#1539](https://github.com/BaryonOS/BaryonOS/issues/1539)). A later one uses the shared recovery path for all services, not a mechanism of its own. This section states what that path may lose and what it has to provide. A replacement starts from the volume and the key service only. It never reads the memory of the process that ended. Files does none of the steps in the third column yet: today it only reports that the service is gone.

| State | When the service ends | Who holds the rest |
|---|---|---|
| Saved projects, older versions, names, trash | Never lost | Volume |
| Text that is not saved | Not lost by this fault | Files, until it closes the project |
| A change without a reply | Unknown: stored completely or not at all, and never sent again | The volume decides. Files has to read the revision again. |
| Upload in progress | Lost | Files has to send it again |
| Handles, the open project, decrypted parts | Lost | Files has to open the project again |
| Questions and permissions, also those already given | Lost. The user is asked again. | Nobody |
| Keys | The three wrapping keys never leave the key service, which keeps running. The secrets of the open project are in the memory of the service while it uses them, and end with it. | The key service holds the wrapping keys, the volume holds the sealed secrets of each project. |

The shared path has to provide four things:

1. **A higher epoch for each new process.** Handles of the old process are then refused. The random service refuses request numbers that it has already seen, so the numbers of a new process start in its own epoch. With the same epoch it can open projects but not save them.
2. **A report to the volume service that the old process has ended** (`Service::detach`). Without it, an upload that was cut off stays registered, and every later save in the project domain is refused as busy. The native volume service does not receive such a report today. This concerns every client of the volume that may be replaced.
3. **The new process ID at the volume service and the key service.** Both accept one fixed sender today.
4. **New reply handles at both services, and a random service that accepts requests again.** The key service reads the reply handle for random bytes once, at its start. When a reply cannot be delivered, it stops that connection until it restarts itself (`retire_random` in `sdk/examples/keyring`). A replacement with the first three can then open projects but not save them. No host test covers this, because it is in the native program.

A host test ends the service at each request of eight kinds of change, before and after the request is handled. The next process finds the old or the new project with its image and older versions, refuses a permission or handle of the old one, and can save. The kernel part and a native case are open.

## Verification

Host tests cannot replace the native acceptance cases in [BYUF.md](../implementation/BYUF.md). Before the product profile includes the service, the evidence must cover every owner condition above in a packaged guest, including power loss before and after a commit, a service crash with an open project, a second client, a forged or stale handle, and a cold restart followed by reopening.

**Rollback:** Remove the service from the profile. Projects then appear as locked items with their bytes unchanged. Reverting the key domains makes key state of the raised version unreadable for the older code, which refuses it. Test images must then be created again.
