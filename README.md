# Baryon OS

**Baryon OS is an experimental, independent operating system with its own x86_64 kernel in Rust, and capability-based isolation. It is designed so that people can work normally, see where their data goes, and decide what each app may do.**

> [!WARNING]
> Baryon OS is research and development software. There is no supported production release yet, and the system is not suitable for daily use or sensitive production data.

## Project overview

Baryon OS does not use the Linux, BSD, XNU, Windows, or Android kernel as its foundation. The native chain runs from UEFI/OVMF through a custom Rust loader into a `no_std` kernel, isolated user processes, system services, drivers, an SDK, and native applications.

The technical architecture and product experience are developed in parallel. Familiar desktop conventions remain the default for ordinary interaction, and files stay in a familiar place called **Files**. An application is meant to receive only the access it needs. The [shared future vision](docs/design/FUTURE-VISION-2026-2051.md) guides the design: first see what will change, then keep the parts of one activity together, and let the user decide when help appears.

Some code and older documents still use the internal name “Materiaal” for the data and permission model behind Files. It is not a product name.

## Core principles

- **Independent kernel and system services.** The kernel, process boundaries, and native services are developed within the project.
- **Explicit authority.** Processes receive bounded capabilities instead of implicit broad access.
- **Isolation and recovery.** A failure in one application or service should not automatically take down the entire session or unrelated processes.
- **User control over data.** Local storage and explicitly connected, client-side encrypted external storage define the intended trust boundary.
- **Evidence-based claims.** Host tests, QEMU evidence, and physical-hardware tests are reported separately; a prototype is not treated as product acceptance.
- **European orientation.** Autonomy, privacy, and user control are design goals without sacrificing normal connected functionality or product quality.

## Architecture

```text
UEFI / OVMF
    ↓
custom Rust loader
    ↓
no_std Rust kernel
    ↓
processes + capabilities + IPC
    ↓
userspace services + drivers
    ↓
SDK + native applications + desktop
```

| Area | Location |
|---|---|
| Loader | `boot/` |
| Kernel | `kernel/` and `crates/kernel-core/` |
| Capability and IPC logic | `crates/capability-core/` |
| Drivers | `drivers/` |
| System services | `services/` |
| SDK and example applications | `sdk/` |
| User processes | `userspace/` |
| Native UI and product prototype | `ui/` |
| Tests and development tooling | `tests/` and `tools/` |

Further reading: [architecture](docs/ARCHITECTURE.md) · [kernel and security contract](docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md) · [product ambition](docs/DESIGN-AMBITION.md).

## Current status

The codebase already contains an independent boot chain, process and capability infrastructure, userspace services, storage and recovery tracks, driver work, an SDK, and native UI/session components. Not every component is fully integrated or suitable for physical hardware yet. Formal acceptance status is determined only by the fixed progress criteria.

<!-- OS-PROGRESS:BEGIN -->
<a id="voortgang-naar-een-volwaardig-zelfstandig-os"></a>
## Progress toward a complete independent OS

![Baryon OS: 49% of the fixed product roadmap](docs/assets/progress.svg)

**49/100 weighted acceptance points.** This is a planning metric for demonstrably accepted functionality, not a time estimate, security guarantee, or claim of parity with existing operating systems.

| View | Recorded result |
|---|---|
| Formal acceptance, whole roadmap | **49/100 weighted points** |
| Implementation, 30 reassessed criteria | **22 implemented**, 73 partial, 17 missing, 1 unknown scoped requirements |
| Verification, same inventory | **66 requirements with native QEMU evidence**; 27 with host-test evidence; 1 with target-build evidence; 0 with physical-hardware evidence; 0 with human-evaluation evidence |

Implementation and verification are a descriptive snapshot from **2026-12-17**, source [`57786a0`](https://github.com/BaryonOS/BaryonOS/tree/57786a020a8208a7a7344a229ee56e14d4a8547c). Requirements differ in size, and evidence levels can overlap. These counts are not percentages of OS completion or proof that a whole criterion is accepted.

[Implementation, verification and remaining gaps](docs/PROGRESS.md#implementation-and-verification-snapshot) · [Acceptance criteria](docs/PROGRESS.md#fixed-criteria-register) · [Current project status](docs/PROJECT-STATE.md)
<!-- OS-PROGRESS:END -->

## Build and test

The current development route is documented in [DEVELOPMENT.md](docs/DEVELOPMENT.md). The minimal QEMU path is:

```sh
python tools/preflight.py --strict
python tools/build.py
python tools/run.py --smoke
```

A successful build is not a full acceptance test. See [TEST-STRATEGY.md](docs/TEST-STRATEGY.md) and [docs/verification/](docs/verification/) for test strategy and evidence levels.

## Roadmap and work

The long-term route progresses from independent boot and isolation to storage, native product integration, network security, physical reference hardware, and an experimental community release.

- [Roadmap and technical milestones](docs/ROADMAP.md)
- [Current criteria and score](docs/PROGRESS.md)
- [Current execution status](docs/PROJECT-STATE.md)
- [Issues](https://github.com/BaryonOS/BaryonOS/issues)
- [Discussions](https://github.com/BaryonOS/BaryonOS/discussions)
- [GitHub Wiki](https://github.com/BaryonOS/BaryonOS/wiki)
- [English Wiki source and publication guide](docs/WIKI.md)

Historical development checkpoints are stored under [docs/history/](docs/history/) rather than in this README. The former Dutch README is preserved as a dated [9 November 2026 snapshot](docs/history/README-2026-11-09.nl.md); it is not the current implementation specification.

## Contributing

Contributions are welcome within the existing architecture and security boundaries. Read [CONTRIBUTING.md](CONTRIBUTING.md), the relevant `AGENTS.md` files, and the applicable contract specifications before changing a subsystem.

Pull requests are checked by CI and automated review. A successful automated review does not replace a required native test or independent human security audit.

## Security

Do **not** disclose exploitable vulnerability details in a public issue. See [SECURITY.md](SECURITY.md) for the current reporting policy and [SECURITY-AND-QUANTUM.md](docs/SECURITY-AND-QUANTUM.md) for the technical security model.

## License

Baryon OS is proprietary, source-available software; see [LICENSE](LICENSE) and [LICENSING.md](LICENSING.md). Versions of the project-owned files listed in [MPL-2.0-FILES.txt](MPL-2.0-FILES.txt) that were published under the **Mozilla Public License 2.0** before the transition described in LICENSING.md remain available under that licence. Third-party code, fonts, and other components retain their own terms; see [THIRD-PARTY.md](THIRD-PARTY.md).

The **Baryon OS** name, project identity, and any trademark rights are not granted by the software license.

<a id="waarom-de-naam-baryon-os"></a>
## Why “Baryon”?

The name refers to baryons as composite particles and uses that composition as a metaphor for a system in which a small kernel, separate services, and a distinct user environment form one coherent whole. The metaphor is not a technical claim of safety or stability.
