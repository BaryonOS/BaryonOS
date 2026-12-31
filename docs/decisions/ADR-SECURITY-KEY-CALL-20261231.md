# ADR-SECURITY-KEY-CALL-20261231 — One process talks to a security key

**Status:** Accepted as a design by the Builder role on 31 December 2026. Built behind the kernel feature
`security-key`, which only the TEST profile `test-security-key` sets. No product, installer or trial image contains
it. Tested with a simulated key in QEMU; no physical key was used.

## Context

People should be able to open a computer with a security key and its PIN (issue #2406). A key is a USB device that
anybody can build, so what it says must not reach the desktop or the sign-in page unread, and the kernel
reads no more of it than the descriptors that every USB device has.

**Decision:**

1. **The kernel moves packets and does not read them.** Call `0x96` has four operations: open, send, receive and
   close, with packets of 64 bytes. Only the process that the kernel started as the key service has the call, for one
   key at a time. The key service has no storage and no network. Sign-in checks the name, the touch, the PIN and the
   signature itself.
2. **What counts as a key is narrow.** One HID interface with one interrupt endpoint each way, of 64 bytes, and a
   report descriptor that starts with the seven fixed bytes of the standard. Everything else is no key. A keyboard or
   mouse in such a device then works as before. The mouse of a real key does not work: the key takes its place. The
   driver knows two keys at the same time; a third is no key.
3. **A key gets no new memory and no new time.** It uses free room in the two pages of its device. The driver takes
   at most one packet each way between two ticks, so a key cannot slow the keyboard down.
4. **A key is not input.** A computer with only a key has no input device. A keyboard record from a device
   with the form of a key carries a mark, so that sign-in can tell it from another keyboard. The mark does not wait
   for the report descriptor, so a third key and a key that failed have it too, and so has a keyboard with such an
   interface of its own.
5. **An error ends the whole device,** and the process hears that the key left. A number of a key never returns.

## Consequences

- The standard gives sign-in no proof of who answers first, so the key service stays trusted with the exchange of the
  PIN. That is why it is a process of its own, with one small program that ends after each key. It cannot forge the
  signature of a registered key.
- Sign-in will ignore marked presses only while it waits for a touch. The cost: a keyboard with such an interface is
  ignored then too, although it is no security key. Escape still cancels, and the password can be chosen with the
  mouse or after Escape. Outside that moment every keyboard works.
- One key for each process is a rule of that program. The kernel limits it to one key at a time.
- A device that looks like a key and is none has used two of its three starts. One more fault in the last start
  refuses it until it is plugged in again.
- When the process ends, a waiting packet is erased. A packet already under way can reach the next process. That is
  acceptable while the only possible next process is the same program, which starts each time with a new random
  number and drops all else. Before another program gets the call, the endpoints must be stopped first.
- Before a product uses it: a full renewal of the secrets after a lost key, at least two keys for each person, and
  the mark of item 4 in the input service, for the sign-in page only.
- A key that answers in another legal form is refused. Physical keys must show whether that happens.

**Rollback:** remove the feature. No stored format and no product depends on it.
