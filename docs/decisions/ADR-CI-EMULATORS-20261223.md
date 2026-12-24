# ADR-CI-EMULATORS-20261223 — CI uses the newest stable QEMU and TPM emulator, built from source

**Status:** decided by the project owner on 23 December 2026: every tool, QEMU by name, is used in
its newest stable version by default ([#494](https://github.com/BaryonOS/BaryonOS/issues/494)). This
record adds the build; the gates on Ubuntu 24.04 changed over together in #1745.
It extends ADR-CI-QEMU-BUNDLE-20261111. The packages of that bundle remain as the way back.

## Context

The hosted machines have Ubuntu 24.04, which stays at QEMU 8.2.2, swtpm 0.7.3 and libtpms 0.9.3 with
security repairs. The newest stable releases are QEMU 11.2.0, swtpm 0.10.2 and libtpms 0.10.3. No
Ubuntu package of them exists for these machines, so they are built from the upstream sources.

**Decision:** gates move to the newest stable emulators, built once on `main` from pinned sources.

- `tools/ci/emulators/<name>.env` holds the versions and the SHA-256 of each source archive;
  `tools/ci/build_emulators.sh` builds them. A different archive stops the build.
- `emulators.yml` builds on `main` only and keeps the result in the Actions cache. Its key contains
  the hash of the build script and of the pin file. Pull requests and merge rounds can read the
  cache of `main`; the reverse is not possible, so a pull request cannot supply the emulator of
  another change. A run every six hours repairs an eviction.
- The input `emulators` of `setup-qemu` names the pin file; its default is the newest one. Without a cached build the job builds
  the same sources itself and says so in a warning: slower, never another version.
- The binaries are not published as a release or package. A published copy would need the licence
  texts and the complete sources beside it.
- A new version is a new file, built on `main` first and used by the gates after that.

## Evidence

The two rounds below ran twelve jobs with the new emulators and the machine type `pc-q35-8.2`:
[51339377191](https://github.com/BaryonOS/BaryonOS/actions/runs/51339377191) and
[51344577188](https://github.com/BaryonOS/BaryonOS/actions/runs/51344577188). They cover the volume,
storage, signed desktop, product boot, native update, Secure Boot, smoke and window gates. In the
first round one job failed, on a check of ours: QEMU 11 lists its accelerator as `kvm (secure)`. With
that check repaired, all twelve passed in the second.

**Speed.** The scale-2 window gate ran with both emulators in turn on the same machine, without
hardware support. Each row is one machine, or three for the default build; the machines differ.

| Build of QEMU 11.2 | Slower than the package of 8.2 |
|---|---|
| default options | 20 to 24 percent ([51349101315](https://github.com/BaryonOS/BaryonOS/actions/runs/51349101315)) |
| without the two hardening options below | 14 percent ([51361125145](https://github.com/BaryonOS/BaryonOS/actions/runs/51361125145)) |
| link-time optimisation | 10 percent (same run) |
| both, **chosen** | 5 percent (same run) |

The two options clear registers at the end of a function and give variables a first value. They
protect a host against a hostile guest. Here the guest is our own test system and the host a machine
that is thrown away after the job.

**All gates.** The checks of #1745 ran every hosted native gate on Ubuntu 24.04 with the chosen build.
All passed except `native-xhci`, whose sound fixture accepted only QEMU 8.2 by name. Its oracle, the
recorded samples byte for byte, passes with 11.2 in all five cases. The native jobs together took 211
minutes; those of #1742, with the packages, took 219. The difference is within the usual spread.

**Firmware.** The gates on Ubuntu 24.04 also use the newest firmware: edk2-stable202611 and SeaBIOS
1.17.0, as the Debian packages `2026.11+ds-1` and `1.17.0-1`. `tools/ci/emulators/firmware.sha256` pins
their hashes and `tools/ci/fetch_firmware.sh` fetches them from the permanent Debian snapshot; `main`
keeps them in the Actions cache. As installed packages they carry their own version and licence text,
which the downloadable test version copies.

The UEFI firmware inside the QEMU release was tried first and rejected
([51409802650](https://github.com/BaryonOS/BaryonOS/actions/runs/51409802650) and the other runs of
that head: 102 checks passed, five failed). It is a debug build:

- waking from sleep stops in the firmware on `ASSERT MemoryServices.c(203)`, before the kernel runs;
- it needs more memory, so the smallest guest of the memory gate cannot start;
- it contains a path of the computer that built it, which the privacy scan of the packages refuses.

The Debian build has none of the three. For the first one that is because it is a release build: the
firmware leaves out a block of data on every wake, whatever system slept, and only a debug build stops there.

**Setup.** The packages of Ubuntu are installed only for the way back. The runner lacks two libraries of
this QEMU, `libfdt1` and `liburing2`; they come from the same bundle by its hash, without APT.

## Limits

- The build packages of the machine are not pinned; the version and hash of each binary are in the
  environment record of the job. Two builds are not compared byte for byte.
- The Debian packages are pinned by hash. The signature of the Debian archive is not checked in the job.
- The build is for Ubuntu 24.04 and the action refuses another system. `b04-secure-boot-test` runs on
  26.04 with QEMU 10.2.1 and needs its own build before it can change over. The manual SMP jobs and
  one reproducibility build on 26.04 stay behind for the same reason.
- The machine type stays `pc-q35-8.2`. QEMU 11.2 calls that type deprecated, so it changes separately.
- A result with one emulator is no evidence for the other. A real difference is a finding to solve.

**Rollback:** `emulators: ''` brings the packages back for one gate, an empty default for all.
