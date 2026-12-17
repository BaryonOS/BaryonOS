# ADR-CURSOR-APP-ROLE-20261217 — Apps request a cursor role for their own surface

**Status:** accepted with amendments by the project owner on 17 December 2026 (PR #1296). This text includes the nine amendments. It is slice 3 of the Orbital v2 cursor system (#1286) and follows item 4 of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md). Implementation may proceed after an independent review of this text. A new owner decision is needed only if the implementation widens the trust boundary described here. It serves the existing criteria U02 and U04 and adds no criterion.

**Context:**

- Slices 1 and 2 built 42 cursor roles in `ui/graphics::cursor`. Every native renderer still draws `default`, because nothing chooses another role.
- Familiar desktops show the I-beam over text, the hand over links, and so on (ADR-058). Only the app knows where its text and links are.
- Apps reach the window-session compositor only through SUR1 (`ui/surface-protocol`). The compositor binds each `Receiver` to one peer, the sender PID from kernel IPC metadata. It rejects messages from any other sender, from a stale epoch, out of request order, or after the receiver is retired.
- The compositor alone decides who gets pointer input. Pointer movement goes to a surface only while all of these hold:
  - the surface is focused, visible and not retired;
  - the pointer is inside its body;
  - no cover, overlay, switcher, compositor drag or pending chrome press is active.

  App pointer capture ends when the pointer leaves the body.

**Decision:**

1. **Compositor authority.** The compositor renders every cursor. It decides which role is drawn and owns size, contrast, colour, handedness, reduced motion and display scaling. An app supplies a role code and nothing else: no bitmap, no hotspot, no size and no capability.

2. **The operation.** SUR1 gains operation 7, `Cursor`:
   - The message is header only (48 bytes), with `frame = 0`, `tile = 0`, `arg0 =` the role code and `arg1 = 0`.
   - It follows the same receiver checks as every other operation: bound sender, open receiver, current epoch and a strictly increasing request number.
   - It is valid in a version-1 or a version-2 epoch.
   - It is refused with `Busy` while a tile transaction is staged or a batch is open, as `Info` is.
   - The reply is a 48-byte header with status 0, or an error status.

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

   `ui/graphics::cursor` maps the codes with an explicit match in both directions, and a host test pins every pair.

4. **Unknown and compositor-owned codes.**
   - An unknown code is stored as `default`, so a newer app degrades on an older compositor.
   - `busy` (14) and `background-progress` (15) are refused with `Access`, and the stored role is left unchanged. Only the compositor shows them, from what it observes about the app.

5. **Compatibility and unsupported peers.**
   - `Cursor` is an explicit peer-profile opt-in, like `enable_retained` and `enable_batched`. The client library sends it only after `Session::enable_cursor()`. Before that, the cursor call returns `Configuration` and sends nothing.
   - An app enables it only when its launch profile names a compositor that supports it. Today that is the window-session compositor, identified by the existing startup word the window-session profile already sets for retained backing.
   - Existing SUR1 clients never send operation 7 and see no change. `Info` and its reply are unchanged, byte for byte.
   - A receiver without `Cursor` cannot decode operation 7. It counts the message as rejected, sends no reply and changes nothing else. A client that enabled `Cursor` against such a peer anyway gets no reply before its deadline, and its session closes. That is the same fail-closed outcome as any other profile mismatch: no state is corrupted, and no other surface is affected.

6. **Cost and flooding.**
   - The client library sends `Cursor` only when the role changes, and waits for the reply before sending another. This is the same one-outstanding-request rule as tile transactions, so a client cannot queue requests.
   - The compositor stores one role per surface, a fixed array with no allocation and no queue.
   - The compositor recomputes the drawn role after each event. It marks pointer damage only when the drawn role changes, and then only the old and new cursor bounds, each at most 200 × 200 pixels.
   - A repeated identical request changes nothing and redraws nothing.
   - A flood of alternating roles costs at most one cursor-sized redraw per request. Requests are already rate-bound by request–reply, and the cost is below what the same app can cause with its own tiles.

7. **Which role is drawn (precedence).** The compositor draws the requesting surface's stored role only while that surface is the pointer recipient, by exactly the predicate in the context above. In every other case it draws its own role, which is `default` everywhere today. Specifically:
   - **Covers:** lock screen, authentication, setup and every other trusted shell cover always get the compositor's role.
   - **Overlays and chrome:** the palette, window menu, keyboard move, notifications, switcher, title bars, the dock and frame corners always get the compositor's role.
   - **Compositor drag:** during a title-bar move, the compositor role.
   - **Pointer capture:** an app's press inside its body keeps its role only while the pointer is in the body. Capture ends on leaving the body, and the compositor role returns.
   - **Overlapping surfaces:** only the focused surface can be the recipient, so a background surface's role never shows.
   - **Focus transitions:** when focus moves, the old surface's role stops at once. The new surface's role applies only when it is the recipient.
   - **Drag-and-drop:** inter-app drag-and-drop does not exist yet. When it is built, the compositor chooses the drag roles (move, copy, link, no-drop) for the drag.

8. **`hidden` (code 41).** `hidden` applies only under the recipient predicate of item 7. Leaving the body, any overlay, cover, switcher, lock, focus change or capture end makes the pointer visible again. An app therefore cannot keep the user from recovering a visible pointer. When the slice 4 accessibility settings exist, a "keep pointer visible" setting overrides `hidden`.

9. **Lifetime.**
   - The stored role lives with the surface's receiver. It is reset to `default` when the receiver is retired: on process end, rejection, close or retirement.
   - A new process gets a new receiver and starts at `default`.
   - A role is never carried to another surface or process.

10. **Tests.** Implementation is accepted only with host tests for:
    - every wire-code pair, and unknown and out-of-range codes becoming `default`;
    - refusal of a foreign sender, a stale epoch, a replayed request, a retired receiver and a malformed message (non-zero `frame`, `tile` or `arg1`, or the wrong length), each leaving the stored role unchanged;
    - refusal of `busy` and `background-progress`;
    - `Cursor` during a staged tile and during an open batch;
    - the precedence rules of item 7, and `hidden` under each case of item 8;
    - reset on retirement;
    - no damage for a repeated identical request, and bounded damage under an alternating flood;
    - the client library's change-only sending, its refusal to send before `enable_cursor()`, and a receiver without `Cursor` dropping operation 7 without a reply or any other state change.

    Native product-image evidence stays in the existing acceptance chain: QEMU screenshots of the product image in slice 6, under U02 and U04. Host tests alone are not product acceptance.

**Consequences:**

- Apps get the familiar text, link and drag cursors without a bitmap path or any new capability.
- An app can change the cursor only over its own body, while it is the pointer recipient. It cannot use the cursor to imitate system UI, because covers, overlays and chrome always use the compositor's role.
- Accessibility settings stay with the compositor and apply to every role, whoever chose it.
- The SUR1 operation set grows by one value. The protocol crate, the client library and the compositor change together.

**Alternatives considered:**

- *App-drawn cursors (bitmaps).* Rejected. They would bypass the hotspot, size and contrast rules, and an app could draw a cursor that imitates system UI.
- *Role per input region, declared in advance.* This avoids a message on every hover change. It needs a region list in the compositor, which means bounded memory and more parsing. It can replace this design later without changing the wire codes.
- *Fire-and-forget messages.* Rejected. Without a reply there is no back-pressure, and the compositor could not report a refused role.

**Rollback:** remove the `Cursor` operation and the per-surface role. The compositor returns to drawing `default`, and launch profiles stop enabling `Cursor`. No stored data depends on it.
