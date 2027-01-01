# TASK-NATIVE-MATERIAAL — first native frontend chain

## REV-APP-1 — current paint and correct C entry

The independent app review reproduced a real failure: after a completed
paint, Ready400 remained positive when only tile 0 of a newer generation
had completed. Controller.presented was itself bounded, but the old
measurement flag was incorrect. Every new paint now withdraws Ready;
evidence also checks the current dirty state/generation.
LastPresentedGeneration changes only after that same current generation/epoch
reaches Controller.presented through all actual tile ACKs. Ready400 is
published last, after first writing 0 and the other measurement words, so
kernel pre-emption cannot read a half-published group as successful.

The other targeted review fix replaces the extra entry CALL with CLD, an
actual RSPmod16==8 guard and JMP to the non-returning C function; the kernel
already supplies SysV C-entry alignment. The actual ELF is checked for guard
bytes and a direct JMP without an extra CALL. Nineteen host scenarios pass,
including the previously failing counterexample. Compilation/ELF inspection
remain distinct from native execution.

Additional observer words 504 screen (1 Materiaal/2 Editor/3 Confirm),
512 draftDirty, 520 draftLength, 528 draftFNV, 536 objectID (MAX if absent),
624 LastPresentedGeneration, 632 scale (1 or 2) were agreed with root and
derived from the actual Controller/DocumentSession. This changes no grants,
input policy, draft content or storage. The native build uses a private source
copy with hashed central SDK1.8 inputs; no shared SDK files were changed for
this fix. The separate
`sdk/examples/materiaal/verification/review-fixed.json` binds the failing/
passing evidence and ELF. The older pre-native.json remains identifiable as
the pre-review checkpoint.

The bounded GUI trial also publishes 640 F12PressCount: only an actual
authenticated INP1 event PhysicalKey::F12/Press increments this checked
counter. Repeat/Release or other keys do not count; exhaustion returns an
error and does not wrap. This is not a shutdown function or new grant. Only
after actual Saved→List→Reopened and a real QMP screenshot may the probe use
a new F12Press to let the separate CPL3 controller execute its existing
StopRPC. A late Enter release therefore cannot set the shutdown barrier early.

## TASK-MATERIAAL-NATIVE-APP — separate native app, SUR1 freeze

31ab300 build baseline: main 985ed4d plus frontend be0/d5 and display/input
b2ad. Owner native_ui_apps: ui/surface-protocol, sdk/input-client, new example
sdk/examples/materiaal and this document. Root owns the separate compositor,
bootstrap/central ABI/build/workspace locks. Additional targeted allocation:
ui-core mouse.rs for a public checked button constructor and the app's
Controller for a pointer-only cancellation hook. No other existing files.

App slot 3 receives no DISPLAY/INPUT/Block/Entropy/Key/Network capability.
Compositor 4 has DISPLAY, source 5 INPUT and policy 6 only its own IPC;
actual PIDs remain distinct and come from kernel metadata/startup. Init 0
remains supervisor. The app has three task-channel pairs (volume, INP1,
surface) plus the existing supervisor controlRECV/registrySEND, within the
existing quota of four receive endpoints.

The agreed [SUR1 contract](../../ui/surface-protocol/README.md) has a 48-B
header, 208-B chunk data, at most five chunks per tile and one transaction ID
for BEGIN/CHUNK/COMMIT. Only a complete validated COMMIT plus an actual
DisplayClient blit may receive a positive acknowledgement. Root builds the
ring-3 compositor against the pure
Receiver/CommitReady/commit_with(token,now_tick,callback) interface; no kernel
rendering/GUI policy. INFO reports public screen geometry and the assigned
Rect, not a physical base/stride. The app draws locally; the compositor
validates/adds the assigned offset and protects its mandatory system border.
Canonical row-major grid indices, request/epoch/frame/offset/length/pixel
checks and timeout bound staging.

Input remains **global** over actual GOP width/height. The native adapter
validates the separate 96-B INP1 contract, not a 32-B hardware record. Within
assignedRect it only subtracts the x/y offset; outside it, cancel_pointer
clears only pressed, drag and hover/cursor, without changing draft, keyboard
focus or generation. A release outside Save is not clamped into a click;
re-entry with a button down creates no new press. MouseButtons::checked
rejects unknown bits while retaining the existing private routing constructor.

Startup remains compatible: docEpoch32, docRecv72, docSend80, registrySend88,
controlRecv96, readonly112, volumePID168, appPID176, initPID184. New fields:
surfaceSend544, reply552, compositorPID560, surfaceEpoch568, inputSend576,
inputReply584, policyPID592, inputEpoch600, inputClientID608, scale616.
Counters400..512/failure240 are updated only after actually observed
operations, not as a prepopulated Saved/Presented/Ready trial.

Three 64-KiB caller buffers reside in owned BSS/RW, not on the 64-KiB stack.
The new five-segment linker retains startup40010000 and places
rodata+.data.rel.ro before the RW wildcard in a separate R+NX area 40020000
(max 256 KiB), RW/BSS40070000 and code400b0000. This remains within existing
user-image/quota/W^X boundaries. An actually built ELF and user::parse are
mandatory; the native QMP/image/disk oracle follows only at root integration.
There is no claim of persistent encrypted keys/B02, complete Materiaal, a
screen reader or a full test release.

SUR1 review found and reproduced a known expired Ready token after malformed
traffic. The regression failed on old source; expiry now precedes decoding,
and a fresh native monotonic tick is mandatory at commit admission. Without
a valid deadline the callback must not run, and no positive reply or frame
completion may follow. The deadline concerns admission before blit, not a
vsync promise across pre-emption or supposed rollback of written pixels.
Source, failing/passing evidence and independent re-review are at
`ui/surface-protocol/verification/`.

### Separate app adapter and built ELF

`sdk/examples/materiaal` now contains the actual no_std native caller. All
three task pairs are transferred once to their typed owner; app startup checks
valid, distinct handles and distinct expected PIDs. The app owns no hardware
capability and fabricates no Received envelopes. Each bounded iteration
performs at most four PEEK/ACK pairs, one actual upload step and one tile
transaction. A snapshot is presented only after all ACKs for the same current
generation/epoch. On input/surface loss, Ready is cleared; draft bytes are
preserved and a lost COMMIT reply does not produce Saved.

The supervisor protocol remains the existing SYSTEM tag: READY1 is only
metadata/ELF ready, GO2 starts service use, STOP5 is an explicit supervisor
request, STOP_REFUSED6 replies when dirty/saving, and DONE3 follows only
clean/idle plus cleanup. The exact kernel sender, zero capabilities and a
1-B payload are mandatory. No silent discard, save or change of PID/epoch
authority through payloads. Unsaved text is kept beside the document, see
[below](#unsaved-text-after-a-power-cut-2258).

#### Unsaved work during a window session (FR-S04)

The window compositor keeps a session gesture on the existing input
offer while earlier input to the focused app or its reply is pending.
The wait precedes focus cancellation and is bounded to 20 ticks. An
expired gesture grants no power action. Lock input does not require this
check. Session, Settings and the desktop can reveal Files for a decision.
Authentication and other protected covers cannot be dismissed this way.

Files first refuses STOP5 with STOP_REFUSED6. In an editable dirty editor
it then offers the existing unsaved-work dialog with Cancel focused.
An active save, an app-close decision and an open document menu retain
their own state. Cancel returns to the draft.

Since [#2393](https://github.com/BaryonOS/BaryonOS/issues/2393) one request is
enough. After Save or Discard Files or Sheets tells init that nothing is unsaved
any more (`STOP_ANSWERED`, 27). Init accepts this only from the app that refused
the last stop, once, and passes the same request, shut down or restart, back to
the compositor. The compositor treats it as a new request of the person, so it
also waits for the disk. After Cancel or a failed save the app sends nothing, and
the desktop goes on. The request also ends when the person closes that window or
when the session locks. A new request replaces the old one.

Before the first app ends, init asks Files whether anything is unsaved
(`STOP_CHECK`, 26). Files returns the number, or refuses and asks its question.
Sheets is the only other app that can refuse and is the first to stop, so Cancel
finds every window as it was. Text typed in Files between its answer and STOP5
still refuses the stop; Sheets has ended then.

An app gets two seconds to answer a stop. While Files waits for the disk it says so
every half second (`DISK_BUSY`, 40), and then its two seconds start again (#2498).
The storage service limits each wait. Init takes this message only from Files, and only
while a stop waits for Files, so no app can hold up a shutdown for another one. A
request that came during such a wait still counts when Files reads it. The desktop
also waits until the disk rests, before it passes a stop on. After five seconds it says
so, and closing that page calls the stop off. While init waits, the same page says so,
and a question from Files comes in front of it. Each of both waits ends after a minute:
then the computer stays on and the session page says why, and that changes may be lost
on a second request.

A second request goes on once that text was visible for a second. The desktop marks it
(`ANYWAY`, 0x80 with 9 or 10). Init then waits two seconds for each app and passes over
one that does not close. Init may still not end an app: the kernel ends what is left
three seconds after init is done and writes `WINDOW:APP_ENDED_AT_STOP:<slot>`. An
interrupted write is then the same as a power cut. When init gives up a shutdown because
an app did not close in time, the kernel writes `WINDOW:APP_NOT_CLOSED:<slot>`. The disk
trial then stops at once and names that app. The choice holds for one stop. On the
lock page and the pages before the desktop nothing is forced. The case `stuck-disk` of
`tools/run_disk_layouts.py` covers this with a disk that writes 1,024 bytes a second.

This path adds no app privilege, storage format or autosave.

#### Unsaved text after a power cut (#2258)

Files keeps the unsaved text of an ordinary document on the volume, so that a
power cut, a crash or a restart does not lose it. Only the person saves: the
document and its earlier versions do not change.

- **Where.** The text of document `n` is personal record 32 + `n`
  (`volume_core::KEPT`) of a format 7 volume. Name and text are one COMMIT.
  LIST and SEARCH do not show these records and only the full personal client
  can address them. The storage service lets every other upload go first, and
  kept text never takes the room that one more save of a document needs.
- **When.** While no input waits: once in ten seconds while the text changes,
  within a second when nothing was written in the last ten, and unchanged text
  never. A power cut can therefore cost up to eleven seconds of typing, because
  Files looks at least once a second while it sleeps. After an error Files waits
  ten seconds as well, and a minute after the volume refused a request for lack
  of access.
- **Pause.** One text is written in one go, and Files waits for it. In the
  software-emulated machine (30 December 2026) that took about 0.05 s for a
  small text and 0.25 s for 50 KB. Not measured on hardware.
- **At the next start** Files asks about each kept text: **Restore** or
  **Discard text**. Restored text is open and unsaved. Files says when the
  document was changed later or no longer exists. Kept text that equals the
  document goes without a question. A text that cannot be read hides no other text;
  Files asks about it again at a later list.
- **Removal.** A save, a discard or a return to the stored text removes the
  record with DELETE and PURGE, at the next turn of Files. DELETE is one commit and
  comes first: from then on no start offers the text again. The next start finishes a
  removal that a power cut or a failed disk interrupted, before it asks anything. When
  the power goes before that commit, or the disk refuses it, the next start does offer
  the discarded text again.

Limits: PURGE frees the blocks and removes the names, but the old bytes stay on
the disk until something else is written there, as for every removed document
(#2292). Discarding cannot be undone, but it is no erasure.
Ordinary documents are not encrypted on the disk, and neither is this text.
Files keeps nothing for protected projects, on a read-only volume or on an older
volume format, and does not say so. Text in an open document is not kept while
an earlier text of the same document waits for an answer. Sheets are not covered.

`tools/run_kept_text.py` types in the signed desktop on a partitioned disk while
QEMU logs every write. From the first save on it cuts the power after each write,
with the writes since the last flush present, absent or partly present, and reads
every result with the independent volume reader. Five of those disks, and the disk
as the first run left it, are then started again. `desktop-nightly.yml` runs it
every night, so a pull request that changes this path has to run it by hand.

Local verification on [3aca8ec24](https://github.com/BaryonOS/BaryonOS/commit/3aca8ec2467a730964c6077ac59d7be9f8a62448)
used the packaged `native-window-session-net` image under QEMU TCG
without a NIC. Boot disk SHA-256 was
`e9b7a3654e1b866a46a2eb44fcbff37e3b6576ade49784891b9578b4f25b5582`.

1. Continue from the standard three-boot package check on a copy of
   the data volume. Search for `baryon` and open revision 2. Press End,
   type `j`, then press F10. Cancel with Esc. Switch to Calculator with
   Alt+Tab and request shutdown again. Files returns with Cancel focused.
2. Press Tab twice and Enter to save. Check the 13-byte save reply and
   request shutdown again. Cold-open `baryon 2026xj` at revision 3.
   Repeat the refusal, choose Discard with Tab and Enter, shut down and
   cold-open again. Both later volumes matched the first saved disk
   byte-for-byte. All three continuations ended via S5 with zero live
   processes, zero live handles and QEMU exit 0.
3. On a fresh copy from step 1, use the Menu key (QMP `compose`), four
   Tabs and Enter for Restart instead of F10. Cancel, switch, repeat
   and save. Request Restart again with guest reset enabled. The same
   VM reached a second desktop after the reset write, reopened revision
   3 and powered off via F10 and S5. Both cleanup checks passed.

These continuations are local VM evidence. The standalone preview keeps
its existing supervisor-only behaviour.

#### Storage refusal before session teardown (FR-S04)

A failed block operation leaves the kernel's submission and successful
completion counts unequal for the rest of that boot. A later successful
save cannot clear this condition. Previously, a subsequent power request
could close the apps and then halt at `WINDOW:FAIL:BROKERS_NOT_IDLE`.

After each compositor signals readiness at byte 472, the kernel samples
the volume broker on the existing tick and publishes one aligned word at
byte 936 of that compositor's private WINCOMP1 page:

| Value | Meaning | Request to shut down or restart |
|---|---|---|
| 0 | A disk request runs | Refused with the storage notice; the same request can succeed later |
| 1 | The disk confirmed every write and flush, or there is no disk | Goes on |
| 2 | A write or flush was not confirmed, or the disk failed, and the kernel waits for no request | The first request shows that changes may be lost. The next one goes on when that warning was visible for a second |

A disk that is absent or failed runs no request, so it does not hold the session
open. A failed read changes nothing on the disk and does not count here. Esc
returns to work and withdraws the answer, and on a black screen the second
starts again. The observation conveys no authority, and a later fault can
overtake it: the serial record is then the only report.

A volume service that cannot open its volume keeps running and answers every
request at once with the reason. Word 192 is then 9 and word 232 holds the
reason. Before 23 December 2026 it did not answer, so Files waited for its first
list and did not react to a request to close.

After the apps have closed, the kernel still requires that no broker request
runs. When a request of this boot was not confirmed or a disk failed, the
product reports `WINDOW:FAIL:DISK_REQUEST` and powers off. Probe and session-route builds keep
the strict check and end in `BROKERS_NOT_IDLE`.

`tools/run_session_stop.py` shuts the product image down with F10: without a data
disk one request is enough, and with a disk that refuses every write two are
needed. No native case makes a disk fail completely while the system runs.

Before the first process starts, the kernel waits for two ticks of the timer that
everything else counts on, because programming it can give one by itself. Without
them it writes `M1:FAIL:NO_CLOCK_TICK`,
shows on the screen that the clock of the computer gives no signal, and restarts
until the limit for restarts. The case `no-clock` of the same tool shows this on a
machine without the timer chip.

Before it stops, the kernel tries a second clock: the timer in the interrupt
controller of the processor itself (`kernel/src/m2/second_clock.rs`, issue 2287). It
serves a computer whose timer chip is off, or whose old interrupt controller is. Its
interrupt only wakes the kernel; the ticks are counted from the time stamp counter, so
a false interrupt from a device cannot move the time. A device that keeps sending them
can still slow all apps down (issue 1857). The clock needs a counter that runs at a
constant rate, a timer that goes on while the processor waits, and a speed from the
processor, the timer chip or the power management timer of ACPI. What the processor says
goes first, then the shortest measurement, because a delay only lengthens one. Without a
speed, or with two that differ by more than one percent, the start stops as above, with
`NO_CLOCK_SPEED` or `CLOCKS_DISAGREE`. When only the ACPI timer tells the speed, it is
measured twice and compared with itself. After sleep, which the product does not have yet,
this clock must be started again.

`tools/run_second_clock.py` starts the desktop on such machines. QEMU has the constant
rate only with KVM, so without it the tool needs the profile
`test-window-session-net-second-clock`. That one also gives the kernel a false interrupt
after each tick, and the tool compares the time of the kernel with that of the host.

After a failure the system restarts by itself. When it may not do that any more, or cannot,
the kernel clears the screen and says that Baryon OS stopped, what to do and the code of the
failure. A more precise text, such as that of the clock, stays. A failure before the kernel
has mapped the picture is still on the serial port only. The case `failure-alone` of
`tools/run_signed_desktop.py` compares the whole picture.

The next record describes the behaviour before 23 December 2026, when a value
other than 1 kept the session open.

Local QEMU TCG verification on [b2c83d224](https://github.com/BaryonOS/BaryonOS/commit/b2c83d224bfa7362ff4e095a9bf36080c31a1d24)
used the same product profile and no NIC. The boot disk SHA-256 was
`9a21d9534235102297e35adef6623a78b58b4fcdb004434b7d60d90531b2168c`.

1. Repeat step 1 above after the package check. On the disposable data
   copy only, use the `blkdebug` drive setup in `tools/run_window_session.py`
   with one `[inject-error]` rule, `event = "none"`, `iotype = "flush"`,
   `errno = "5"`, `once = "on"` and no sector filter.
2. Choose Save. There was no save acknowledgement. The active table
   retained revision 2 despite modified data sectors. F10 showed the
   storage notice. Esc returned to the draft with the final letter.
3. Ctrl+S confirmed 13 bytes. F10 and Session → Restart each refused
   teardown. Esc returned to the editor after each request. There was
   no app exit, cleanup, power write or kernel failure.
4. End this VM with QMP `quit`. Cold-boot a copy of the resulting data
   without injection. The editor reopened revision 3 with `baryon 2026xj`.
   F10 reached S5 with zero live processes and handles, exit 0 and an
   unchanged data disk. Only this last stop was a guest shutdown.

#### Bounded app stop (FR-S04)

Init gives each app 200 ticks after sending `[5]`. Only an observed exit
advances the sequence. A delayed `[3]` carries no request identity and
cannot release another app or renew the budget. A dirty editor refuses
promptly and leaves the decision to the user without a timer. If sending
fails with the app still live, or the wait expires, init cancels both
power intents. It never forces an exit or retries the action automatically.
Init retains one pending `[6]` notice when the compositor queue is full.
Each subsequent pass can retry delivery once. A new accepted power request
or compositor loss retires the pending notice. The notice respects
existing covers. Raising a new cover revokes input and clipboard state
just as a local cover change does. Esc returns to the session.

Files waits at most 30 seconds for one answer of a storage service. While it
waits for the answer to a read and init asks it to stop, the wait ends after
one second, so Files still answers init in time. The storage connection then
stays closed until Files starts again. With unsaved work a read keeps its whole
wait, because that work can only be saved over the same connection. An
unfinished change keeps its whole wait too, because its result must become
known. In both cases init cancels the power intent.
Keys that Files did not take yet go before a power request: the compositor
drops F10 after 0.2 seconds while such keys wait, without a notice.

At source `1275c8e5e`, the packaged guest repeated the storage refusal,
manual retry, cold reopening and clean S5 sequence above. Without fault
injection it also completed the unsaved-work cases and a guest restart
into a second desktop with revision 3 intact.

To exercise silence in a separate diagnostic build, let Files consume
only the first authenticated, one-byte stop request without calling
`app.stop_clean()`. Keep its event loop running. Open revision 2, request
Restart from the menu and wait for the refusal. Esc returned to the
editor. End, J and Ctrl+S produced one 13-byte acknowledgement and
revision 3 on disk. A **new** F10 reached S5 with zero live processes
and handles and exit 0. This injection is absent from the product.

The notice can be lost if the compositor cannot receive it. A permanent
app hang, faults during teardown, recovery in the same boot after an I/O
error, physical power states and human validation remain open.

Evidence fields: 400 current UIReady (complete current paint + actual INP1
response), 408 complete frames, 416 actual tile ACKs, 424 delivered keys,
432 mouse events, 440 last actually acknowledged saveRevision, 448 bytes,
456 FNV checksum, 464 actual input ACKs, 472 errors, 480 actual save COMMIT
ACKs, 488 supersededOffers, 496 stop refusals. Heartbeat8/failure240 remain;
an unchanged save is not a new COMMIT ACK. These are measurement fields,
not authority or cryptographic properties.

Twenty combined host scenarios use one actual capability engine, the existing
volume-v7 service, input-core and SUR1. Tested cases are create/edit/save/
reopen, cancellation before and after APPEND, global pointer offset/outside/
held re-entry, 100/200%, read-only, focus regrant with held Control, large
input, I/O, lost input/tile/COMMIT replies, stale half-frames and explicit
cleanup. Ordered RAM sectors and the display recorder are host counterparts;
no native input/display/disk evidence. One additional test applies the actual
kernel user::parse to the actually built x86_64-unknown-none executable,
not a fixture ELF.

This ELF has five monotonic W^X LOADs and 119 image pages. Three 64-KiB buffers
are at 0x40071000 in BSS/RW+NX, not on the stack; read-only data including
font relro is 191684 B, code 84089 B at this checkpoint. The monomorphised
19781 instructions contain no SIMD/FPU or host malloc backend. Exact hashes,
command logs and the actual temporary central SDK1.8 input are in
`sdk/examples/materiaal/verification/pre-native.json`. The temporary patch
is removed from shared SDK files before commit; root must actually integrate
the same central SDK1.8 source and rebuild. user::parse/Clippy/build do not
prove native execution, maximum stack depth or GUI latency. QMP, the actually
rendered UI, cold reopening and encrypted key persistence remain open.

30 October 2026; baseline `61ea727`. Owner `native_ui_apps`: only
`ui/native/**` and this contract. Root owns kernel/ABI/startup capabilities/
build/integration; `git_build_audit` investigates display/PS2 transport;
the memory agent owns m3.rs. Allocator commit `42d4bc9` remains separately
preserved. All 62 full-release criteria remain open; this slice is not a
complete Materiaal environment.

## Checked baseline and boundary

G0 has actual GOP/framebuffer kernel mapping and keyboard polling, but is a
kernel trial with an uppercase debug font, not a user environment. Graphics
bootstrap is incompatible with m3 on this baseline. `graphics::write_pixels`
is already bounded to 80 canonical pixels and reusable in the hardware
adapter. `ui-core` provides actual Set1/PS2-ID0 events and focus routing;
`input-core` provides authenticatable INP1 policy but no native service loop
yet. Volume DocumentSession v7 has been tested natively; this frontend uses
that existing implementation, not a browser broker or separate storage
simulation.

The frontend owns exactly one DocumentSession and its endpoint pair. No
block/entropy/key/network capabilities, firmware/device I/O or framebuffer
pointer. An authorised compositor adapter owns the display capability and
translates only private RAM tiles. The UI grants no authority. A renderer/
controller host test does not prove a native input/display boundary.

## Agreed adapter form (not yet an established kernel ABI)

- Public viewport: pixel width, pixel height and a non-zero display epoch;
  at most the existing 1920×1080 baseline. No physical base or hardware stride.
- Tiles at most 32×8, 256 little-endian u32s / 1024 bytes. Each pixel is
  `0x00RRGGBB`; payload bytes B,G,R,0. The last row/column is shorter. The
  kernel adapter checks the complete rectangle, size and upper bytes before
  the first hardware write. No MMIO slice to Rust Canvas.
- The real input adapter validates the INP1 sender from kernel metadata, tag,
  epoch, client, request ID, canonical fields and focus generation. Only then
  are typed input-core events passed to this frontend. Apps cannot forge a
  source/focus/lifecycle message. PEEK is ACKed only after processing, with
  exactly the received event number; an unsuccessful send consumes nothing.
- Focus/source/queue cancellation ends drag/modifier interaction but preserves
  the draft and selection. A new focus generation inherits no held action.
  A service or display epoch change requires new grants/a complete repaint;
  an old presented frame must not clear new damage.
- `Controller::rebind_input(new_epoch)` is an explicit adapter step after new,
  independently authenticated input-service grants. It retains DocumentSession,
  draft, selection and display epoch, clears only old input numbering/click
  drag, and waits for an actually received valid event from the new epoch.
  This creates no endpoint/capability; old PEEK/ACKs remain closed. Retention
  of physical held-key knowledge during a real service restart remains
  separate source/supervisor acceptance, not a claim of this method.
- A frame reads only its own immutably borrowed view data and produces private
  tiles. Only acknowledgement of the same frame generation **and** viewport
  epoch can approve damage as handled. A failed/interrupted blit leaves damage
  pending.

## First user chain and actual document states

Materiaal displays results from the actual volume list, opens the same object
in the text editor and saves through DocumentSession begin_save/save_next.
Three caller buffers remain exclusively owned by that session. The first
native fixture uses 4096 bytes; the core adds no permanently smaller limit
to the existing 64-KiB volume boundary. Larger caller buffers require a
confirmed owned arena and cannot silently be placed on the 64-KiB user stack.

Caret/selection move at UTF-8 code-point boundaries; document bytes are neither
normalised nor replaced by font fallbacks. The first physical layout is
US-Set1; input methods/grapheme shaping/other layouts remain open. Only
working actions are drawn: open, new, back, save and actual cancel. No
preloaded object list or success based solely on a click. Closing a dirty
document asks to save/discard/cancel. During streaming save, edits are
blocked, progress comes from actual APPEND acknowledgements and cancellation
uses ABORT. Only Saved{revision} may confirm storage status. Conflict, full
storage, denial and uncertain commit preserve the draft. Uncertain work is
not automatically resent. Cold encrypted storage remains open until the
separate persistent-key/B02 chain is ready.

## Maintainable design, text and accessibility

Native colour tokens/radii/spacing come from the single Orbital v2 source
`ui/design/system/tokens.source.json` through the generated
`ui/graphics/src/tokens.rs` at compile time (17 December 2026; previously
`ui/prototype/tokens.css`); no conflicting second colour table
or font network request. Typography sizes and control/focus rules follow
PRODUCT-SPEC. Scaling to 100/200% changes geometry and text together;
focus/status receive semantic roles and visible labels, so colour is not
the only meaning. This slice does not animate. That respects reduced motion
but does not yet prove a system-wide setting or screen-reader operation.

The CPL3 Materiaal app exposes a bounded semantic tree of its own current
controller state through `App::semantics`. Node IDs remain stable for screen
controls and use the volume object ID for list items; parent relationships
identify the window, list and dirty-close dialogue. Roles, labels, physical
bounds, focus, editability, text selection and actual storage status come
from the same frame source. The controller also offers `activate_semantic`
and `set_semantic_value`: before every action they rebuild the current tree
and reject missing, disabled or non-actionable nodes. The caller must also
provide the controller generation from the visible snapshot; a stale
generation is rejected before dispatch. Existing Enter/Space, PageUp/PageDown
and Escape actions use the same checked route. A semantic text replacement
changes only the current draft; saving remains a separate explicit action.
These methods remain inside the app and grant no capability. An undersized
output buffer fails without a partial snapshot. This is still an app-local
API, not IPC to a screen reader, speech output or an OS-wide accessibility
interface. Host tests check keyboard dispatch, stale/disabled actions,
save/reopen, tree structure, maximum list page, buffer boundary, editor and
dirty-close dialogue; they do not prove a native screen reader or user
acceptance.

The separate `--case keyboard` QMP route was executed as a baseline on frozen
source `74d15ac09ac61c8d47a882c3c982711af1a9d891`, fingerprint v3
`24d5f4c112924cfe45681de3fcf3a92f62087e29524f15c74e14d83620891abd`.
In QEMU 10.2.1 (`pc-q35-10.0`, TCG, `qemu64`, 1 CPU, 256 MiB), the run
completed six rendered phases in 136.8 s: ready, editor, dirty, saved, list
and reopened. The QMP trace contains 21 `send-key` requests and six screendumps;
the guest acknowledged 42 keys and zero pointer events. Save/reopen remained
within the same VM session. The disk oracle found object 0, revision 1,
generation 1, 14 bytes with the expected hash and intact canaries. QEMU raw
exit 33 was accepted as normal probe termination (`passed=true`, no timeout,
M1 and cleanup passed).

This is baseline operation only, not execution of the new semantic tree from
`f6ec180103779dfdb1f50088c7a9cfd7338fb955`. The frozen
`ui/native/src/render.rs` hash was
`89c7c99010aa1ca284fdf914543d38ffd6ea0c1891f4c07102c78925d13ce2d9` and does
not contain the newly added stable `SemanticId`, parent and action fields;
the current leaf has hash
`fc2682ebedafe92e4c99501f7d2a12a49f145c7bec92208db2e2fc789fea9434`.
Those new changes were therefore not linked into this guest image or executed
natively. The old source did contain a flat app-local `semantics()` method,
but this run demonstrates no consumer or screen-reader route. Complete
source, disk, QMP and frame hashes are in
[`qmp-keyboard-v3.json`](../verification/native-materiaal-accessibility-snapshot/qmp-keyboard-v3.json);
generated binaries/images exist only in the ignored local
`build/native-materiaal-accessibility-v3/`.

No cold restart/recovery, screen reader, speech output or human accessibility/
UX acceptance was performed. This baseline closes no U criterion and does
not validate the new semantic tree. Release must first integrate the leaf
UI code into one current Materiaal runtime and provide exact source/artifact
binding; this native gate must then be rerun on that source.

The explicitly approved backend is `noto-sans-mono-bitmap = 0.3.2`, with
defaults disabled; regular, size16/32, Basic Latin, Latin1 Supplement and
Specials. No runtime dependencies, build script, allocator or floats.
Rust MSRV 1.56.1; published 7 January 2026. The actual tarball checksum is
`f102c477fd4ec864c149803bf606ecc23bc9329602ec0f99073a728abf454abc`.
Library MIT; the original Noto Sans Mono Regular 2.014 is OFL1.1,
copyright 2022 Noto Project Authors. Font SHA:
`56134342e3d5137fbfcb25361039d4a98def7df75db7dd821ef47c3ae03127b6`,
traceable to upstream Git `636fb222507237549c20e9b23dae54fc9d639ae3`.
Both notices remain under ui/native/licenses. This is a bounded first font
backend, not a definitive visual identity or complete Unicode engine.
Missing glyphs are recognisable replacement characters; stored UTF-8 remains
intact. The old uppercase G0 font is not used for user documents.

Primary sources: [crate](https://crates.io/crates/noto-sans-mono-bitmap/0.3.2),
[upstream](https://github.com/phip1611/noto-sans-mono-bitmap-rs),
[Noto OFL](https://github.com/notofonts/latin-greek-cyrillic/blob/main/OFL.txt),
[existing product agreements](PRODUCT-SPEC.md),
[input contract](NATIVE-INPUT-SERVICE.md) and [GOP baseline](GRAPHICS-G0.md).
Source checking on 30 October 2026 is not an audit.

## Evidence plan and open follow-up

Targeted host tests: UTF-8/range/selection, actual service + capability engine
behind DocumentSession, save/ABORT/conflict/uncertain commit/I/O error, no
false Saved, guards/clipping/colour order of actual rendered tiles, focus
and 100/200% layout. Then Clippy/fmt and an actual scalar none build. Root
integrates actual ring-3 processes/capabilities, QMP keys/mouse, rendered
before/after images **and** operation assertions, disk oracle/cold reopen
and exact image evidence. Screen reader, all seven routes, compositor
recovery, complete editor features, cross-app clipboard, persistent keys
and the rest of the release remain open.

## First executed checkpoint

`python3 -B ui/native/verify.py` was executed with Rust 1.90.0: 14 host
scenarios, Clippy, fmt, feature graph and an actual scalar
`x86_64-unknown-none` build pass. The nine built rlibs are bound through actual
Cargo artifact records and checked with objdump/nm; no SIMD/FPU instructions
or host malloc backend in those objects. Generic controller methods are
fully monomorphised only in the final native caller; this is not ring-3
execution. Exact source/input/artifact binding and commands:
[`ui/native/verification/checks.json`](../../ui/native/verification/checks.json).

The large existing capability/volume host harness initially exceeded the small
default test-thread stack. The same explicit 16-MiB host-test stack as the
SDK harness resolves that; the native 64-KiB stack is neither enlarged nor
approved. An initial compilation required type/API corrections in the new
tests. At the checkpoint above, the targeted checks actually passed again.

Native integration requires a dedicated app linker: font pointer tables reside
in `.data.rel.ro` and must remain R+NX. The old system-app linker places
`.data.*` in one RW page and allows only 48 KiB of rodata; that does not fit.
Measured before final linking: approximately 146 KiB relro +35 KiB rodata
+27 KiB frontend code. A bounded dedicated read-only segment of, for example,
256 KiB fits within the already permitted user-image window and requires no
kernel/capability expansion. Final residency/stack/latency remain to be
measured on the actual linked UI app.

The general `tools/common.py::source_hash` does not yet track ui/. The
component's own evidence therefore additionally binds ui/native and
ui/prototype/tokens.css. Root must extend native image/capture input binding
before UI acceptance; otherwise old UI code could incorrectly appear current
under an unchanged general source hash.

## Follow-up: actually inspected rasters and input rebinding

After checkpoint `be0dc462`, the actual host pixels for Materiaal, editing
and dirty close at 100/200% and 320 logical pixels were inspected with
view_image. The same renderer feeds private tiles; the fixture uses actual
volume/capability-engine requests with synthetic test documents. These are
not native screenshots, a user trial or product acceptance.

Inspection found a missing first list row at minimum height and a modal with
partly obscured background text. The compact header now shows actual list
content, long titles retain space without overlapping metadata, and an opaque
local backdrop visually isolates confirmation. Primary, secondary, danger
and hover states use the same token source. Pointer and PageUp/PageDown can
actually paginate through the volume list; small viewports do not make later
objects reachable only through Tab.

The first controller/text/snapshot source was reviewed read-only by
kernel_storage: 14 scenarios repeated in a dedicated target, five source
hashes unchanged, no concrete blocker within that scope. Its rebind API
finding was addressed in the follow-up described above. That AI review on
`be0dc462` is not automatically a review of all subsequent code. Eighteen
targeted host scenarios, Clippy/fmt and the new scalar build now pass;
`verification/checks.json` binds the current source.
`verification/host-raster-review.json` contains only hashes/observations of
the host images actually inspected and the evidence boundary.

# Integration addition, 30 October 2026: native IPC wait

The experimental `native-system-materiaal` profiles now enable `ipc-wait`
(ABI 1.10). The existing input source and input policy park only when work
is demonstrably absent, preserving their original absolute deadlines.
Desktop-init, controller and compositor recognise exactly ABI 1.8 and 1.10;
ABI 1.9 remains the separate RTC clock and is not recognised as wait support.
The app, SUR1, token, ACK, focus and save contracts do not change.

The independent two-process trial demonstrated queue, deadline, revoke and
PIT-idle execution. That does not yet prove a working Materiaal chain: the
baseline without wait and the input-only wait trial both exceeded the fixed
20,000 PIT ticks after three actual frames. The next built version also parks
keyring/volume when no work is pending and desktop-init only in a quiet Running
phase. The local controller trigger is not hidden in a long receive wait.
The complete QMP operation and cold reopening must still pass. No enlarged
budgets, host-render fallback or new progress points.
