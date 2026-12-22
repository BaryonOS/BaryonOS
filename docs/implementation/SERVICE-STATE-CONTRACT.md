# State contract for restarting network, volume and keyring

Status: **proposal** for the implementer, 22 December 2026. Nothing here is
implemented or accepted. Source: reading of main `53f31dec4`, profile
`native-window-session-net`. No build, native run or fault injection was done.
Open pull requests change the volume protocol and add TPM sign-in keys, so this
page fixes invariants, not table layouts or key formats.

A fault in any of these three services stops the session today. The contract says
what must hold before each may be replaced instead.

## Rules for all three

1. The kernel replaces a service only after the old process is dead, its
   authority is revoked and its device requests have ended. The replacement gets
   a new PID, new endpoints and a new epoch, and copies nothing from old memory.
2. Request epochs come from a kernel counter per service. They are the constant 1
   today, so a replacement would accept its predecessor's numbering.
3. Preflight reserves every process, frame, endpoint, node and handle slot before
   anything is closed, as `restart_checked` does for the compositor group. A
   failed preflight changes nothing.
4. A client learns of a replacement only from init or a kernel-written generation
   word, never from the service. It closes its old handles before using new ones.
5. A request without a valid reply is `Unknown` if it could have changed state.
   It is checked by reading and never sent again automatically.
6. Restarts are limited per service. A failure during start counts, so input that
   makes the service fail at every start ends in the limited state, not in a loop.
   The limit and period are Builder's choice and need a measurement.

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
| Unsaved draft | **Never** through this fault | The client's own memory |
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

## Order and acceptance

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

The rules cover accidental faults. After suspected compromise the session is not
continued: a verified restart with new authority is required.

Related work: [#697](https://github.com/BaryonOS/BaryonOS/issues/697),
[#1539](https://github.com/BaryonOS/BaryonOS/issues/1539),
[K05](K05-PROCESS-MANAGEMENT.md).
