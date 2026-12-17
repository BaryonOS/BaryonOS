# ADR-CURSOR-APP-ROLE-20261217 — Apps request a cursor role for their own surface

**Status:** accepted with amendments by the project owner on 17 December 2026 (PR #1296). This text includes the nine amendments. It is slice 3 of the Orbital v2 cursor system (#1286) and follows item 4 of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md). An independent review of this text found three blocking and seven further points. Items 2 and 4 to 10 and the context incorporate them. A new owner decision is needed only if the implementation widens the trust boundary described here. It serves the existing criteria U02 and U04 and adds no criterion.

**Context:**

- Slices 1 and 2 built 42 cursor roles in `ui/graphics::cursor`. Every native renderer still draws `default`, because nothing chooses another role.
- Familiar desktops show the I-beam over text, the hand over links, and so on (ADR-058). Only the app knows where its text and links are.
- Apps reach the window-session compositor only through SUR1 (`ui/surface-protocol`). The compositor binds each `Receiver` to one peer, the sender PID from kernel IPC metadata. It rejects messages from any other sender, from a stale epoch, out of request order, or after the receiver is retired.
- The compositor alone decides who gets pointer input. Pointer movement goes to a surface only while all of these hold:
  - the surface is focused, visible and not retired;
  - the pointer is inside its body;
  - no cover, overlay, switcher or switcher capture, compositor drag, chrome gesture tail or pending close press is active. The dock and status band lie outside every body.

  App pointer capture ends when the pointer leaves the body.

**Decision:**

1. **Compositor authority.** The compositor renders every cursor. It decides which role is drawn and owns size, contrast, colour, handedness, reduced motion and display scaling. An app supplies a role code and nothing else: no bitmap, no hotspot, no size and no capability.

2. **The operation.** SUR1 gains operation 7, `Cursor`:
   - The message is header only (48 bytes), with `frame = 0`, `tile = 0`, `arg0 =` the role code and `arg1 = 0`.
   - It follows the same receiver checks as every other operation: bound sender, open receiver, current epoch and a strictly increasing request number.
   - It carries the session's SUR1 version, and the reply echoes it. `Cursor` never fixes an epoch's version, so a version-1 `Cursor` before `enable_batched` does not block batching later.
   - The reply is a 48-byte header whose operation field is `Cursor`, with status 0 or an error status.
   - Refusals follow the existing SUR1 rules, which are deliberately strict:
     - while a tile transaction is staged, there is no reply, as for any other message;
     - in a version-2 epoch an error reply retires the epoch;
     - in a version-1 epoch it invalidates the retained base;
     - the client library closes its session on any error status.

     Requesting a refused role is therefore fatal to that app's surface. The client library refuses such requests locally, without sending (item 4).

3. **Immutable wire codes.** These numbers are fixed by this decision. They are not derived from documentation, the enum order or the inventory order. New roles get new numbers, and a number is never reused or renumbered.

   | Code | Role | Code | Role | Code | Role |
   |---|---|---|---|---|---|
   | 0 | default | 14 | busy | 28 | rotate |
   | 1 | text | 15 | background-progress | 29 | pen |
   | 2 | vertical-text | 16 | context-menu | 30 | eraser |
   | 3 | crosshair | 17 | help | 31 | eyedropper |
   | 4 | cell | 18 | link | 32 | autoscroll |
   | 5 | resize-ew | 19 | grab | 33 | autoscroll-e |
   | 6 | resize-ns | 20 | grabbing | 34 | autoscroll-se |
   | 7 | resize-nwse | 21 | drag-copy | 35 | autoscroll-s |
   | 8 | resize-nesw | 22 | drag-link | 36 | autoscroll-sw |
   | 9 | resize-column | 23 | drag-move | 37 | autoscroll-w |
   | 10 | resize-row | 24 | no-drop | 38 | autoscroll-nw |
   | 11 | move | 25 | drag-cancel | 39 | autoscroll-n |
   | 12 | all-scroll | 26 | zoom-in | 40 | autoscroll-ne |
   | 13 | not-allowed | 27 | zoom-out | 41 | hidden |

   `ui/graphics::cursor` maps codes to roles with an explicit table, never by enum order, and a host test pins every pair with literal numbers. Only the compositor maps; apps send the numeric code.

4. **Unknown and compositor-owned codes.**
   - An unknown code is stored as `default`, so a newer app degrades on an older compositor.
   - `busy` (14) and `background-progress` (15) are refused with `Access`. Only the compositor shows them, from what it observes about the app. The client library refuses both locally with `Configuration`.

5. **Compatibility and unsupported peers.**
   - Both sides opt in explicitly:
     - The receiver opts in with `Receiver::enable_cursor()`. Only the window-session compositor's receiver calls it. Any other receiver treats operation 7 as an unknown operation: it cannot decode it, sends no reply and changes no state.
     - The client opts in with `Session::enable_cursor()`, after authenticated `Info`, like `enable_retained` and `enable_batched`. Before that, `set_cursor` returns `Configuration` and sends nothing.
   - An app enables `Cursor` only when its launch profile names the window-session compositor. That uses the startup word the window-session profile already sets for retained backing. This is sound only because the compositor and its apps ship in one image.
   - Existing SUR1 clients never send operation 7 and see no change. `Info` and operations 1 to 6 are unchanged, byte for byte.
   - A client that enables `Cursor` against a receiver without it gets no reply before its deadline, and its session closes. That is the same fail-closed outcome as any other profile mismatch: no state is corrupted, and no other surface is affected.

6. **Cost and flooding.** The bound rests on the compositor, not on client behaviour. A raw client can pipeline several requests in one compositor pass.
   - **Client library:** it sends `Cursor` only when the role changes, and waits for the reply. The cached role resets with each new session and changes only after a positive reply.
   - **Storage:** the compositor stores one role per surface in that surface's receiver, with no allocation and no queue. The latest request wins.
   - **One decision per pass:** the compositor decides the drawn role once per loop pass, from scene state (item 7). It marks damage only when the drawn role changes, and then only the old and new cursor bounds.
   - **Ordering against other damage:** a return to the compositor's own role applies at once. A change to an app role waits until earlier damage has been painted, so alternating requests cannot starve the rest of the screen.
   - **Pointer movement:** movement damage uses the bounds of the role actually drawn, so a centred role leaves no trail.
   - **Repeats:** a repeated identical request changes nothing and redraws nothing.

7. **Which role is drawn (precedence).** The drawn role is a pure function of scene state, recomputed once per compositor pass, not a value from the last pointer event. So a keyboard-opened switcher, a lock or a focus change takes effect without a pointer move. The requesting surface's stored role is drawn only while all of these hold:
   - the surface is focused, visible and not retired, and its receiver is open;
   - the pointer is inside its body;
   - no cover, overlay, switcher or switcher capture, compositor drag, chrome gesture tail or pending close press is active.

   In every other case the compositor draws its own role, which is `default` everywhere today. Specifically:
   - **Covers:** lock screen, authentication, setup and every other trusted shell cover always get the compositor's role.
   - **Overlays and chrome:** the palette, window menu, keyboard move, notifications, switcher, title bars, the dock and frame corners always get the compositor's role.
   - **Compositor drag:** during a title-bar move, the compositor role.
   - **Pointer capture:** an app's press inside its body keeps its role only while the pointer is in the body. Capture ends on leaving the body, and the compositor role returns.
   - **Overlapping surfaces:** only the focused surface can be the recipient, so a background surface's role never shows.
   - **Focus transitions:** when focus moves, the old surface's role stops at once. The new surface's role applies only when it is the recipient.
   - **Drag-and-drop:** inter-app drag-and-drop does not exist yet. When it is built, the compositor chooses the drag roles (move, copy, link, no-drop) for the drag.

8. **`hidden` (code 41).** `hidden` is accepted on the wire but drawn as `default` until the slice 4 "keep pointer visible" accessibility setting exists. The two ship together. After that, `hidden` applies only under the recipient predicate of item 7 and never against that setting. Leaving the body, any overlay, cover, switcher, lock, focus change or capture end makes the pointer visible again. An app therefore cannot keep the user from recovering a visible pointer. The own-body bound is also the anti-spoofing argument: an app that hides the pointer can draw a pointer-like image only inside its own body, where it could draw anything anyway.

9. **Lifetime.**
   - The stored role lives in the surface's receiver.
   - It is reset to `default` when the receiver is retired: on process end, rejection, close or retirement.
   - A receiver that closes itself, for example on a version-2 error, reads as `default`.
   - A new process gets a new receiver and starts at `default`.
   - A role is never carried to another surface or process.

10. **Tests.** Implementation is accepted only with host tests for:
    - every wire-code pair, pinned with literal numbers, and unknown and out-of-range codes becoming `default`;
    - refusal of a foreign sender, a stale epoch, a replayed request, a retired receiver and a malformed message (non-zero `frame`, `tile` or `arg1`, or the wrong length), each leaving the stored role unchanged;
    - refusal of `busy` and `background-progress`, with a reply that decodes as a `Cursor` refusal, and the client refusing both locally;
    - `Cursor` during a staged tile;
    - `Cursor` never fixing the epoch version;
    - a receiver without the opt-in dropping operation 7 like an unknown operation;
    - the precedence rules of item 7 with a stationary pointer: leaving the body, the switcher opened by keyboard, an overlay, a lock and a focus change;
    - `hidden` drawn as `default` until slice 4;
    - reset on retirement, and a fresh receiver after a restart;
    - `Cursor` leaving frame completion and pending work unchanged;
    - no damage for a repeated identical request, movement damage using the drawn role's bounds, and unrelated damage draining within a bounded number of passes under an alternating flood;
    - the client library's change-only sending and its refusal to send before `enable_cursor()`.

    Native product-image evidence stays in the existing acceptance chain: QEMU screenshots of the product image in slice 6, under U02 and U04. Host tests alone are not product acceptance.

**Consequences:**

- Apps get the familiar text, link and drag cursors without a bitmap path or any new capability.
- An app can change the cursor only over its own body, while it is the pointer recipient. It cannot use the cursor to imitate system UI, because covers, overlays and chrome always use the compositor's role.
- Accessibility settings stay with the compositor and apply to every role, whoever chose it.
- The SUR1 operation set grows by one value. The protocol crate, the client library and the compositor change together.

**Alternatives considered:**

- *App-drawn cursors (bitmaps).* Rejected. They would bypass the hotspot, size and contrast rules, and an app could draw a cursor that imitates system UI.
- *Role per input region, declared in advance.* This avoids a message on every hover change. It needs a region list in the compositor, which means bounded memory and more parsing. It can replace this design later without changing the wire codes.
- *Fire-and-forget messages.* Rejected. Without a reply the client library has no back-pressure, and the compositor could not report a refused role.

**Rollback:** remove the `Cursor` operation and the per-surface role. The compositor returns to drawing `default`, and launch profiles stop enabling `Cursor`. No stored data depends on it.
