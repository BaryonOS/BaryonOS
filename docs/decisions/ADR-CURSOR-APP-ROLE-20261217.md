# ADR-CURSOR-APP-ROLE-20261217 — Apps request a cursor role for their own surface

**Status:** proposed. It is slice 3 of the Orbital v2 cursor system (#1286) and follows item 4 of [ADR-CURSOR-ROLES-20261217](ADR-CURSOR-ROLES-20261217.md), which requires a separate decision before any app may influence the cursor. It widens an app-to-compositor interface. Implementation therefore waits for the project owner's acceptance and an independent review. It serves the existing criteria U02 and U04 and adds no criterion.

**Context:**

- Slices 1 and 2 built 42 cursor roles in `ui/graphics::cursor`. Every native renderer still draws `default`, because nothing chooses another role.
- Familiar desktops show the I-beam over text, the hand over links, and so on (ADR-058). Only the app knows where its text and links are.
- Apps reach the window-session compositor only through SUR1 (`ui/surface-protocol`). The compositor binds each `Receiver` to one peer, the sender PID from kernel IPC metadata, and rejects messages from any other sender.
- The compositor alone knows the stacking order, its own chrome (title bars, palette, menus, switcher, notifications, the lock and authentication surfaces) and which surface lies under the pointer.

**Decision:**

1. **One stored value, no images.** SUR1 gains one operation, `Cursor`, whose only argument is a role code. The compositor keeps one role per surface, overwritten by each request: there is no queue, no allocation and no app-supplied bitmap or hotspot.
2. **Stable wire codes.** Role codes are assigned once, in the order of the inventory in `docs/design/CURSOR-SYSTEM.md`. New roles are appended, and a code is never reused. A code the compositor does not know is stored as `default`, so an older compositor degrades instead of failing.
3. **Sender binding.** The request is accepted only through the existing `Receiver` checks: the IPC sender must be the receiver's bound peer, and the message must pass the same tag, length and epoch validation as every other SUR1 operation. The message carries no surface or process identifier, so an app cannot name another surface.
4. **Where a role applies.** The compositor draws a surface's stored role only while all of the following hold:
   - the pointer is over that surface's body;
   - no compositor surface covers the pointer: chrome, overlays and the lock and authentication surfaces always get the compositor's own role;
   - no compositor-owned state applies (see item 5).

   Otherwise it draws its own role, which is `default` everywhere today. A background surface's role therefore never shows over another surface or over chrome. This follows the hover behaviour of Windows, macOS and common Linux desktops, where the window under the pointer sets the cursor whether or not it has focus.
5. **Compositor-owned roles.**
   - An app request for `busy` or `background-progress` is rejected with `Access` and leaves the stored role unchanged. Only the compositor shows these, from what it observes about the app, such as missed frame deadlines.
   - `hidden` is accepted, but applies only while the requesting surface has focus and the pointer is over its body. It never hides the pointer over chrome, overlays or another surface.
6. **Lifetime.** The stored role is reset to `default` when the surface closes, its receiver is retired, or the app restarts. A role is never carried to a new surface or process.
7. **Negative tests are part of the decision.** Implementation is accepted only with host tests that show:
   - unknown and out-of-range codes become `default`;
   - a request from a sender other than the bound peer is rejected and changes nothing;
   - `busy` and `background-progress` requests are rejected;
   - `hidden` from an unfocused surface never hides the pointer;
   - a background surface's role never appears over another surface or over chrome;
   - a closed or retired surface's role is gone.

   Native evidence follows as QEMU screenshots of the product image in slice 6.

**Consequences:**

- Apps get the familiar text, link and drag cursors without a bitmap path or any new capability.
- The cost is one small fixed-size message and one byte of state per surface.
- An app can change the cursor only over its own body. It cannot use the cursor to imitate system UI, because chrome and trusted surfaces always use the compositor's role.
- The SUR1 operation set grows by one value, so the protocol version and the client and receiver tests change together.

**Alternatives considered:**

- *App-drawn cursors (bitmaps).* Rejected: they would bypass the hotspot, size and contrast rules, and an app could draw a cursor that imitates system UI.
- *Role per input region, declared in advance.* This avoids a message on every hover change, but it needs a region list in the compositor, which costs bounded memory and more parsing. It can replace this design later without changing the role vocabulary.
- *Focused surface only.* Rejected: it breaks the convention that the window under the pointer sets the cursor.

**Rollback:** remove the `Cursor` operation and the per-surface role. The compositor returns to drawing `default`, and apps that still send the operation get `Malformed`. No stored data depends on it.
