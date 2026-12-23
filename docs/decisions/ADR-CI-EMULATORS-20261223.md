# ADR-CI-EMULATORS-20261223 — CI uses the newest stable QEMU and TPM emulator, built from source

**Status:** decided by the project owner on 23 December 2026: every tool, QEMU by name, is used in
its newest stable version by default ([#494](https://github.com/BaryonOS/BaryonOS/issues/494)). This
record adds the build and the opt-in; each gate changes over in a later, reviewed pull request.
It extends ADR-CI-QEMU-BUNDLE-20261111, whose packages keep supplying the firmware.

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
- A gate opts in with the input `emulators` of `setup-qemu`. Without a cached build the job builds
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

## Limits

- The build packages of the machine are not pinned; the version and hash of each binary are in the
  environment record of the job. Two builds are not compared byte for byte.
- The gates that were not in those rounds keep the Ubuntu packages until they have passed too.
- The build is for Ubuntu 24.04 and the action refuses another system. `b04-secure-boot-test` runs on
  26.04 with QEMU 10.2.1 and needs its own build before it can change over.
- The machine type stays `pc-q35-8.2`. QEMU 11.2 calls that type deprecated, so it changes separately.
- The twelve jobs above used the default build. The chosen build has run the scale-2 window gate,
  `native-rtc`, `b03-signed-desktop`, `b03-product-boot` and `b03-native-update`
  ([51372499964](https://github.com/BaryonOS/BaryonOS/actions/runs/51372499964),
  [51372506623](https://github.com/BaryonOS/BaryonOS/actions/runs/51372506623)). Every other gate is
  tried again with it when it changes over.
- A result with one emulator is no evidence for the other. A real difference is a finding to solve.

**Rollback:** leaving out the input `emulators` brings the packages back, for each gate on its own.
