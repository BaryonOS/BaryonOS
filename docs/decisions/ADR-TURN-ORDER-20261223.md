# ADR-TURN-ORDER-20261223 — A process that waits for others goes before one that computes

**Status:** Proposed. Measured in QEMU with KVM only.

**Decision:** On the single-CPU scheduler, a ready process that used little time goes before a ready process that computes. The kernel adds up the time that each process uses. At each tick, a process whose sum is more than half a tick counts as computing until its next turn, and one tick of time leaves its sum. At most 64 turns go before a ready computing process. Within each group the process whose last turn is the longest ago goes first.

## Problem

Work on the desktop is a chain of short steps. A key goes from the input source to the input policy, the compositor and the app. For its new picture the app sends many small requests to the compositor and waits for each answer.

[ADR-K-SCHED-CONTINUE-20261126](ADR-K-SCHED-CONTINUE-20261126.md) ends the turn of a process whose call returns -8 (Again), because it waits for another process. That stays. The next process was then chosen in slot order, and this decision replaces that part. When one app keeps the processor busy, that app gets the rest of a 10 ms tick in every round. So each step of the chain that finds no message yet costs up to 10 ms. With the file browser in a loop, a digit took 6.7 s to appear in the calculator and the history panel took 10.4 s to open. Without that load they took 0.07 s and 0.39 s.

## Rules

1. **Time decides.** The kernel adds up the time that each process used, with the processor's time-stamp counter. At a tick, a process whose sum is more than half of the time since the last tick counts as computing until its next turn. That time then leaves its sum, and the rest counts later. No more time leaves the sum while the process waits for that turn. At the start every process counts as computing.
2. **One turn behind.** A process that counts as computing goes behind the others for one turn. After that it is judged again.
3. **Limit.** After 64 turns in a row that went before a ready computing process, that process gets the next turn.
4. **Order.** Within each group the process whose last turn is the longest ago goes first.
5. **One tick at most.** A turn still ends at the next tick. This decision gives no process a longer turn and interrupts none.
6. **No priorities.** No process has a class, and none can ask for one. The rule reads only what the kernel itself measured.

## What follows from the rules

- A process counts as computing once for each tick of time that it uses, however it divides that time over its turns. A test checks this for 10,000 ticks with random steps.
- When every process computes until the tick, the order is the plain rotation of before. The milestone test M3 checks that order for 16 processes.
- A process that gives up its turn just before the tick gains nothing, because its time counts. Under the plain rotation such a process left almost nothing to the process after it.
- Services that ask again and again with very short steps cost a computing process little, because of the limit in rule 3.
- A process that computes keeps most of an equal share, whatever the others do. In searches with up to 16 processes that work against it, the lowest share was 0.89 of an equal one while every tick came on time. A tick that comes late, after a kernel call, costs more: 0.87 remained when a call ran past the tick by 10% of a tick, and 0.66 at 25%. These are results of a search, not a proof and not a lower bound.
- The sum of a process stays with its slot. A new process in that slot takes it over, so starting processes again and again gains nothing.
- The time between a tick and the next process belongs to no process. A stop of the computer below, or ticks that come in a row, therefore change no sum.

The choice is in `crates/kernel-core/src/turns.rs`, without hardware access: the kernel passes the time in. Only ratios of measured times matter, so the speed of the counter does not.

## Measured

Host times from the key to the complete new picture, median of five, in QEMU with KVM. The image was the recovery stack of pull request #1594 with this change. The host also did other work.

| Action | File browser in a loop, before | File browser in a loop, now | No load, now |
|---|---|---|---|
| Digit in the calculator | 6.7 s | 0.33 s | 0.09 s |
| Open the history panel | 10.4 s | 0.79 s | 0.47 s |
| Close the history panel | 10.4 s | 0.83 s | 0.45 s |
| Ten digits, one every 80 ms | one digit arrives | all arrive, 0.99 s | all arrive, 0.81 s |

Without load the history panel opened in 0.39 s before this change. The difference with 0.47 s lies within what the other work on the host can cause; it was not examined further.

## Limits

- The times are host times in one virtual machine with KVM, on a computer that also did other work. The differences are much larger than the spread, but these are no baseline values.
- Ten keys within a hundredth of a second still lose digits while an app loops: the input queues hold 16 events. A person does not type that fast.
- The multi-CPU path keeps its own queue and is unchanged. No profile of the product uses it yet.
- Services that poll with `yield` when they have no work still use the processor. This decision does not make them sleep.
- A ready process can wait longer than one turn of each other process. In a model one process waited 22 ticks behind 15 others.

## Not chosen

- **Count turns instead of time.** This was the first version. A process that gives up a turn went first, whatever time it had used. Review showed that a process could compute until just before each tick and keep almost all the time, and that two services with steps of 150 microseconds left 4% to a computing process.
- **Set the sum to zero when a process counts as computing.** This was the second version. Review showed that a group of 15 processes could then divide its time so that a computing process kept 0.38 of an equal share.
- **Only a process whose event came goes first.** It was built and measured. The first change after a key still took 3.5 s with an app in a loop, because the chain also gives up turns without a wait.
- **Let a call that returns -8 keep the turn.** That brings back the slow network of November (ADR-K-SCHED-CONTINUE-20261126, amendment).
- **Change the compositor and the apps so that they give up fewer turns.** The compositor was changed and measured. On top of the first version it gave no clear gain, and every later app would need the same care.
- **Priority classes.** They need a policy for who gets which class, and a second rule against starvation.

**Rollback:** Replace the calls to `Turns` in `kernel/src/m2/m3.rs` by the rotation from `current + 1`, restore the checks of the milestone case `test-m3-syscall-spin`, and restore the sentence in `docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md` §3.
