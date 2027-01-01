# U04 S3: how the screen reader hears of a change

**Status:** option C agreed by the Builder on 1 January 2027 (#1309, comment 8280725677). Its decisions are at the end and go before the text above them.

**Built, in the TEST build only:** the question, the wake and the sleep of the reader for the window of an application
(rules 1 to 3 and 5 to 7, and decision 6), the number that an equal tree keeps, and "changes too fast to read" as a state of the reader.
**Not built:** the same for the shell, more pieces for each question (decision 1), events (decision 4), speech.

- A tree on its way keeps the length and digest of the one before, or an equal one could not be found. They are overwritten with the window, and when that tree is refused or stalls.
- **Open:** an application that sends a piece just within each second keeps a large tree on its way for minutes. The reader then keeps the older tree and does not hear that it is old. A limit for the whole tree is for the Builder to decide.
- **Open:** equal trees are no change for a reader that has the tree. If they come faster than it can read, each one cuts a reading short, and the reader is woken again for the same number. The number of wakes then follows the typing. No test types in a secret field yet; no application of the TEST build has one in its tree.
- The end of a stalled tree needs no deadline in the sleep: the compositor sleeps long only after 200 ticks without work, and a tree stalls after 100.
- A wake that is older than the reading is dropped by the reader. Answers to older questions come before the wake, because one process sends both in order.
- In the session of the TEST build the compositor did not reach its long sleep, without any message of the reader: applications that sleep each send a message to the input queue about once a second (found on 1 January 2027, #2195). So the last test below shows only that the reader asks nothing.

The text below is the design. It adds to sections 6, 7 and 9 of [the design](U04-ACCESSIBILITY-BROKER.md).
Lines are of `main` at `5dbd3a81d`; **[T]** marks code of the TEST build `BARYON_OS_APP_TREES`, in the change that adds this page. `ws/` is `sdk/examples/window-session/src/`, `m3/` is `kernel/src/m2/m3/`. One tick is 10 ms.

## What exists

- **Endpoints.** The reader asks on an endpoint where only it sends. The compositor answers on one where only it sends (`m3/window_reader.rs:136-149`). The focus change drains the endpoint using the 20-message kernel queue capacity (`wire::QUEUE`), plus the message being handled.
- **Sleep.** `ipc_wait` sleeps until one of up to 16 endpoints has a message, or until a deadline at most 1,000 ticks away (`m3/wait.rs:5-6`). The kernel looks again before it chooses the next process (`m3/wait.rs:243`).
- **The pattern.** An application says once that it sleeps and what focus it knows. The compositor sends one empty `WAKE_TAG` and forgets the sleep; with a full queue it tries again later (`ws/input.rs:467-504`, `ws/main.rs:1787-1800`). The input service does the same (`sdk/examples/input-service/src/policy.rs:355-380`).
- **The reader today.** In the product it reads the shell once, then wakes each second for nothing. [T] asks for the window every 100 ms (`ws/assist.rs:191`).
- **Why that keeps the desktop awake.** Each question counts as work (`ws/main.rs:1574-1575`). Only after 200 ticks without work does the compositor sleep longer than one tick (`ws/idle.rs:70-79`, `ws/main.rs:2356-2394`). With a question each 100 ms that never comes. One question each 10 s would still cost 2 s at 100 turns per second.
- **Versions.** A whole window tree gets a new number [T] (`crates/ui-core/src/semantics/wire.rs:269`). The shell has none: its number counts the times it was drawn for the reader (`ws/view.rs:114`).

## Options

| | A. Ask less often | B. Send at every change | C. One wake for each question |
|---|---|---|---|
| Who starts | reader, on a timer | compositor | reader asks once, compositor answers later |
| Idle desktop | never quiet below 2 s; stale above | quiet | quiet |
| 100 changes a second | no extra work | up to 100 messages; queue fills | at most one message until the reader asks again |
| Slow reader | fine | full queue, needs `Resync` | no question, so no message |
| New kernel call | no | no | no |

**Recommended: C.** It is the pattern above with other names. A kernel object for "changed" would save one message and add a call, a right and an object kind. C has no need that justifies it.

## Proposed rules

1. **Question.** When the reader has used what it read, it sends `WAIT` on its own endpoint. It names the numbers of the shell view and of the window tree that it holds, 0 for none. The compositor keeps one question: the process that the kernel names, its session, both epochs and both numbers. A new one replaces it. A `WAIT` that is kept does not count as work, so the compositor stays asleep.
2. **Wake.** If what the reader could get now differs from those numbers, the compositor sends one message and forgets the question. This is also compared when the question arrives, so a change between the last piece and the `WAIT` is not lost.
3. **What the wake carries: nothing.** A fixed header without numbers, window or text, as `WAKE_TAG`. It is a hint and gives no right. The reader asks for the window first; the answer names window and number. Two numbers in the wake would save that one question and are the alternative.
4. **What counts as a change.**
   - *Window:* another window is active, or the window has none any more (page, lock, size, end of the application), or a tree is whole **and its bytes differ** from the one before. An equal tree keeps its number. Without this rule each character typed in a secret field, which draws a dot, gives a wake, and the count of wakes is the length of the secret (INV-7). [T] sends a tree for every new picture (`sdk/examples/table-editor/src/trees.rs:95`).
   - *On its way:* a new tree erases the one before (`crates/ui-core/src/semantics/wire.rs:252-255`). That alone gives no wake; the end of it does, whole or refused.
   - *Shell:* only while a question is held, after a picture, and at most once in 5 ticks, the compositor encodes the shell and compares a digest with that of the view it gave last. A check that is still due is done in a later turn; the compositor is then still in its 200 ticks of short waits.
5. **Place in the turn.** After the picture and the wakes of applications. At most one shell encoding, one `assist_of` and one send. No loop, no wait.
6. **Right.** Just before the send the compositor asks `assist_of` again and compares process, session and epochs with the question. Another result ends the question without a wake (INV-4, N-A15).
7. **Reader.** It sleeps in `ipc_wait` on its answers, for 10 s at most, then sends the same `WAIT` again. That covers any lost question or wake.

## When something goes wrong

| Case | What happens |
|---|---|
| Queue of the reader full | Only if it does not read its answers. The wake stays due and is tried once in each turn, as for applications. Nothing piles up. |
| Reader slow or stuck | No question, so no work and no message. Later it gets the latest state, never the steps between. |
| Reader floods | As today: one message in each turn, after the services, and the compositor stays awake. It cannot fill another queue. One shell encoding in 5 ticks for `WAIT`; a request for a new view still costs one each. |
| Reader dies | The kernel takes the handle away and drops what it had sent (`m3/window_reader.rs:73-85`). The question ends at the next check. No new reader comes until the next opening. |
| Compositor dies | The reader ends with it (`m3/window_reader.rs:48`). |
| Window changes 100 times a second | An application may begin a tree only 5 ticks after the last piece, so at most 20 a second (`crates/ui-core/src/semantics/wire.rs:33`), one piece in a turn. Wakes never outnumber questions. |

**Lock.** The kernel ends the reader in the call that locks (`kernel/src/m2/m3.rs:2271`), at every moment of the steps above. The compositor shows its lock page before that call. In between:
- a page that is not for the reader (`ws/scene/sem1.rs:28-39`) makes "what it could get" nothing. A reader that held something gets one wake, asks, and hears that there is no window, and nothing about the shell. It then erases its copy; also when no answer comes within 5 ticks;
- a question that names nothing is kept, and wakes the reader when the page goes away without a lock;
- `SESSION_LOCKED` ends the question and erases the digests, where the view is erased now (`ws/main.rs:1844-1846`);
- while the screen belongs to the other side of the console (`ours` is false) the reader can get nothing. [T] answers nothing then.

The wake at the lock is a help, not the guarantee. Section 9 wants speech to stop **before** the lock page shows. Only the end of the process guarantees that it stops, and that is later. The speech step must settle this.

## What an application can learn

It gets no message about the reader, and its answers stay the same in number and content. The reader runs in every session, asks, and is woken, also when the setting of section 8.2 is off; it then hears that there is no window.

**What remains: time.** With the setting on, the reader fetches the tree, which takes turns of the compositor and processor time, and later speech. An application can time its own answers and may notice. Nothing here makes that constant. Giving the tree to the reader also when the setting is off would hide most of it, but the verdict forbids it. The test compares answers, not times.

## Focus and content, and section 7

The compositor cannot compare two window trees: it has one buffer. So the **reader** makes the events, from the tree it holds and the next one. It needs about 16 bytes for each of 512 nodes (8 KB, in the reader). An application can still not fake the focus between windows: the window number comes from the compositor.

| Event of section 7 | How the reader gets it |
|---|---|
| `FocusChanged` | another window number, or another node with `focused`. Read first; stops speech |
| `ValueChanged`, `StateChanged`, `StructureChanged` | same window, new number, compared by node id |
| `WindowChanged` | the shell view |
| `Announcement` | a `live` node with other text. One that came and went between two reads is lost. `ANNOUNCE` is not built |
| `Resync` | not needed: every wake means "read again". There is no queue of 64 events |

## Time and memory

**Budget.** Section 7 gives the compositor 5 ms of the 100 ms, and has no line for moving trees.
- Wake: sent in the turn that sees the change, after its picture. The scheduling of the reader comes out of the reserve of 30 ms. With A the wait alone is 0 to 100 ms.
- Moving a tree: 38 KB is about 190 pieces from the application and 190 to the reader, one in a turn each. #2195 counted some 31 calls a turn of 17,000 cycles, about 0.2 ms at 3 GHz. That suggests 35 ms **each way**, before any speech. It is an estimate from older numbers on another load, not a measurement.
- A change within 50 ms after the last tree waits for the rest of those 50 ms.

So C meets its own part, and a full large tree probably does not fit the 100 ms. A shell view (3,201 bytes at most in tests, `ws/view.rs:11-12`) is 16 pieces.

**Memory in the compositor.** One question, two digests and a tick: about 100 bytes of data, and code, to be measured; estimated at one or two pages of the 22 left. The shell check reuses the 16 KiB of `VIEWS`, which is free once the reader has everything; if it is in use the check waits. The 64 KiB for the window tree is a separate, open point.

## Tests

| Test | Number |
|---|---|
| A question of another process, or from before a lock, gets no wake | N-A5, N-A15 |
| Typing in a secret field: bytes of the wake and **count** of wakes do not depend on the length | N-A7, N-A14 |
| Lock while a question is held, while a wake is due with a full queue, between wake and first piece, and halfway a tree; then a search of writable memory for the text | N-A8a |
| A window that changes without end: wakes never exceed questions, and another application gets its key as fast as without it | N-A3, N-A9 |
| Reader that floods, that never reads its answers, and that dies with a question held | N-A9 |
| Change between the last piece and the `WAIT`: woken at once. A page that opens and closes without a lock: woken again | new |
| Same answers to an application with and without a reader, and with the setting off | new |
| Idle for 60 s with a question held: the compositor reaches its long sleep and stays there; the reader wakes 6 times, and once more for the clock | new, #2195 |

## Decisions of the Builder

1. **A reader that never finishes.** A new tree erases the one being read, so a window that changes all the time makes the reader start again. Up to 8 pieces for each question, after measuring, and never more than the queue has room for. After three readings in a row that were cut short the reader has a state of its own: "this window changes too fast to read". It is not silence.
2. **The 100 ms** for a large window is decided before speech, not in this step. Measure both ways first. Then the focused node first, which needs no new message from applications. `UPDATE` comes only if the way from the application alone is too slow: nothing is given away before the whole tree is checked, so "focus first" does not shorten that part.
3. **The wake carries nothing.**
4. **The reader makes the events.** Section 7 of the design says so, with two rules for secret fields and `live` messages.
5. **Shell check:** only while a question is held, only after a picture, once in 5 ticks. Measure it with a moving pointer. Above 1 ms in a turn, a count of changes replaces it.
6. **An incomplete tree.** In the TEST build a delivery ends after 100 ticks without a piece or 1,000 ticks from its first accepted piece, whichever comes first. A replacement generation during that delivery keeps the same total deadline. At either boundary the compositor rejects even the final piece before assembly. The current turn also checks expiry without incoming messages. After loss the reader can learn that no tree is available even if a new partial tree has started. A change of focus, process, epoch or size discards the old delivery.

Three additions:

- "An equal tree keeps its number" holds only for the same window, process and size. The length is compared as well as the digest. The digest is erased with the tree.
- A test shows that a reading which an equal tree cut short ends well: the reader holds nothing, says 0, and is woken when the tree is whole.
- **Lock and speech stay open, and block speech.** Speech must be silent before the lock page shows, and a wake does not guarantee that. The Builder reads that design before any speech code.

What an application can learn from time is accepted for the TEST build only. It is judged again with the setting of section 8.2.
