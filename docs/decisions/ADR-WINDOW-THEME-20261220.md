# ADR-WINDOW-THEME-20261220 — Bind app colours to confirmed window appearance

**Status:** Proposed for independent review with the native Horizon 1.2 implementation.

**Decision:** Files and Calculator use the compositor's confirmed, displayed theme. They have no Settings endpoint. A system contrast transition supersedes local contrast, while a base colour change preserves it. Keep the high-contrast palette and its input paths.

Use the existing bounded INP1 v1 application exchange. The paired WindowSession clients select PeekTheme (50) on their first PEEK and after presentation replacement. The compositor pins that opcode or legacy Peek (48) to the queue. Both require zero arguments. The ordinary input service rejects opcode 50, including on its error reply path. Only a matching PeekTheme appearance response (kind 5) may set byte 42 to 1 for Light, only with byte 41 equal to 0. Dark and high contrast leave byte 42 clear. All other event layouts, reply correlation, expiry, sender checks, clipboard authority and ACK (49) are unchanged.

Each confirmed change wakes the opted-in client through its existing queue. Before first PEEK a base change updates the initial pending appearance. On cancellation retain the last two distinct contrast groups with their latest base colour. Rebuild delayed offers from the queue. Apply presentation only after the matching ACK. No new capability, polling loop, application write path or persistent record is introduced.

Review the standalone rejection, legacy frames, stale ACK, delayed delivery, overflow and local contrast tests. Verify the ordinary package after restart with both app contents visible. Host tests alone cannot establish native fidelity.

**Rollback:** Revert both paired app opt-ins and the compositor extension together, restoring contrast-only delivery. Stored settings remain readable.
