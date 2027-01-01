# Native window session — U01 build contract

Source base: `0fe648b`, working branch `codex/mature-native-session-20261102`.
This contract describes ongoing work; it does not close U01 and changes no points.

## Result and boundaries

A native compositor shows Materiaal and Calculator as two separate
CPL3 processes. Only the compositor owns DisplaySource; only the input source
owns InputSource. Applications get exclusively their own SUR1/INP1 channels.
The existing document, key and volume rights remain unchanged. The new
graphics library uses bounded pre-generated glyph images and
own vector icons, without a runtime font parser or new privileged code.

The compositor manages window positions, stacking order and input focus. An app cannot
overwrite a system border or claim input from another window. The
kernel supplies the real sender of every message; a client ID or coordinate
never grants rights. Per window there is a bounded backing store, one
SUR1 receiver and a bounded INP1 offer/ACK queue. In total at most
1,400,000 pixels of backing store, two windows, no heap or shared app memory.

## Recovery

The user-space supervisor decides on recovery. A compositor error must not destroy a
document draft or calculation. The supervisor first retires
exclusively the four recorded old presentation handles per app (`0x53`, phase
`a2=1` of this unreleased ABI1.11 profile). An app-owned reply receiver
otherwise stays open after peer exit and an ongoing RPC cannot read its pause request.
Retiring closes those old handles without allocations, new processes,
epochs or changes to storage, control or the old process capability. The apps
thereby return from their old RPC, pause presentation and confirm that
via their existing control route. Only after both real pause confirmations does
init request the construction phase (`a2=0`); that requires prior retirement. The
supervisor can then restart the recorded compositor/input service group with fresh process identities,
capabilities and epochs. Apps bind those new channels explicitly and draw
again. Storage and document channels are not replaced in the process. The old
channels no longer deliver success. Recovery does not widen device rights.

The explicit app cleanup after retirement treats only `BadHandle` per
individual old handle as already closed. Other close errors remain errors,
both owners are tried and no input or frame ACK arises.
Normal `close()` semantics and the existing RPC budgets remain unchanged.

The init policy then separately guards Wait-for-Pause, Wait-for-fresh-READY
and Wait-for-Rebind-ACK. The old readiness mask is cleared at the start of recovery
down to the two persistent app bits. Only a successful construction syscall plus
validated fresh boot identities/generation/epochs opens the READY phase; that
starts again with exclusively app bits. Rebind requires all three current
service notifications in that phase. ACK7 and ACK8 apply exclusively in their own phase;
old READY notifications cannot open the rebind gate.

An ended network or storage service is replaced through the same call with phase
`a2=2`, without the group. The kernel holds the fixed service table and the limits for
services and group; see
[ADR-SERVICE-TABLE-20261222](../decisions/ADR-SERVICE-TABLE-20261222.md).

An ended app starts again through the same call with phase `a2=4` and its old process
handle. Init asks; the image and the rights stay those of the fixed table. The kernel
refuses a living app, another caller and a call while the display is replaced, and it
answers "again" until the old process is cleaned up. Calculator, Photos, Diagnostics,
Sheets and Files can start again. Sheets and Files get new links with the volume service
first (section 5.3 of [VOLUME-ENDPOINT-BINDINGS.md](VOLUME-ENDPOINT-BINDINGS.md)). In an
image with the project service Files does not start again yet: its links with that
service are made only at the start of the machine.

- **The right to the display.** Init holds exactly `SEND | TRANSFER` on the ingress of the
  compositor, and nothing of the kind on the source or the policy. The new app gets `SEND`
  and cannot hand it on. The right of init ends with the compositor, and the next one gives
  a new right.
- **A locked session starts nothing.** From the first LOCK call on the kernel answers -28
  for every app, whatever its state, also while that LOCK still waits. In a profile with
  the two gates of an unlock (B01-KEYRING-LOCK.md, 7.1) that ends when Gate 2 opens again,
  and it also holds when the Key Service ended on its own. Without the gates nothing ends
  it before the next start of the machine.
  Behind a sign-in (`native-sign-in`) the Key Service does not decide. The
  kernel starts an app only when a session was opened in the present lock epoch and was not
  locked or retired since, no LOCK waits, and the sign-in service has not ended. The check
  and the start are one system call. Init also drops every waiting request at a lock.
- **The kernel does not count the starts.** Init asks only after an action of the person,
  for one app at a time, and never by itself after a crash. The change that adds the caller
  (issue #1758) has to test that in init.
- **Checks after a start.** The kernel audits the new process, init and the compositor, and
  the invariants of the capability engine. The images of the gates, projects, documents,
  recovery and USB tests also audit every process; the product image is tested as it is.

Init asks for this phase when a person opens an ended app again; `run_reopen_app.py` tests
that whole path. `run_window_key_gates.py` tests the phase with the kernel in the place of init.
`run_window_sign_in.py --case reopen` tests it before and after a new sign-in, and after the
lock epoch changed behind an open desktop. Nobody can ask from the lock page, so the refusals
before the first sign-in and during a waiting LOCK have host tests only (`keylock::signed_in`).

**The profiles of the sign-in.** `native-sign-in` holds the parts that a product needs: the
right to make the first account, the session calls, the links and the restart of the sign-in
service, and its part in the health of an update. `native-window-session-product` is
`native-window-session-net` with it. For the signed VM journey, pass `--account` to both
the build and the run of `tools/run_installer_service.py`. This case installs the release
with sign-in from a virtual USB drive. Its password sessions are TEST evidence on a disposable virtual TPM (ADR O2).
The default power-cut run keeps the desktop without accounts.
The installer itself runs from `native-window-session-net`. A kernel with the sign-in that
starts as an installer stops before it makes any process. `test-window-session-sign-in` is the
product profile with the orders of `run_window_sign_in.py`, the reports to it and the checks of
the stacks. `tools/build.py` refuses any other kernel that holds the text of these orders.
**Files are not encrypted behind the sign-in:** it opens no keys, so whoever has the disk can read
them. **A real computer is not supported by this profile yet:** the conditions for a physical TPM
in [TPM2-CRB.md](../contracts/TPM2-CRB.md) are open, among them encrypted and salted sessions, so
secrets cross the TPM interface in clear. Until then a kernel with `native-sign-in` stops before it
makes any process when the processor does not name a hypervisor, with
`WINDOW:FAIL:NOT_A_VIRTUAL_MACHINE` on the serial port (`--case physical`). The screen does not
work yet at that moment, so it shows no reason. All evidence is from QEMU with a virtual TPM.

Every failure of a service and every session that ended by itself goes into one
bounded log on the volume. The kernel reports it, the settings service stores it;
see [ADR-INCIDENT-LOG-20261222](../decisions/ADR-INCIDENT-LOG-20261222.md).

The kernel contains only the bounded process/manifest mechanics, no rendering,
input focus policy or font parser. Partial initialization, wrong caller,
living old service, stale process capability, endpoint/frame shortage and wrong
generations must fail closed. Existing diagnostic profiles remain
separately usable.

## Window sizes

Files and Calculator can get another size. Other apps keep their fixed size and
show no maximize button. A person can drag an edge or a corner, press the maximize
button, press twice on the title, drag the title to an edge of the screen, or use
the keyboard: Super with the arrows for halves, quarters and all of the desktop,
and Alt+F8 with the arrows for any size. While a size is chosen only an outline
moves; the app is asked once, when the person lets go.

The third row of the window menu puts this window and the window before it side by
side; pressed again it puts them one above the other. On a desktop that is higher
than wide, or too narrow for two windows, that order is reversed. The row names the
other window or says why nothing can happen: this window has a fixed size, there is
no second window that can change its size, or there is no room for both. Windows on
opposite halves or quarters share one line, however they got there. Dragging that
line, or Alt+F8 with the arrows, sizes all of them at once. A double click on
a shared edge centres its divider on the second release. Moving the pointer
while holding the button instead drags the divider. Cancelling the gesture
discards the pending click. For a single divider,
Left or Up reduces the first share and Right or Down increases it. Each step is
five percent of the available span rounded to the nearest pixel. Shift keeps
fine adjustment. Home and End preview the two limits. Enter applies the change
and Escape cancels it. The line stays between
30 and 70 percent of the desktop, and no window gets smaller than its smallest size.
It starts in the middle again when a window gets a place there and no other open
window has one.

The window menu offers **Swap places** when two running windows occupy
opposite halves and both have finished resizing. The focus stays with the
same application. The divider stays in place. Equal-sized windows exchange
positions directly. Otherwise the larger window draws its smaller frame first,
then the other window draws its larger frame. If the second request is refused,
the compositor requests the original size of the first window again.
The command uses the same hit area and label for the pointer and accessibility
tree. The other menu actions keep their semantic identifiers.

When at least two other visible windows can share the screen, **Choose a
window…** lists each partner by name with side-by-side and stacked choices.
Open the menu with Alt+Space or the title button. Use the arrow keys and
Enter or select a row with the pointer. Escape returns to the parent menu.
The compositor rechecks the available partners before acting. The quick
pairing command remains available without opening the list.

| Message on CONTROL | From, to | Meaning |
|---|---|---|
| `20, slot, width, height` | compositor, init | another size for this window |
| `19` | init, app | read the new size and draw it |
| `19` | app, init | the app changed over |
| `21, slot` | init, compositor | no: the size is outside the limits, or the app ends, recovers or is changing |

The endpoints and permissions of the app stay as they are. The app asks its
surface for its size under an epoch that is `RESIZE_EPOCH` later, and the
compositor accepts exactly that epoch, only for a window for which it asked. From
then on both sides drop every message of the old epoch. Waiting key presses stay
in the queue; waiting pointer events do not, because their places belong to the
old size. After a display is replaced, the kernel gives ordinary, lower epochs
again.

The old picture stays on the screen until the app has drawn the whole new one.
Behind a lock the new picture is seen only after the sign-in. The app gets no
pointer events in between.

Pictures of apps share a store of 1,750,000 pixels, because a process has at most
2,048 pages. The new and the old picture of one window are both in it for a
moment. The compositor keeps the store without gaps. A window grows only while
every window can still go back to its own size afterwards; otherwise it keeps its
size. A smaller size waits until another change is finished. At 1280 by 720 one
window can fill the desktop while a second one keeps its size; at 1920 by 1080
none can fill it. Two windows that fill the desktop together need the same room, so
at 1600 by 1000 with double-size text they stay as they are.

When a person asks for another size while the app still draws the last one, the last
wish follows. A window that is moved during a change stays where it was put. An app that never
answers keeps its old size and picture, and its part of the store. An app that
cannot open its surface after a change keeps its work, but it draws no more until
the display is replaced.

## Keys on the chosen layout

The desktop knows the keyboard layout and the apps do not (#2438). It gives a letter key the
name of its letter at the press, and the repeat and the release keep that name, so a shortcut
follows the letter in the desktop and in every app. An app that asks with PEEK_TEXT (opcode 54)
also gets the text of each press. Control, Super and left Alt never give text; AltGr does.

An accent waits in the desktop for the next key. A key without text, a click, a lock, another
window or a page over the apps drops it, and the key does its own work once. Backspace and
Escape take only the accent away. The accent of a password field is another one and never
reaches an app. The on-screen keyboard shows US English and types what it shows.

The queue of an app erases the text of a key when the app has taken it, and at a lock. Files
and Sheets use opcode 54 and keep no accent themselves; text counts before a shortcut, so a
sign with AltGr is typed and starts nothing. A key that starts an accent with AltGr does not
reach the app, which could take it for its own shortcut with Alt.

## Apps that wait for input

An app without work does not ask for input at every clock tick (#2195). After an empty
answer it sends WAIT (opcode 53) with the keyboard focus that it shows: 0, 1, or 2 when it
shows none. Then it sleeps until one of these: a message of init, a message of the
compositor, or one second. The second only limits what a lost message can cost.

The compositor answers WAIT once, when input or another focus waits for the app, with an
empty message under its own tag `0x4e49_4e50_5554_0002`. It carries no event and no right:
the app asks for its input as before, and input that came before WAIT counts too. Every
later request of the app, another window size and the end of the app end the wait. A wake
message can arrive when the app is awake already, so the input client passes over it. Only
a message of the compositor itself counts.

When the display ends, init has the kernel close the channels of the app. The wait then returns
an error, the next question shows the loss, and the app waits for its new channels.

Diagnostics, Photos, Calculator, Spreadsheets and Files sleep this way. The last two also watch
for another storage service, so they look at least once a second.

## Opening an app again

A person can open an app again after it closed or stopped: in the menu, in Search, or
with the button in the window of a stopped app. An app that stops by itself never
starts by itself, and keys that somebody was typing in it start nothing either: that
needs a pause of one second. The app comes to the front only when the person did nothing
else since the request. It comes back at the place and size of its window, without the old
picture. Issue #1758 tracks the parts that are not built yet.

| Message on CONTROL | From, to | Meaning |
|---|---|---|
| `25, slot` | compositor, init | a person wants this ended app again |
| `23, slot, outcome` | init, compositor | 0 it runs, 1 it did not work, 2 it started too often |

Init keeps at most one request for an app, for at most 5 seconds, and starts one app at
most three times in 60 seconds. It starts one app at a time, and none without a request:
after a crash nothing starts by itself. For Files and Sheets, init waits for the volume service to confirm that the old process has lost its access before requesting a replacement. A request that waits ends when the session stops. An app that was opened again but
draws nothing does not hold up a sign-in. The kernel starts no app while the session is locked or locks. A replaced
display gets no answer to a question of the old one.

**The new process for a running compositor.** The kernel fills one record of 64 bytes
at 752 on the startup page of the compositor before the call of init returns: the
process, two reply endpoints, the epochs for picture and input, the input number, zero,
and as the last word the slot plus one. The records at 160 cannot serve for this,
because the running compositor writes its counters over them. The compositor reads the
record only after outcome 0 and clears the last word. While that word is not zero the
kernel starts no other app; it uses the word for nothing else, because the compositor
can write it. The compositor makes the same checks as at its start: no process, endpoint
or input number may be in use, and the process and the lower half of both epochs must
differ from the earlier ones. Epochs are compared for equality only. A record that fails
a check counts as a start that did not work.

`tools/run_reopen_app.py` closes and opens Calculator, Photos, Diagnostics, Sheets and Files twice
in the product image. The recovery case opens Calculator before and after display replacement.
`tools/run_window_sheets.py --reopen` checks the saved versions on disk after opening
Sheets and Files again. The default case retains the two-table handover check.

## System messages

The panel behind the header status (Alt+N) lists at most three messages, the newest
first; older ones come into view when a newer one goes. Three things leave a message:
the clipboard, an app that stopped by itself, and a volume that may miss the last
saved change (#1862). The settings service asks the volume for that when it starts or gets
another volume service, and passes it in byte 40 of its answers. The volume tells it at each
start until a save replaces the damaged copy. The message is private too and names Files as its
source. A dismissed one comes back only after a restart of the display. When the volume service
is replaced during a session, the message waits for the next answer of the settings
service. Tab and the arrows go over the
messages and Close, Delete dismisses the message with the focus. The message of an
app goes when its window closes or the app runs again, and it is private: while the session is locked
the panel and the header know nothing of it. The messages are kept in memory by
`crates/notification-core`, and an app cannot post one. After a restart of the
display an app that stopped is listed again, also when its message was dismissed.

## Acceptance

First host tests for geometry, bounds, focus, offer/ACK, malformed messages
and recovery binding checks; then no_std build/ELF inspection. Native acceptance
requires actually two apps, keyboard/mouse focus, window movement, negative
surface/caller trials and a real compositor error while preserving draft and
calculation. Then real save/list/reopen, independent disk check
and resource cleanup. The physical GPU, real account authentication, screen reader,
full text shaping and human user tests fall outside this gate.

N01 is additionally integrated in a separate native profile; a
network service compile is not native network acceptance. U01/N01 only get
their fixed points if the full existing criterion boundary demonstrably passes.
