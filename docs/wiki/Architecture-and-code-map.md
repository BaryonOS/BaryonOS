# Architecture and code map

[Back to the home page](https://github.com/BaryonOS/BaryonOS/wiki)

**Historical source baseline:** [`6e429de98b5c`](https://github.com/BaryonOS/BaryonOS/commit/6e429de98b5c692ccceaa12973818eecb1622062), checked on 8 November 2026 and translated on 9 November 2026. The code map and component limits below describe that source, not current acceptance. Consult the [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md), [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json) and [implementation contracts](https://github.com/BaryonOS/BaryonOS/tree/main/docs/implementation) before using this map for new work.

Baryon OS uses its own Rust kernel, its own UEFI loader and separate system services. The initial execution target is x86_64 in QEMU. The project assignment requires an independent implementation; Rust/LLVM, firmware, emulation and reviewed libraries are development resources. See the [project instructions](https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md).

## Follow the current implementation

Start with the [architecture overview](https://github.com/BaryonOS/BaryonOS/wiki/Architecture-Overview) and the [current source map](https://github.com/BaryonOS/BaryonOS/wiki/Repository-Guide). For a desktop task, follow [session start](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/NATIVE-DESKTOP-INIT.md), [input](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-INPUT.md), [the compositor](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-COMPOSITOR.md) and [the clipboard](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-CLIPBOARD.md) through to the [SDK](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/README.md). Use the [networking guide](https://github.com/BaryonOS/BaryonOS/wiki/Networking-and-privacy) for the distinction between an early synthetic peer, configured network access and authenticated transport. A service directory or historical limit alone cannot establish what an ordinary product build includes.

## Layers and permissions

The loader transfers validated boot information to the kernel. The kernel manages the privilege boundary, memory and processes. A **capability** is a bounded permission for a particular object; **IPC** is communication between processes using messages. The capability engine processes permissions and messages without reading user pointers itself. The [syscall boundary](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/kernel/src/m2/m3/m4.rs) separately validates and copies user data.

Services receive task-specific permissions. Networking has its own service path; the window system uses separate input and display permissions. Apps therefore do not automatically receive access to the network card, framebuffer, disk or keys. This describes the selected boundaries and existing building blocks; complete product enforcement must be demonstrated for each acceptance criterion.

Materiaal is the data and permissions model. Under the current assignment, the shell follows familiar desktop conventions, including windows, a taskbar and search. Older proposals requiring an entirely unfamiliar desktop are not the current product direction.

## Source code map

The table below preserves the November snapshot.

| Component | Source entry point | Responsibility |
|---|---|---|
| UEFI loader | [`boot/loader/src/main.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/boot/loader/src/main.rs) | Firmware handoff and controlled kernel startup. |
| Kernel | [`kernel/src/main.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/kernel/src/main.rs) | Bare-metal startup and selection of native execution profiles. |
| Permissions and IPC | [`crates/capability-core/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/crates/capability-core/src/lib.rs) | Process-scoped permissions, delegation, revocation and bounded messages. |
| Document storage | [`services/volume/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/services/volume/src/lib.rs) | Copy-on-write volume, domains, revisions, collections and recoverable history. |
| Key service | [`services/keyring/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/services/keyring/src/lib.rs) | Entropy checks, key derivation and encryption using pinned libraries. |
| Networking | [`services/network-service/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/services/network-service/src/lib.rs) · [`services/net-stack/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/services/net-stack/src/lib.rs) | Bounded userspace service and Ethernet/IPv4/TCP building block. |
| Native Materiaal | [`ui/native/README.md`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/ui/native/README.md) | Document interaction, original renderer and local accessibility semantics. |
| Window session | [`sdk/examples/window-session/src/main.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/sdk/examples/window-session/src/main.rs) | Composition, surfaces, input, clipboard and waiting when there is no work. |
| App building blocks | [`sdk/README.md`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/sdk/README.md) | Runtime wrappers, typed handles, clients and document interfaces. |
| NAS research | [`services/nas/README.md`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/services/nas/README.md) | Node host probes and Rust building blocks for further native integration. |
| Quantum execution | [`experiments/quantum/native/src/lib.rs`](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/experiments/quantum/native/src/lib.rs) | Bounded local qsim adapter, separate from the broader host probe. |

## Important implementation limits

The following observations apply to the pinned historical revision only.

The document volume uses FNV checksums to recognise accidental corruption and interrupted writes. This provides no encryption, authenticity or rollback protection. The presence of a key service does not automatically close the separate criterion for authenticated personal storage.

Native network acceptance uses a synthetic Ethernet peer. The NAS directory also contains a separate host probe with hybrid TLS. Together, these paths do not yet constitute a fully integrated NAS or internet service suitable for daily use.

The historical L02 evidence records native execution of local quantum software simulation. The native adapter limits a task to six qubits, 64 gates and 4,096 shots. This is not a physical quantum processor or measured quantum acceleration. See [L02 acceptance](https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/docs/verification/L02-ACCEPTANCE.md).

## Source verification and maintenance

During the original review, the hosted Graphify index pointed to the same commit as `main`. Graphify was used to locate definitions and file relationships; relevant files were then read through GitHub. Some relationships are missing or semantically inferred. The graph is neither runtime evidence nor a complete dependency analysis.

The [architecture overview](https://github.com/BaryonOS/BaryonOS/blob/main/docs/ARCHITECTURE.md) also preserves historical proposals. Read implementation contracts alongside current code, the [criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json) and the associated version-specific test evidence. When the source baseline changes, these links and the described limits must be checked again.
