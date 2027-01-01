# ADR-QUEUE-SHARE-20261223 — A sender leaves a place in the queue for each other sender

**Status:** Proposed. Host tests and QEMU only.

**Decision:** An endpoint has a queue of 20 messages (16 until 1 January 2027). A process that already has a message in that queue may add another one only while a free place remains for each other process that may send and has no message there. Another process without a message may use any free place. An endpoint with one sender works as before.

## Problem

Several processes send to one endpoint of a service, for example `init` and the apps to the volume service. The queue was first come, first served. One sender that sends faster than the service reads could hold all places. The messages of the others then waited for as long as that lasted. Recovery depends on such messages: the instruction to pause, to connect again or to stop.

## Rules

1. **Who counts.** Each live process, other than the receiver, with an unrevoked SEND right to the endpoint. The kernel reads this from its own tables. No process declares anything.
2. **First message.** A process without a message in the queue may take any free place. The receiver may not: when it sends to itself, rule 3 holds.
3. **More messages.** A process with a message may take a place when more places are free than there are other processes under rule 1 without a message.
4. **Answer.** Without a place the call returns -8 (Again), as for a full queue. IPC_WAIT with SEND uses the same rule, so a process does not wake for a place that it may not take.
5. **Order.** Messages stay in the order in which they arrived.

## What follows from the rules

- While the rights stay the same, a process without a message always finds a place. A test checks this in 20,000 random steps, once with 4 and once with 19 senders and the receiver.
- There are at most 20 processes. The queue has a place for each of the 19 that are not the receiver, so they can all have a message waiting at once. A constant check in `crates/capability-core/src/lib.rs` stops the build when a higher `MAX_PROCESSES` breaks that. There is no separate limit on the number of senders of a service.
- The initial source handoff reported 812 KiB of additional release-kernel memory. The source-bound `native-system` comparison against the accepted page-protection baseline on 1 January 2027 adds 804 KiB to the loaded kernel range. Each static `Engine` and authority snapshot grows from 635,304 to 942,824 bytes. Source review finds no new copy of these tables on a kernel stack; individual emitted frames are not a complete stack-depth bound.
- A process gets -8 only while the queue holds a message. So there is always something for the receiver to read, and each read makes a place.
- The kernel reads the tables only when the number of free places is not above the number of references to the endpoint. One search covers at most 20 processes with 256 handles and 20 messages. A send does it up to twice. IPC_WAIT does it for each SEND condition at each selection of the next process, under the kernel lock. The most expensive case that was built costs about 17 microseconds for one waiting process at each selection (host build on a fast desktop processor). Measured again on 1 January 2027 with release settings, 16 conditions, about 1,000 rights and every filling of the queue, the most expensive case took about 9 microseconds, both with the old sizes and with the new ones. One right is enough for it: IPC_WAIT accepts the same handle in all 16 conditions, and each condition searches again. It needs a queue that is almost full and a sender that waits for more places. This is a measured case, not a proven maximum. If it matters, IPC_WAIT can reuse the answer of an earlier condition with the same handle and interest.

A new paired host release measurement at runtime `d5f44c626327` uses the actual pure IPC-wait decoder/evaluator, 16 repeated SEND conditions, 992/990 rights for the 16/20-process variants and every queue occupancy. Each occupancy has seven batches of 128 evaluations. The maximum across occupancies of the median batch mean is 7.235/7.681 microseconds; the largest batch mean is 7.492/7.912 microseconds. The twenty-process case meets the 30-microsecond case budget. These are finite host observations, not maximum individual latency, a native timing result or a proven worst-case bound. The earlier approximately 9-microsecond observation remains a historical report without its original command or raw log.

## Limits

- The promise holds while the rights stay the same. After a new right is given there can be more processes without a message than free places, until the receiver reads. A process that can pass its SEND right on, or that starts others with that right, can use this again and again. Apps of the desktop session get SEND without TRANSFER and start no processes.
- The rule gives a place, not a time. A service that reads slowly still answers slowly.
- A service that keeps its own list of requests needs its own limit for each client.
- Messages of a process that ended stay in the queue until the service reads them. Only messages that carry a capability are removed.
- From its refusals a process can learn how many other processes may send to the same endpoint and have no message there.

## Not chosen

- **A fixed number of places for each sender.** With 20 places and up to 19 senders this leaves one place each, also when only one of them sends.
- **A queue for each sender.** It costs 19 times the memory and changes the order that services rely on.
- **A reserved place for `init` only.** Services depend on each other as well, and the kernel would need to know which process is special.

**Rollback:** Replace the calls to `place_for` in `crates/capability-core/src/lib.rs` by the test for a full queue, and restore the two sentences in `docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md`.
