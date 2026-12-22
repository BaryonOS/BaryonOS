# ADR-QUEUE-SHARE-20261223 — A sender leaves a place in the queue for each other sender

**Status:** Proposed. Host tests and QEMU only.

**Decision:** An endpoint keeps its queue of 16 messages. A process that already has a message in that queue may add another one only while a free place remains for each other process that may send and has no message there. A process without a message may use any free place. An endpoint with one sender works as before.

## Problem

Several processes send to one endpoint of a service, for example `init` and the apps to the volume service. The queue was first come, first served. One sender that sends faster than the service reads could hold all places. The messages of the others then waited for as long as that lasted. Recovery depends on such messages: the instruction to pause, to connect again or to stop.

## Rules

1. **Who counts.** Each live process, other than the receiver, with an unrevoked SEND right to the endpoint. The kernel reads this from its own tables. No process declares anything.
2. **First message.** A process without a message in the queue may take any free place.
3. **More messages.** A process with a message may take a place when more places are free than there are other processes under rule 1 without a message.
4. **Answer.** Without a place the call returns -8 (Again), as for a full queue. IPC_WAIT with SEND uses the same rule, so a process does not wake for a place that it may not take.
5. **Order.** Messages stay in the order in which they arrived.

## What follows from the rules

- While the rights stay the same, a process without a message always finds a place. A test checks this in 20,000 random steps with four senders.
- A process that waits for a place has a message in the queue. So there is always a message for the receiver to read, and each read makes a place.
- The kernel reads the tables only when the number of free places is not above the number of references to the endpoint. The search covers at most 16 processes with 256 handles and 16 messages.

## Limits

- A right that is given while the queue is full has no place until the receiver reads. The same holds when several rights are given while few places are free.
- The rule gives a place, not a time. A service that reads slowly still answers slowly.
- A service that keeps its own list of requests needs its own limit for each client.
- Messages of a process that ended stay in the queue until the service reads them.

## Not chosen

- **A fixed number of places for each sender.** With 16 places and up to 15 senders this leaves one place each, also when only one of them sends.
- **A queue for each sender.** It costs 15 times the memory and changes the order that services rely on.
- **A reserved place for `init` only.** Services depend on each other as well, and the kernel would need to know which process is special.

**Rollback:** Replace the calls to `place_for` in `crates/capability-core/src/lib.rs` by the test for a full queue, and restore the two sentences in `docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md`.
