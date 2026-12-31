# ADR-SECRET-ENTRY-20261231 — One process asks for every secret

**Status:** Proposed, 31 December 2026, by the Builder role. Nothing here is built. It is required
before the first release that asks for real passwords, and before the PIN page of a security key
(#2406). The trial installation does not need it. Source:
[#1717](https://github.com/BaryonOS/BaryonOS/issues/1717#issuecomment-8252817291).

## Context

The desktop process draws everything, receives all input and holds the typed password. A fault in it
exposes the password. [PROFILES-AND-USERS](../implementation/PROFILES-AND-USERS.md) already asks for an
entry path that the desktop cannot reach. This record works that out; it gives no app or person a new
right.

**Decision:** A small process, ENTRY, is the only one that asks for a password, the PIN of a security
key, a recovery key or, later, an administrator password. It gives the secret once to the sign-in
service and erases it. The sign-in service handles the PIN protocol, so the process that talks to the
key never sees the PIN.

1. **One word in the kernel** says whether ENTRY or the desktop has the console. Only that process gets
   input and can put pixels on the screen.
2. **Direction.** The console starts at ENTRY. It goes to the desktop only in the kernel step that opens
   a session. It returns at every lock, at the end of a session and when the desktop process ends. The
   desktop can ask for a lock, never for the console or for a question by ENTRY.
3. **Each change,** in this order: stop the old owner, drop waiting input, discard its unfinished
   picture, blank the screen, tell the new owner that no key is down, start a new number for picture and
   input. A key that was down never types a character on the other side.
4. **What ENTRY reads.** Nothing from apps, documents or the network. From the settings only language,
   keyboard layout, theme, text size, contrast and motion, as checked fixed values. The on-screen keyboard
   of these pages is part of ENTRY. The input policy process applies the layout to a physical keyboard,
   ENTRY to the one on the screen.
5. **When ENTRY ends,** init starts it again with the limit of the automatic reset. Without ENTRY the
   screen stays blank and the machine restarts at that limit. The console never falls back to the
   desktop.
6. **Ctrl+Alt+Delete** is recognised by the input policy process; the kernel does the lock. That process
   takes only messages of a fixed size and never waits for the desktop. While ENTRY has the console the
   kernel lets nothing pass between it and the desktop process, in either direction.
7. **Picture memory.** Both owners use the one buffer for changed tiles in turn; the kernel wipes it at
   each change. There is no second full picture.
8. **Health check of an update.** "People can sign in" reads ENTRY, "the desktop was drawn" reads the
   desktop process, and ENTRY must still run at that moment. The number of the health list changes in
   the loader and the kernel together.
9. **Secrets during a session.** Changing a password, adding a security key and renewing a recovery key
   happen in ENTRY, after a lock or Ctrl+Alt+Delete. Settings explains this and has no button that opens
   the page, because an app can imitate such a page. After a cancel the person signs in again.
10. **Setup, recovery and installation.** Choosing the first password and showing and confirming the
    recovery key happen in ENTRY. The recovery environment uses the same process for the recovery key and a
    new password; it has no apps and no desktop session, so the console stays there. The installer asks for
    no secret and has no ENTRY.

## Order

Four steps, one pull request each: split the entry pages into a library, after the work under way in
`shell.rs` and by agreement with its builder; the switch in the kernel, with an independent security
reading before it lands; ENTRY as a process; the native proof.

## Required tests

- A pattern typed as password, PIN and recovery key is not found in the memory of the desktop process,
  nor in that of the input policy process after the lock ends. The same search finds it in the present
  code.
- Keys and buttons held during a change in both directions; the desktop drawing at the moment of the
  lock; the desktop or ENTRY ending at each step of a change.
- The search also covers the first password and the recovery key at setup, and text typed on the on-screen
  keyboard.
- The desktop asks for input, for the display and for a message to the input policy process while ENTRY
  has the console: all refused.

## Limits

The kernel, the input processes and the sign-in service still see or handle the secret. An app can still
imitate the page; only Ctrl+Alt+Delete proves the real one. A device without a keyboard needs its own key
for this; that is open.

**Rollback:** Revert the steps in reverse order. No stored data changes form. The number of the health
list then changes back in the loader and the kernel together.

## Amendment, 31 December 2026: ENTRY is not a small process

ENTRY draws the pages of the desktop program, built a second time as a program of its own. A second,
smaller set of pages would give two looks, two sets of texts and two implementations of large text,
contrast and the on-screen keyboard. What stays small is what ENTRY can read: the build refuses the
program when it has symbols of the modules for the messages of apps, their documents or the clipboard.
That check does not see code that was inlined whole; the rights of the process stay the boundary.
