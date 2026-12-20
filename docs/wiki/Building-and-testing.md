# Building and testing

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Development workflow](https://github.com/BaryonOS/BaryonOS/wiki/Development-workflow)

Check the [licence for the selected revision](https://github.com/BaryonOS/BaryonOS/blob/main/LICENSING.md) and follow the [current development guide][development] in an authorised environment. This page outlines the project's x86_64 UEFI and QEMU path. The examples describe disposable VM experiments. Never attach a host disk as the test drive.

The earlier guide used revision [6e429de9](https://github.com/BaryonOS/BaryonOS/commit/6e429de98b5c692ccceaa12973818eecb1622062). Tool versions and command links below follow the current source. Historical evidence retains its original revision.

## Development environment

The development environment uses Python 3, Git, QEMU for x86_64 and a matching OVMF CODE/VARS pair. The root toolchain is pinned to Rust **1.100.0**, with `rustfmt`, `clippy`, `x86_64-unknown-uefi` for the loader and `x86_64-unknown-none` for the kernel. Linux host tests also require a working C linker; the documented Windows route uses MSVC. Always check separate workspaces for their own requirements. [Toolchain][toolchain] · [Environment guide][development]

Use the existing development environment. If firmware is missing, `OS_OVMF_CODE` and `OS_OVMF_VARS` may point to two files from the same appropriate firmware build. Do not set a global Cargo target for the entire repository: host tests and the two cross-targets serve different purposes.

## 1. Check source and tools

Run commands from the repository root. Examples use `python3`; on the documented Windows route the command is `python`.

```sh
git status --short
git branch --show-current
git rev-parse HEAD
python3 -B tools/preflight.py --strict --strict-host-tests
```

Preserve existing work and record the source commit. Preflight inventories tools and required targets; exit code 2 means selected requirements are missing. A successful inventory is not yet a successful build or boot. [Preflight][preflight]

## 2. Run the basic boot

```sh
python3 -B tools/build.py
python3 -B tools/run.py --smoke
```

The first command builds the project's own UEFI loader and ELF kernel and inspects the artefacts. The second runs the finite M1 smoke test. Success requires the expected kernel markers, the correct QEMU outcome and no timeout. This baseline assesses boot behaviour; use the separate profiles for the desktop and services. [Build script][build] · [Boot runner][run]

## 3. Select an appropriate acceptance probe

Start the broader baseline boot probe with:

```sh
python3 -B tools/test.py
```

It covers host tests, cold starts and negative boot cases. The intentional hang probe uses a real timeout of approximately 60 seconds. The script then restores the ordinary baseline build. Only `status: completed` and `passed: true` in its report count as a completely passing suite. [Boot acceptance][test]

For the existing native storage smoke test:

```sh
python3 -B tools/build.py --kernel-feature milestone-m6c
python3 -B tools/run_m6c.py --case normal --smoke
```

This route uses synthetic disposable volumes. The complete M6c/M6d gate, crash probes and evidence recording are described in the [development guide][development].

The ordinary desktop build uses `--kernel-feature native-window-session`; the separate `native-window-session-probe` profile belongs to the automated recovery probe. For that broader route, follow the [U01 acceptance dossier][u01] and the current workflow, including its required firmware and ROM paths.

## Interpret the result

The [release profiles](https://github.com/BaryonOS/BaryonOS/wiki/Release-and-acceptance) specify different device and memory configurations. Check the launcher result against the expected kernel markers and the documented raw QEMU smoke exit code of 33 in the [execution instructions](https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md). The wrapper's own exit code is a separate observation.

## Preserve evidence

Run suites that share build outputs sequentially. Use separate worktrees for independent parallel work and keep writable VM images outside synchronised directories. Do not attach real host disks to these probes.

For each run, preserve the source commit, configuration, exact command, exit status, logs and artefact hashes. A new execution must not overwrite existing evidence archives. Host tests, a cross-build, a QEMU run and physical-hardware testing remain distinct evidence levels. The [test strategy][strategy] and [current CI configuration][ci-live] determine which additional checks a change requires.

[toolchain]: https://github.com/BaryonOS/BaryonOS/blob/main/rust-toolchain.toml
[development]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/DEVELOPMENT.md
[preflight]: https://github.com/BaryonOS/BaryonOS/blob/main/tools/preflight.py
[build]: https://github.com/BaryonOS/BaryonOS/blob/main/tools/build.py
[run]: https://github.com/BaryonOS/BaryonOS/blob/main/tools/run.py
[test]: https://github.com/BaryonOS/BaryonOS/blob/main/tools/test.py
[u01]: https://github.com/BaryonOS/BaryonOS/blob/6e429de98b5c692ccceaa12973818eecb1622062/docs/verification/mature-session-20261102/U01-ACCEPTANCE.md
[strategy]: https://github.com/BaryonOS/BaryonOS/blob/main/docs/TEST-STRATEGY.md
[ci-live]: https://github.com/BaryonOS/BaryonOS/blob/main/.github/workflows/ci.yml
