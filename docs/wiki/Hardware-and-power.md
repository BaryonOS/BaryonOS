# Hardware, drivers and power

The [hardware targets](https://github.com/BaryonOS/BaryonOS/blob/main/docs/drivers/HARDWARE-TARGETS.md) and [driver architecture](https://github.com/BaryonOS/BaryonOS/blob/main/docs/drivers/DRIVER-ARCHITECTURE.md) distinguish the guest device model from a particular physical computer. A successful virtual block transfer answers a narrower question than whether a laptop can sleep, wake and continue a transfer.

## Follow one input event

A key press needs a device path, an input service and a session that knows which surface has focus. Compare the [USB controller and DMA design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-XHCI-DMA.md), [USB HID path](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-USB-HID.md), [input service](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-INPUT-SERVICE.md), [compositor](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-COMPOSITOR.md) and [window session](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-WINDOW-SESSION.md). A screenshot can demonstrate a rendered state. Testing keyboard delivery also requires an event that changes the intended window and leaves the other one untouched.

| Area | Check after an interruption | Source |
|---|---|---|
| Block device | Does a reset leave the service able to distinguish success from an uncertain write? | [Device evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/m5/ACCEPTANCE.md) |
| Display | Does the mode change preserve a usable surface, focus and readable controls? | [Modesetting](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-DISPI-MODESET.md) and [graphics](https://github.com/BaryonOS/BaryonOS/blob/main/ui/graphics/README.md) |
| Audio | Does the event reach the correct output and respect silent operation? | [Audio broker](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/AUDIO-BROKER-WIRE.md) and [sound integration](https://github.com/BaryonOS/BaryonOS/blob/main/ui/sounds/1.3.0/docs/NATIVE.md) |
| Network | What happens when a link drops during a transfer? | [Network integration](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-NET-INTEGRATION.md) |
| Storage after wake | Is the intended volume mounted and its binding valid? | [Remount requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VOLUME-POST-WAKE-REMOUNT.md) |

## Which computer is supported?

A support statement needs the exact model, relevant configuration, OS build, tested functions and visible limits. Shutdown, sleep and successful resumption require separate observations. The [physical test package](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PHYSICAL-TEST-PACKAGE.md) is a protocol collection. Use the [hardware support task](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-ACCEPTANCE-20261220.md), [device knowledge base](https://github.com/BaryonOS/BaryonOS/blob/main/docs/driver-knowledge/README.md) and [current evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROGRESS.md) before drawing conclusions about an actual device. The [VM profile](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VM-HARDWARE-AND-PERFORMANCE.md) defines a different measurement environment.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
