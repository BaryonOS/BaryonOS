# Architecture Overview

The [repository introduction](https://github.com/BaryonOS/BaryonOS/blob/main/README.md) describes this simplified execution path:

```text
UEFI / OVMF → project loader → boot handoff → kernel
                                              ↓
                                   isolated processes / services
                                              ↓
                                         SDK / apps
```

The loader prepares the handoff to the kernel; the kernel manages privileged resources and process boundaries. Services perform bounded jobs, while apps use defined interfaces. This drawing is a reading aid, not a full dependency graph or a claim that every planned service is integrated.

The authoritative details are the [architecture](https://github.com/BaryonOS/BaryonOS/blob/main/docs/ARCHITECTURE.md), [boot contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BOOT-AND-TOOLCHAIN.md), [kernel and security contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md) and [SDK runtime guide](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/runtime/README.md). Read them with [current implementation status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md): a dated design document alone is not implementation evidence.

## From a key press to a visible change

In a desktop session, the input path delivers an event, the focused client handles the editing operation and the compositor presents the updated surface. Saving the result requires a separate document operation. A client that can display pixels does not automatically have the authority to change a stored document.

| Boundary | What crosses it | Further reading |
|---|---|---|
| Firmware to loader and kernel | Boot information and the initial machine state | [Boot contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/BOOT-AND-TOOLCHAIN.md) |
| Kernel to processes | Address spaces, scheduling and bounded requests through handles | [Kernel contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md) and [process management](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/K05-ACCEPTANCE.md) |
| Between processor cores | Scheduling decisions and synchronisation when processes run concurrently | [SMP steps](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/k06-steps/README.md) and [K06 evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/K06-ACCEPTANCE.md) |
| Client to compositor | Surface contents, geometry and input ownership | [Surface protocol](https://github.com/BaryonOS/BaryonOS/blob/main/ui/surface-protocol/README.md) and [native session](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/mature-session-20261102/U01-ACCEPTANCE.md) |
| Editor to storage | An authorised operation on a named revision | [Document session](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/document-session/README.md) and [storage recovery](https://github.com/BaryonOS/BaryonOS/wiki/Storage-and-recovery) |

Resource pressure and a stopped service exercise failure paths that a successful frame cannot cover. See [resource management evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/K07-ACCEPTANCE.md), [IPC waiting](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/NATIVE-IPC-WAIT.md) and the [combined services specification](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-SYSTEM-INTEGRATION.md).

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Canonical project status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)
