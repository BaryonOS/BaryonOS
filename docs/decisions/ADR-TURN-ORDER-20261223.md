# ADR-TURN-ORDER-20261223 — A process that waits for others goes before one that computes

**Status:** Proposed. Measured in QEMU only, with KVM and with software emulation.

**Decision:** On the single-CPU scheduler, a ready process that used little time goes before a ready process that computes. The kernel adds up the time that each process uses. At each tick, a process whose sum is more than half a tick counts as computing until its next turn, and one tick of time leaves its sum. Those that go first do so for at most 64 turns and at most half of the time between two ticks. After that, only one that had no turn since the last tick still goes first. Within each group the process whose last turn is the longest ago goes first.

## Problem

Work on the desktop is a chain of short steps. A key goes from the input source to the input policy, the compositor and the app. For its new picture the app sends many small requests to the compositor and waits for each answer.

[ADR-K-SCHED-CONTINUE-20261126](../DECISIONS.md) ends the turn of a process whose call returns -8 (Again), because it waits for another process. That stays. The next process was then chosen in slot order, and this decision replaces that part. When one app keeps the processor busy, that app gets the rest of a 10 ms tick in every round. So each step of the chain that finds no message yet costs up to 10 ms. With the file browser in a loop, a digit took 6.7 s to appear in the calculator and the history panel took 10.4 s to open. Without that load they took 0.07 s and 0.39 s.

## Rules

1. **Time decides.** The kernel adds up the time that each process used, with the processor's time-stamp counter. At a tick, a process whose sum is more than half of the time since the last tick counts as computing until its next turn. That time then leaves its sum, and the rest counts later. No more time leaves the sum while the process waits for that turn. At the start every process counts as computing.
2. **One turn behind.** A process that counts as computing goes behind the others for one turn. After that it is judged again.
3. **Limit.** Between two ticks, the order of rule 2 holds for 64 turns and for half of the time that the last such interval took. After that, a ready computing process goes before one that had a turn since the last tick. A process that had no turn since the last tick still goes first.
4. **Order.** Within each group the process whose last turn is the longest ago goes first.
5. **One tick at most.** A turn still ends at the next tick. This decision gives no process a longer turn and interrupts none.
6. **No priorities.** No process has a class, and none can ask for one. The rule reads only what the kernel itself measured.

## What follows from the rules

- A process counts as computing once for each tick of time that it uses, however it divides that time over its turns. A test checks this for 10,000 ticks with random steps.
- When every process computes until the tick, the order is the plain rotation of before. The milestone test M3 checks that order for every process that can exist (20 since 1 January 2027).
- A process that gives up its turn just before the tick gains nothing, because its time counts. Under the plain rotation such a process left almost nothing to the process after it.
- Services that ask again and again leave a computing process about half of the time or more, because of the limit in rule 3. With steps of 3 microseconds they leave it more than 95%.
- While every tick comes on time, a process V that always computes gets no less time than any other process, up to a constant. The argument has three steps:
  1. V stops counting as computing only by a turn of its own, and that turn lasts until a tick. V then had no turn since that tick, so rule 3 does not put it behind a computing process. Of the others in its group, only those whose last turn is longer ago go before V, and each of them once.
  2. So a process that counts as computing gets a turn only while V counts as computing too, and only when V had a turn since the last turn of that process.
  3. So for each time that another process counts as computing, except the first, V does so as well. Each time stands for one tick of used time, and what remains in a sum stays below one and a half ticks.
- A tick that comes late, after a kernel call, costs more. When a call runs past the tick by 10% of a tick, a model that visits every state gives V 0.90 of an equal share with 2 processes and 0.87 with 3. At 25% it gives 0.75, 0.69 and 0.66 with 2, 3 and 4 processes. Searches with up to 16 processes found 0.87 and 0.66. The argument above gives a lower bound of 0.81 and 0.60 for any number of processes. The model does not contain the limit on time of rule 3. That limit only lets a computing process go earlier, so it does not lower these figures.
- The sum of a process stays with its slot. A new process in that slot takes it over, so starting processes again and again gains nothing.
- The time between a tick and the next process belongs to no process. A stop of the computer below, or ticks that come in a row, therefore change no sum. Idle time in the middle of a tick, after a process ran in it, does not shorten that tick, so the time that leaves a sum stays the whole tick. When no process ran yet, the tick is measured from the first one. The kernel cannot reach that case in the middle of a tick today, because only the clock ends idle time; an interrupt of a device that also does so needs that start first.

The choice is in `crates/kernel-core/src/turns.rs`, without hardware access: the kernel passes the time in. Only ratios of measured times matter, so the speed of the counter does not.

## Measured

Host times from the key to the complete new picture, in QEMU with KVM, while the host also did other work. Two images with the same sources, except for this decision, ran in turn; both contain the services that sleep without work (#1668). The table gives the median of nine measurements with an app in a loop and of twelve without load.

| Action | File browser in a loop, before | File browser in a loop, now | No load, before | No load, now |
|---|---|---|---|---|
| Digit in the calculator | 6.7 s | 0.26 s | 0.05 s | 0.07 s |
| Ten digits, one every 80 ms | 8.9 s | 0.99 s | 0.81 s | 0.81 s |
| Open the history panel | 10.5 s | 1.4 s | 0.37 s | 0.37 s |
| Close the history panel | 10.4 s | 1.5 s | 0.37 s | 0.36 s |

All ten digits arrived in every measurement.

The limit on time costs up to 0.4 s with an app in a loop. An earlier comparison, on images in which the services did not sleep yet, gave 0.34 s without that limit and 0.51 s with it for a digit, and 1.2 s and 1.6 s to open the panel.

The limit is there for slow computers. The table gives the time of the first start with a blank disk, from power on until the keys are stored. The three images ran at the same time under software emulation and shared two processors of the host; the values are medians of eight rounds. This table is older than the first one: its images do not count ticks that arrive during idle time as whole ticks and contain no sleeping services.

| Order | First start |
|---|---|
| Plain rotation | 22.5 s |
| At most 64 turns first, no limit on time | 30.1 s |
| This decision | 25.7 s |

## Limits

- The times are host times in one virtual machine, on a computer that also did other work. The differences with the plain rotation are much larger than the spread, but these are no baseline values.
- The first start on a slow computer still takes longer than under the plain rotation, by about 3 s in the table above. Services that ask again and again cause this.
- Ten keys within a hundredth of a second still lose digits while an app loops: the input queues hold 16 events. A person does not type that fast.
- The multi-CPU path keeps its own queue and is unchanged. No profile of the product uses it yet.
- Services that poll with `yield` when they have no work still use the processor. This decision does not make them sleep.
- A ready process V can wait longer than one turn of each other process, but at most about two ticks of time for each of them. While V waits, all time goes to the others. The sum of another process stays between minus one half and one half of a tick while it does not count as computing, so it can use one tick, and one more in the interval in which it starts to count as computing. From then on it goes behind V. In a unit test in which 15 others delay V, it waited 18 ticks. The longest wait found by construction is 23 ticks, and the limit is 30.

## Not chosen

- **Count turns instead of time.** This was the first version. A process that gives up a turn went first, whatever time it had used. Review showed that a process could compute until just before each tick and keep almost all the time, and that two services with steps of 150 microseconds left 4% to a computing process.
- **Set the sum to zero when a process counts as computing.** This was the second version. Review showed that a group of 15 processes could then divide its time so that a computing process kept 0.38 of an equal share.
- **Only a process whose event came goes first.** It was built and measured. The first change after a key still took 3.5 s with an app in a loop, because the chain also gives up turns without a wait.
- **Limit only the number of turns.** This was the third version, with 64 turns. On a slow machine each of these turns takes long, and 64 of them filled almost the whole time between two ticks. The first start then took longer than under the plain rotation (see Measured).
- **Let a call that returns -8 keep the turn.** That brings back the slow network of November (ADR-K-SCHED-CONTINUE-20261126, amendment).
- **Change the compositor and the apps so that they give up fewer turns.** The compositor was changed and measured. On top of the first version it gave no clear gain, and every later app would need the same care.
- **Priority classes.** They need a policy for who gets which class, and a second rule against starvation.

**Rollback:** Replace the calls to `Turns` in `kernel/src/m2/m3.rs` by the rotation from `current + 1`, restore the checks of the milestone case `test-m3-syscall-spin`, and restore the sentence in `docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md` §3.
