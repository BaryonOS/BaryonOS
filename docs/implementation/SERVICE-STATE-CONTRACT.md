# Recovery contract for system services

Status: **architecture contract** under
[ADR-SERVICE-RECOVERY-20261222](../decisions/ADR-SERVICE-RECOVERY-20261222.md),
22 December 2026. Four parts are implemented: the automatic reset
([ADR-AUTOMATIC-RESET-20261222](../decisions/ADR-AUTOMATIC-RESET-20261222.md)), the
replacement of the network service
([ADR-SERVICE-TABLE-20261222](../decisions/ADR-SERVICE-TABLE-20261222.md)), the
replacement of the volume service ([Volume](#volume)) and the
log of failures without a screen
([ADR-INCIDENT-LOG-20261222](../decisions/ADR-INCIDENT-LOG-20261222.md)). The rest is
not implemented, except where the text says so.

**Binding** (owner decisions): services restart independently through one shared
mechanism; old authority ends and is not copied; an unknown result is never
reported as saved; attempts are bounded; a possibly compromised state is not
restored blindly; protection does not cause the outage; the Security Floor is the
same in every state; the recovery environment does not depend on the desktop; AI has
no part in it.

**Proposed** (until the implementer has reviewed it): how that is done. This covers
the epoch counter, the reserved resources, the steps for init, the replacement
order, the storage of the crash record, the recovery triggers and the copy rules. A
different mechanism is acceptable if it keeps the binding properties and passes the
same cases.

Source: reading of main `53f31dec4`, profile `native-window-session-net`. No
build, native run or fault injection was done. Open pull requests change the
volume protocol and add TPM sign-in keys, so this page fixes invariants, not table
layouts or key formats.

## One mechanism

There is one recovery path for all services. It extends what exists:

| Part | Task | Exists today |
|---|---|---|
| Kernel | Detects an end or hang, revokes authority, resets the device, counts attempts, performs the replacement as one transaction | `Engine::exit`, `restart_checked` for the compositor group |
| Service table | One fixed entry per service: image, grants, clients, dependencies, state class, limits | Spread over `manifest`, `survivable_fault` and `restart_checked` |
| Init | Asks for the replacement, tells clients, chooses the limited state | `restart_service_group`, pause and resume messages |
| Service | Starts from durable or empty state and reports ready | Volume mount, network start |
| Client | Closes old handles, connects again, resolves unknown results | Compositor and settings clients |

A new service needs a table entry and a contract section, not its own restart
code. The table is part of the verified kernel image and cannot be changed at run
time. The kernel enforces limits even if init asks for more.

### Rules

1. **Order.** The kernel replaces a service only after the old process is dead, its
   authority is revoked and its device requests have ended. The replacement gets a
   new PID, new endpoints and a new epoch, and copies nothing from old memory.
2. **Epochs.** Request epochs come from a kernel counter per service. They are the
   constant 1 today, so a replacement would accept its predecessor's numbering.
   The surface and input epochs of the compositor group already advance.
3. **Transaction.** Preflight reserves every process, frame, endpoint, node and
   handle slot before anything is closed. It succeeds completely or changes
   nothing. The resources for one replacement stay reserved from boot, so that
   recovery also works when memory is full. The reservation covers the largest
   single service, not the sum. The compositor group is outside it until its size
   is measured, because its buffers would hold a second copy of the screen memory.
4. **Connections.** A client learns of a replacement only from init or a
   kernel-written generation word, never from the service. It closes its old
   handles before using new ones.
5. **Unknown results.** A request without a valid reply is `Unknown` if it could
   have changed state. It is checked by reading and never sent again automatically.
   A request that only reads also returns an error if the service failed on it; an
   input that fails every time must not start a loop. During a replacement, clients
   get "not available" at once and do not wait without a limit.
6. **State classes.** Each kind of state is *rebuilt*, *held by the client*, or
   *durable*. State that is in none of these classes is lost and the contract says
   so. A replacement never reads the memory of the failed instance.
7. **Repeated failure.** Attempts are bounded per service and for the system as a
   whole, with a growing delay. A failure during start counts. After the limit the
   service stays off and the system is limited. A failure of a service that the
   limited state needs leads to a controlled restart. The count of such restarts is
   kept in one reserved page of memory that a reset preserves and a power cut
   clears. The loader counts per image and over all images. After the limit it
   prefers another valid release or a recovery slot, and it stops only when no
   verified image can run. `ADR-AUTOMATIC-RESET-20261222`, which comes with the
   reset change, defines this record.
8. **Integrity.** A replacement starts only from an image that the running system
   already trusts. Service images are embedded in the kernel image today, so in a
   signed start they are verified with it, and a replacement needs no disk and no
   new trust decision. This must stay true if images move to disk later: a
   replacement never depends on the service that failed, so the storage path keeps
   its own copy in memory. This does not cover a
   changed kernel: that needs a verified restart.
9. **Component replacement.** Installing a new version of a service uses this same
   path. It also needs a signed image with the correct role, a version that is not
   below the floor, a compatible contract version, and the old image kept until the
   new one reports ready. It is not part of the first release.

### Hang detection

A hang needs a sign of progress that the kernel can see. Two signs are needed: a
service answers a kernel or init probe within its period, and its oldest accepted
request does not pass its deadline. A probe alone misses a service that answers
while its device requests never finish. A wrong but well-formed answer is not
detected by either; the client checks what it can, such as revision, length and
checksum. Processor load alone is no hang. A service
gets its share of processor time before a missed probe counts, and the period and
the number of missed probes are measured under load first. A false detection is a
defect with its own count.

A third sign comes first, because it needs no change in any service: the processor
time that a service uses without making one system call. The kernel already has both
numbers. It finds a loop, not a service that waits for ever or that makes calls
without finishing; the two signs above find those.

- Waiting costs no processor time. A slow disk, a paused virtual machine or a busy
  computer therefore does not raise this sign.
- In short KVM runs without a fault the highest value was 1 or 2 ticks of 10 ms. A
  loop reached 1000 ticks in ten seconds. This is no baseline.
- The first version only records. The highest normal value in the endurance runs,
  with a stated margin, becomes the limit per service.
- The display target of 2 seconds includes detection, so the display limit has to
  stay near one second. If normal work comes close to it, the service splits its
  work; the limit does not go up.
- Init is included, also while it replaces another service. Init cannot replace
  itself, so the kernel restarts the machine under the restart limit.
- The sign never ends an application.

### Waiting during recovery

A recovery step is a replacement, the retirement of an old presentation, the start
of a session, an ordered shutdown or a restart. A step that waits for a party that
does not answer turns one fault into two. One rule therefore holds for every step:

**A recovery step depends only on the kernel, on init, on the processes that it
replaces, and on time. Every other party is optional.**

- **Fixed limits.** Every wait for another process has a limit that is fixed before
  the wait starts. When the limit passes, the step goes on without that party and
  treats it as "does not answer". The party learns the new generation later through
  rule 4, or its own contract ends it.
- **No answer is a refusal.** Where the step asked for a permission or a decision,
  "does not answer" means refused. A silent policy service may delay or deny a
  request; it never lets one through.
- **A limit does not escalate.** A limit that passes for an optional party never
  ends the session and never restarts the machine. Only a failure of the step
  itself may do that, and such a failure counts as an attempt under rule 7. A
  silent init and a replacement that does not report ready are such failures.
- **A full queue is silence.** A send that finds no place in the queue of another process
  counts as "does not answer" for that process. It is no failure of the sender.
- **One budget.** A step has one time budget, and the waits inside it stay within
  the recovery time that the project owner set for its component: 2 seconds for
  the display and 5 seconds for a single service, binding after the baseline. No
  wait brings a limit of its own on top of that. The budget also holds while
  another process takes all the processor time that it can get; how the scheduler
  achieves that is the choice of the kernel.
- **No unwatched party.** A party whose answer a step cannot do without, such as a
  replacement that has to report ready, is under the hang signs above. The start of
  a session has a deadline like every other step.
- **The kernel acts for a silent init.** Init cannot run a deadline on itself. When
  init is the silent party, the kernel ends the session and restarts it, as one
  counted attempt under rule 7.
- **The record does not wait.** The incident record of a step is written without
  waiting for the service that stores it. While that service is away the loss is
  bounded and counted.

Test duty: every native recovery case of this contract also runs with each other
live process in a loop, one process at a time, from before the fault. Outcome and
limit are the same as without the loop. A case that fails this shows a defect of
the step, not of the looping process. The duty is due at the acceptance of a
recovery step, at the acceptance of a change to one, and in release verification.
A change that touches no recovery step repeats nothing.

First native runs with one looping process (KVM, one start per case, no baseline)
showed steps that do not meet this rule yet; for example, the display came back
about eleven times as slowly while one unrelated service looped. The cases are
recorded with the kernel owner.

Known limit: the message that gives an app its new display names no generation, so
two display faults in a short time can still reach an app. It ends, with its unsaved
work, when the second fault falls in its rebind. It stays without a display until the
next replacement when init reads its answer only after the next group is installed,
and some apps end themselves after 60 seconds without one. The repair is that an app
reports the loss of its display itself.

### How old authority ends

`Engine::exit` revokes every capability that the dead process issued or held, and
all descendants. For a channel the receiver is the issuer (`channel` in
`window_session.rs`), which gives two cases:

| Channel | Issuer | When the service dies |
|---|---|---|
| Client to service (requests) | Service | The client's send right is revoked; the client still has to close the dead handle to free its slot |
| Service to client (replies) | Client | The service's send right goes; the client's receive endpoint stays open and can hold old replies |

The reply endpoint must therefore be replaced too. PID and epoch checks reject an
old reply, but a new endpoint removes the case.

## Network

| State | May be lost | Who holds the rest |
|---|---|---|
| DHCP lease, DNS cache, link epoch, configuration epoch | Yes | The network; rebuilt by a new DHCP exchange |
| Random seed for DHCP and TCP | Must be lost | New entropy request |
| Open connections, owner tokens | Yes, reported as closed | Applications decide whether to reconnect |
| Shell status | No | The kernel already publishes a down record while the service is dead |

- **Requests in flight:** a sent frame has an unknown result and is not repeated
  by the kernel. Clients see a closed connection, never a silent resume.
- **Rights:** the NIC and entropy capabilities end with the owner. The product
  profile has no client channels, so nothing needs rebinding. A profile with
  clients also renews their channels and per-destination grants from the manifest,
  not from the old service.
- **Limited state:** offline, with everything else working.

## Volume

| State | May be lost | Who holds the rest |
|---|---|---|
| Acknowledged documents, history, settings | **Never** | Disk: two alternating table copies |
| Unsaved draft | **Never** through this fault | The client's own memory; [Files](NATIVE-MATERIAAL.md#unsaved-text-after-a-power-cut-2258) also keeps text on the disk |
| Commit without a reply | Result is `Unknown` | Client keeps revision, request ID and content; disk decides |
| Staged upload or install | Yes | Client sends it again after rebinding |
| Read cache, counters, upload tokens, `CreateOnly` bindings | Yes | Not needed; the new epoch makes them invalid |

- **Requests in flight:** the block driver resets the lane if the owner dies with a
  request pending, and refuses new requests until the reset is acknowledged. The
  replacement mounts only after that, so an old write cannot land after recovery
  has read the tables. A lane that does not acknowledge stays unavailable.
- **Mount:** recovery reads the tables from disk. A replacement never formats: a
  volume that was mounted earlier in this boot and now looks blank, foreign or
  corrupt leads to the limited state.
- **Resolving `Unknown`:** `STAT` returns revision, request ID, length and content
  checksum. Expected revision plus one with the same request ID, length and
  checksum means committed. The unchanged revision means not committed, and the
  user can save again. Anything else is a conflict. The draft stays in all cases.
  The request ID is correlation, not proof of ownership.
- **Rights:** both block grants (volume range, read-only probe of sectors 0 to 3)
  and every request and reply channel are issued again with the same scope. A
  read-only session stays read-only.
- **Project service:** its volume channel is renewed in the same way. Its own
  handles end, as items 4 and 11 of
  `ADR-BYUF-PROJECT-SERVICE-20261222` (pull request 1552) require.
- **Limited state:** applications stay open with their drafts, saving is refused
  with the reason, and no local copy is made silently.

**Implemented** for the profile `native-window-session-net`, for a service that faults
or exits. The kernel side is `kernel/src/m2/m3/window_volume.rs`; clients learn of the
new service from `peer::Storage` in the SDK runtime. Not implemented: a service that
hangs, and the profiles with protected projects, where its end still ends the session.

- A disk that was blank when the service mounted it, and to which no write completed,
  may still be blank for the replacement.
- Whether a damaged table copy held a later state (issue 1862) is read again by the
  replacement. A save that was cut off inside its last sector then counts as lost, and a
  loss that the ended service had found is no longer reported once a save wrote over it.
- A right on an open document ends with the old service. Files, which got that choice
  from the person, gives the app the right on the same document again. The app takes it
  only for the document that it still has open. When Files has ended or the document
  is changed there, the app keeps its unsaved work and says how to go on.
- After the last attempt the kernel closes the links at once, so no app waits for an
  answer that cannot come.

## Keyring

| State | May be lost | Who holds the rest |
|---|---|---|
| Master key, domain keys, generator state in memory | Must be wiped | Only the durable wrapped key state, when a profile has one |
| Issued key generations and revocations | **Never** go back | Durable state plus an independent minimum generation |
| Counters | Yes | Not needed |

- **No key without sign-in:** a replacement starts locked. It never receives keys
  from the old process, the kernel or a client. Keys return only through the normal
  unlock, which stays with the sign-in design (pull requests 1545 and 1564).
- **Lock is not a fault:** after a lock the key process is dead on purpose. The
  restart path must tell this from a crash and leave it alone.
- **Requests in flight:** a key creation or revocation without a reply is
  `Unknown`. Durable state decides, and an index is never issued twice.
- **Rollback:** without an independent trusted minimum generation, durable state
  can be an old copy. Automatic restore is then refused.
- **Rights:** only the volume service receives a request channel, and only in a
  key-state profile. The administration channel can export the wrapped master key,
  so it goes to the recovery principal named in the manifest and to nobody else.
  A volume replacement and a key replacement each renew the channel between them.
- **Without key-state profile:** the service has no clients in the product, so
  its loss affects no stored data. Ending it without stopping the session is a
  smaller first step than replacing it.
- **Limited state:** encrypted content is locked, other content stays usable.

## What the code needs first

| Need | Today | Services |
|---|---|---|
| NIC starts again after its owner ends | The device is reset, but only boot initialises it; block lanes do initialise again | Network |
| Entropy stays available after an owner ends with a request pending | The broker keeps the source off until reboot, to protect device memory | Network, keyring |
| Files accepts a new storage channel, PID and epoch | Rebinding covers display and input; changed storage fields end the application, and the storage epoch is read once | Volume |
| Files can leave the uncertain state | It is permanent for the session; add the `STAT` check above | Volume |
| Settings accepts a new storage channel | It already re-reads its compositor link when a generation word changes; use the same method | Volume |
| Normal shutdown still works after a block request ended with its owner | In profiles with `power_gate` (session lock), one unfinished request refuses power-off for the rest of the boot; the replacement's completed mount and flush must settle it | Volume |
| `survivable_fault` and `observe_exit` accept the service | Session stops | All |

The write latch in `virtio-core` never opens again during a boot. Only test
profiles register ranges for it today. If the volume range is ever registered, a
write cut off by a service fault keeps the volume read-only until reboot.

Resetting or initialising a device again must keep the present rule: no memory is
reused before the device acknowledges the reset. Exact capability quotas at a
replacement were not measured; preflight has to check them.

## Order of implementation

1. **Network.** Smallest contract and no clients. Needs the first two items.
2. **Volume.** Protects user work and is needed for FR-O04 in
   [FULL-TEST-RELEASE](../FULL-TEST-RELEASE.md).
3. **Keyring.** After the sign-in design and durable key state are settled.

Each step needs these native cases in a disposable virtual machine:

| Case | Pass |
|---|---|
| Service faults while idle, and with a device request pending | Replacement serves; other applications keep running |
| Old handle, old epoch and old PID used after replacement | Refused, with no effect |
| Volume faults before, during and after the table write | Each acknowledged save is present; each unacknowledged save is whole or absent, and Files reports which |
| Volume faults with an unsaved draft open | Draft unchanged and can be saved |
| Volume is blank or damaged at replacement | No write; limited state |
| Keyring faults while unlocked | No key usable until a new sign-in; no older generation accepted |
| Service faults at every start | Limit reached, limited state, no loop |
| Preflight lacks one resource | Nothing changed |
| Each case above, with one optional process looping from before the fault: not init, and not a process that the case itself needs | Same outcome within the same limit; the session goes on. A replacement of the looping process is a second, separately counted fault ([waiting during recovery](#waiting-during-recovery)) |

## When recovery itself fails

| Situation | Rule |
|---|---|
| Init, the recovery manager, ends or hangs | Init keeps no state that only it knows. First step: the kernel performs a controlled restart, because confirmed writes are already durable. Later step: the kernel replaces init from the service table, and the new init reads the live services from the kernel. A second init failure in one boot always restarts. |
| A party that a recovery step asks does not answer | The step goes on without it when its limit passes, and the session goes on ([waiting during recovery](#waiting-during-recovery)). |
| A service fails while another is being replaced | The kernel finishes or refuses the current transaction, then handles the next. Transactions do not nest. |
| Several services fail together | Replace in dependency order: keyring, volume, then settings and project service, then the compositor group. Network is independent. All count toward the system limit. |
| A dependency is gone | A dependent service waits in its limited state and keeps running. It is not replaced for the fault of another. |
| No free processor time | Kernel detection and init run before applications while a recovery is active. |
| No free memory or handles | The reservation in rule 3 is used. It is refilled before the next replacement is allowed. |
| The input source or the input policy ends | The kernel ends the compositor with the same cause. Init then replaces the three processes as one group, within the limit for the display. The incident log names the process that ended first. A new group that ends before it is ready is one more failure of the display: init replaces it again within the same limit on attempts and the same time to report ready. Past a limit, and at the first start of the session, init ends the session. A loop is only recorded, but a policy that loops while the source waits for an answer makes the source end after its limit, and then the group is replaced. A new display covers the session until init opens it. With an account the person then signs in again, so a fault does not open a locked session. Still open, and required before sign-in is added: a session that was locked must stay locked in the new group. Today init does not know that the user locked a session without sign-in, so after a replacement that session is open again. |
| Graphics load or a graphics fault | The compositor group already has its own path. Software drawing is the fallback. |
| Storage saturated or stuck | A lane reset has a deadline. Without an acknowledgement storage stays off and the system is limited. |
| Kernel failure | Restart. A failed kernel does not write to user storage and does not repair itself. |

Partial availability is the normal result: every task that does not need the
failed service continues, and the shell names what is not available.

## Fault or compromise

| | Ordinary software fault | Suspected compromise |
|---|---|---|
| Signs | Exit, processor exception, missed progress | Image or state fails verification, a signature or version floor fails, authenticated system or key state fails to open, a rule that correct code cannot break is broken. One damaged document is a storage error of that document, not a sign for the whole service |
| Affected part | Replaced automatically | Stopped and contained; not replaced automatically in this boot |
| State | Durable state that passes its checks, client drafts | Not trusted. Kept for examination, not loaded |
| Authority | New, from the manifest | New, only after a verified restart |
| Keys and sessions | Locked if the key service was involved | Locked; new sign-in |
| User data | Continues | Read from a verified copy or an earlier revision that passes verification; the user chooses |
| System state | Normal or limited | Limited or recovery |

- A repeated ordinary fault is not proof of an attack, but it ends in the limited
  state and not in more attempts.
- A component does not judge its own integrity. The verified loader and the TPM
  state do that for the system; the kernel does it for a service.
- Client drafts from a contained application are shown as text or data to the
  user. They are not executed and do not restore rights.
- If the kind of failure is not clear and an integrity check failed, the right-hand
  column applies.

## Automatic protection

Detection uses fixed, explainable rules on events that the kernel and services
already see: refused capabilities, stale epochs, failed authentication, crashes,
exceeded quotas and failed integrity checks. It works locally and sends nothing.

| Allowed automatically | Not allowed automatically |
|---|---|
| Stop or replace one component within the limits above | Lower the Security Floor |
| Withdraw rights of one component, reversibly | Delete user data, keys or recovery copies |
| Refuse new network connections of one component | Lock the user out of data that is intact |
| Record an incident and tell the user when it matters | Restart the system for a warning |
| Slow repeated requests of one component | Extend its own rules or rights |

To keep protection from causing an outage:

- One rule acts on one component. Two or more components at the same time, or a
  component that the desktop or recovery needs, requires a confirmed integrity
  failure.
- Each measure has a stated reason, a fixed end condition and a way back in
  Settings or recovery.
- Measures share the attempt limit of the recovery path, so that protection and
  recovery cannot keep undoing each other.
- If the detector fails, existing protection stays and the system continues
  without new measures. The detector is not a precondition for starting.
- A new rule first only records. It may act after its false alarms are measured in
  the endurance runs.

AI may read the incident record, explain it and propose a step, under the user's
permission. It cannot act on it.

Two further ideas were assessed on 23 December 2026:

| Idea | Decision | Reason |
|---|---|---|
| Move a suspect process to a decoy with false files and a false network | Rejected | The signs that would start it already allow the kernel to stop the process, and then nothing is left to observe. A decoy keeps suspect code running, adds copies of services to the trust base, and after a false alarm it shows the user false files. An app cannot name an object without a right to it, so a lure adds no signal either. Assess it again only when a measured gap in detection remains after orderly shutdown and the incident record work |
| A throwaway environment for one app | Later, as a way to start an app and not as a new layer | An app already has its own process and memory and only the rights of its manifest. What is missing is forgetting: "open once" gives one chosen object for reading, no network, and no right that is remembered afterwards. Saving makes a new object through the normal question |

### Signals and reactions

"Today" was read from source for the profile `native-window-session-net`,
including the pending automatic reset. The last column keeps a false alarm from
becoming an outage.

| Signal | Today | First reaction | When it repeats | Against a false alarm |
|---|---|---|---|---|
| A service exits or causes a processor exception | The network service and the display group (compositor, input source, input policy) are replaced; the end of init, the volume service or the key service ends the session | Replace the service | Attempt limit, then limited state or restart | None needed: the end is a fact. An ordered end, such as a lock, is not a fault |
| A service uses processor time without a system call | Not seen | Record; later replace, see [Hang detection](#hang-detection) | As above | Counts processor time of the process, not clock time |
| A service misses probes or a request deadline | Not seen, except while the display service is replaced or a device request runs | Record; later replace, see Hang detection | As above | Both limits are measured under load first; a service that waits for a device is not at fault |
| An application does not answer | Not seen | The shell says so and offers Wait and Close | The same choice again | Never ended automatically; unsaved work may still return |
| A block request passes its deadline | The lane is reset; without an acknowledgement storage stays off | Reset the lane; the result of a write is `Unknown` until checked | Limited state, reading only when a check allows it | One lane reset is no sign of a failing disk or an attack |
| Stored data fails its checksum | The record is refused; settings use the other copy | Use a valid earlier copy and record it | Limited state for that domain | One damaged document affects only that document |
| Key state or an encrypted object fails authentication | Refused | Keep it unread, lock what depends on it | Limited; new sign-in or recovery | A wrong password is an ordinary refusal and not this signal |
| An image or policy fails its signature or version floor | The loader refuses it | Start another verified image | Recovery | Has no tolerance: a failed signature is never accepted |
| A capability or stale epoch is refused | The caller gets an error; nothing is counted | Record the class, once per process and period | Record. Slow or stop one process only after its rule is measured | A stale epoch is normal just after a replacement and is not counted then |
| A quota or queue is full | The caller gets an error | Record; the caller waits, but [not in a recovery step](#waiting-during-recovery) | Slow that process | High load alone never stops a process |
| The kernel stops scheduling | The watchdog resets the machine, on one chipset family | Restart | Restart limit, then another image, then stop | The first start has a longer time |
| Many signals from one component at once | Not combined | One incident with a count | As the strongest signal alone | Repetition does not make a weak signal strong |

## Crash and incident record

- `crates/system-journal` defines the bounded record types. There is no second log.
- Each record holds time, build, service, kind of fault, attempt number, action and
  result. It holds no user content, names of documents, keys or memory contents.
- The record of a fatal failure must survive the reset. A failed kernel does not
  use the user volume for it. It uses a reserved area that the next start checks,
  copies to the journal and clears. The automatic reset provides that area; the
  copy to the journal is a later step.
- The record is bounded and cannot be silently changed by an application. Old
  entries are removed first; the first entry of a repeated incident is kept.
- The user can read, export and erase it. It never leaves the device by itself.

## Independent recovery environment

- It is its own signed image with the recovery role, in two slots that only the
  loader writes
  ([ADR-B03-RECOVERY-SLOTS-20261222](../decisions/ADR-B03-RECOVERY-SLOTS-20261222.md)).
- It needs no desktop, no user settings, no user volume and no network to start. A
  network is optional and off at first.
- It uses the same kernel, capability rules and Security Floor. It is not a second
  operating system or a lower layer of supervision.
- It opens the user volume read-only. Writing, restoring and erasing are separate
  actions that the user confirms. Protected content needs the recovery code or
  sign-in.
- Three sources are independent of the running desktop: the two recovery slots, a
  recovery medium made by the user, and a recovery copy on another device or disk.
- The loader selects recovery and does not depend on init or the kernel that failed.
  Today's record lets it read a recovery slot only when no release slot may run.
  `ADR-AUTOMATIC-RESET-20261222` adds the start of recovery after the restart limit.
  Starting it because the user asks for it
  ([RECOVERY-UX](../design/RECOVERY-UX.md) already has that action) still needs an
  addition to ADR-B03-RECOVERY-SLOTS-20261222 and its own review.
- The order in which recovery sources are tried is fixed in the verified loader or
  recovery image. It is not read from settings or a volume that may be damaged, and
  it never selects a version below the security floor.
- Before recovery overwrites an image or state that failed verification, it keeps a
  bounded copy or at least its digest and the reason, where space allows.

### Recovery copies

- The desktop may add a recovery copy but has no right to change or delete an
  existing one. Removal is a separate, confirmed action with its own right.
- At least one copy is outside the write access of the running system: a
  disconnected disk, or a NAS that keeps earlier versions and refuses deletion by
  the client key.
- Copies are encrypted and authenticated before they leave the device. The key for
  opening them is not stored next to them.
- A copy counts only after a test restore was verified. Restoring makes a new
  revision and does not overwrite the present one.
- After a suspected compromise, copies made since the first sign are marked, and an
  older one is offered first.

## Overhead

Recovery functions must cost little when nothing is wrong. Measure with and
without them, on the same workload: idle processor time and wake-ups, reserved
memory, message latency, storage writes, start time, and energy on the reference
hardware. Probes use an existing timer tick and do not wake an idle processor by
themselves. Limits follow from the baseline.

Related work: [#697](https://github.com/BaryonOS/BaryonOS/issues/697),
[#1539](https://github.com/BaryonOS/BaryonOS/issues/1539),
[K05](K05-PROCESS-MANAGEMENT.md).
