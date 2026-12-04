# BR0 desk comparison: Chromium/Blink versus Firefox/Gecko (draft)

**Task:** A-BR0-DESK. **Status:** reviewed desk draft for cross-domain consultation; no engine decision.
**Repository baseline read:** `origin/main` `b1cdcb335812` (3 December 2026).
**Evidence level:** desk only (public primary documentation, read 3 December 2026).
No browser source, binary or build was downloaded or executed. No network capture.
**Direction relayed from the project owner (27 November 2026):** Chromium is the default;
the final choice is delegated to A in consultation with B, N and G [R11].
**Scope:** the desk-verifiable parts of BR-02, BR-06 and BR-07 of
`docs/PRIVACY-BROWSER-RESEARCH.md` §7, the BR2 port surface, the media/DRM boundary
and release channels. BR-01, BR-03, BR-04, BR-05 and BR-08 are NOT RUN (§6).

Conventions. Source tags such as [C6] refer to the numbered list in §9; every source
there was accessed on 3 December 2026. "Unverified" means the claim could not be
confirmed from a primary source in this pass. Statements in *italics* are analysis by
this draft, not source facts. "Capability" means an unforgeable kernel-issued right to
an object; "broker" means a more privileged process that performs actions on behalf of
a sandboxed one.

Glossary. **Ozone**: Chromium's platform layer for windows, input and GPU surfaces.
**content / content_shell**: Chromium's embeddable multi-process engine layer and its
minimal test browser. **Mojo**: Chromium's IPC system (message pipes, shared buffers,
handle passing). **IPDL**: Mozilla's IPC protocol language (parent/child actors).
**Zygote**: a pre-initialised process that forks new renderers. **seccomp-BPF**: a Linux
per-syscall filter. **Namespaces**: Linux per-process views of PIDs, network and files.
**EME / CDM / GMP**: Encrypted Media Extensions; the Content Decryption Module that
decrypts DRM media; Gecko Media Plugin, Firefox's process type that hosts a CDM.
**ESR**: Firefox Extended Support Release. **MSRV**: minimum supported Rust version.
**eTLD+1**: registrable domain, e.g. `example.co.uk`. **SWGL / SwiftShader**: software
(CPU) renderers for WebRender and for Vulkan respectively.

---

## 1. Summary per criterion

None of the three criteria below is closed by this document. Each §7 minimum test
(measured patch delta, threat model, full inventory) still requires host work.

| Criterion | Chromium / Blink | Firefox / Gecko | Evidence |
|---|---|---|---|
| **BR-02** upstream security-fix cadence | "Chrome ships a new milestone (major version) to the stable channel every two weeks" [C12]. "The stable channel and extended stable channel is refreshed every week"; refreshes "typically contain important security fixes" [C12]. Every fourth milestone branch is kept "for six additional weeks" (Extended Stable), the distributed channel is for enterprises on Windows and Mac, but relevant security backports land on the branch for embedders [C12]. Upstream recommends stable where security is paramount because some fixes cannot be backported. | The Mozilla-run calendar that the ESR landing page points to [G16] lists major releases roughly every two weeks from January 2027 (162 on 8 Dec 2026, 163 on 12 Jan 2027, 164 on 26 Jan 2027) and pairs each with an ESR point release (153.9, 153.10, ...) [G15]. ESR takes "security and high severity stability fixes" later in its life [G16]. Mozilla states that ESR is maintained for more than a year, with security point releases and at least 12 weeks overlap [G18]. The earlier observed version-date estimate conflicts with this policy and requires verification. | desk, partial; §7 minimum test (measured patch delta over several security updates) **not met** |
| **BR-02** cost of carrying a patch set | Out-of-tree port route is documented: fork `chromium/src`, add `ui/ozone/platform/<name>`, patch `ui/ozone/ozone_extra.gni` [C6]. *Rebase load scales with weekly refreshes and two-week milestones.* | No porting guide for a new widget backend was found (widget docs index lists only look-and-feel, macOS, Windows [G10a]). *An ESR base reduces the number of rebases on feature branches, but each ESR point release still has to be merged.* | desk, partial; patch size per engine **not measured** |
| **BR-06** sandbox model | Broker/target model: "the broker" is "the browser process"; "the renderers are always target processes" [C1]. Mechanisms are per OS: Windows restricted token, job object, alternate desktop, integrity levels [C1]; Linux setuid sandbox with new PID/network namespaces and chroot, plus seccomp-BPF [C2]; a `syscall_broker` directory exists [C3]. Renderers are forked from a zygote that sets up the namespace sandbox [C4]. Site isolation: process locked to site (scheme + eTLD+1) on desktop [C11]. | Content, GMP and further process types are sandboxed [G2, G3]. Linux uses seccomp-bpf, chroot, user namespaces and a filesystem broker [G2]. Site isolation (Fission) shipped in Firefox 95; frames run "in processes dedicated to their origin" [G4]. A `security/sandbox/chromium` directory exists [G11]; whether it contains imported Chromium sandbox code is unverified. | desk, partial; §7 minimum test (threat model and capability mapping) **draft only** in §3 |
| **BR-07** licence chain | Top level: three-clause BSD-style text (licence not named on the page), "Copyright 2015 The Chromium Authors" [C13]. Third-party code lives in `//third_party`, each with `README.chromium`, licence classification (permissive/notice allowed, reciprocal allowed, restricted case by case), `Security Critical`, `Update Mechanism`, `Shipped` fields [C16]. | Top-level `LICENSE` defers to `toolkit/content/license.html` and grants no trademark rights to the Firefox name or logo [G13]. MPL-2.0 is file-level copyleft with a Secondary Licence clause for GPL/LGPL/AGPL [G14]. Proportion of MPL-2.0 files: unverified. | desk, partial; third-party code **volume not measured** (needs checkout) |
| **BR-07** build toolchain | GN + Siso/Ninja; "`clang` is the only officially-supported compiler"; Python 3.9+ (infrastructure uses 3.11); ≥8 GB RAM (>16 GB recommended), ≥100 GB free disk [C14]. Rust: "Chromium does not use Cargo as a build system"; uses a bundled toolchain under `third_party/rust-toolchain` and "the nightly compiler" (read at tag 140.0.7339.80, not `main`) [C15]. Node.js need: unverified. | `mach` + bootstrap; Python 3.10+; 4 GB RAM minimum, 8 GB+ recommended; ≥30 GB free disk [G5]. Official builds use stable Rust; MSRV rises only to a version used on Nightly ≥14 days; ESR keeps its MSRV [G6]. Clang and Rust are built/repackaged by Mozilla toolchain tasks [G7]. Node.js and cbindgen needs: unverified. | desk |
| **BR-07** update ownership | Chromium third-party owners must keep each dependency up to date with security fixes; non-autoroll updates need an exception [C16]. *For a Baryon OS fork, ownership of the Ozone platform, sandbox policy and content embedder would sit with the project.* | ESR fixes land through a Mozilla approval process [G16]. *For a Baryon OS fork, ownership of widget, IPC transport and sandbox backends would sit with the project.* | desk |
| Embedding layer | `content` is "the core code needed to render a page using a multi-process sandboxed browser"; embedders implement `ContentClient`, `ContentBrowserClient`, `ContentRendererClient`; `content_shell` is a minimal browser on top [C9]. Network stack is a Mojo service, out-of-process on most platforms (Android in-process) [C10]. | IPDL actors over an `/ipc` framework that "standardizes the safe and secure use of sockets, pipes, shared memory" and uses Chromium Mojo "Ports" internally [G1]. A supported Gecko embedding API for desktop: not searched in this pass. | desk |

---

## 2. Port surface (BR2): engine requirement → Baryon OS provider

Baryon OS facts below come from repository documents on `main` [R1–R9]. "Absent" means
no service or kernel mechanism was found in the documents read; it does not prove that
no work is in progress elsewhere.

| Engine requirement | Chromium source | Gecko source | Baryon OS provider | Status on main |
|---|---|---|---|---|
| Multi-process launch of renderer/GPU/network/utility children | Linux zygote forks renderers [C4]; Fuchsia is an in-tree target with its own `sandbox/policy/fuchsia` [C18, C19] | Parent "is responsible for launching all other child processes" [G3] | Kernel + K05 lifecycle supervisor (capability-granted service start) [R5] | K05 accepted [R6]; bounded process count; no `fork()` interface was found in the inspected kernel and crates |
| Several threads per process | required by both engines (*multi-threaded design; per-thread detail unverified in this pass*) | IPDL actors bind to threads/serial event targets [G1] | Kernel scheduler | M2–M4 contract (26 Oct 2026): "exactly one thread per address space" [R3]; K06 SMP accepted [R6]; the current allocator documents one user thread per process [R10]; multiple user threads are outside the inspected scope → **absent in documented interface** |
| Writable shared memory (Mojo shared buffers, compositor, IPDL) | Mojo C system API creates shared buffers [C7] | `/ipc` uses shared memory [G1]; non-WebRender layers sent via shared memory [G8] | Kernel memory objects | ADR-L01 (27 Nov 2026): bounded *immutable* shared memory only; "generic writable shared memory is not" introduced [R4] → **absent** |
| Large virtual address space, `mmap`-style mapping, heap growth | (both engines; size unverified) | (same) | Kernel paging | ADR-L01 problem statement: `USER_QUOTA` 8 MiB, user window 1 GiB [R4] → **insufficient** |
| IPC channel with handle transfer | `PlatformChannel` over "UNIX domain sockets and Windows named pipes"; handle types include POSIX fds, `zx_handle_t`, Mach send rights [C8] | IPDL over pipes/sockets [G1] | K04 endpoints + capability nodes [R3, R6] | Endpoints exist; capability transfer in messages for arbitrary objects: unverified; the NETWORK object has "no derive/transfer/revoke" [R8] → **partial** |
| Window, surface, input | Ozone: `PlatformWindow`, `SurfaceFactoryOzone`, `InputController`, `OzonePlatform` plus stubbable delegates [C6] | `widget/` backends incl. `gtk`, `headless`, `cocoa`, `android`; `nsIWidget.h` [G10] | Native compositor (SUR1/INP1 channels) [R7] | U01 accepted [R6]; build-contract limits (older baseline, current values unverified): two windows, 1,400,000 px backing store, "no heap or shared app memory" [R7] → **exists, too small** |
| GPU acceleration | `SurfaceFactoryOzone` with EGL/GLES2 or Skia [C6] | GPU process composites [G8] | none (UEFI GOP / DISPI framebuffer) [R9] | **absent** |
| Software rendering fallback | Ozone `headless` renders in software only, no GPU [C6]; SwiftShader is a CPU Vulkan implementation [C20]. Automatic WebGL fallback is deprecated; the opt-in fallback is not intended for untrusted content because of JIT risk [C21] | SWGL: "single threaded software rasterizer designed for use by WebRender" [G9] | would run inside the browser's GPU/compositor process | not started |
| Sockets, DNS, TLS | Network service: "only the lowest-level of networking" (HTTP, sockets, WebSockets) [C10] | Necko [G17]; socket process location: inconsistent sources, unverified | `network-service`, `net-stack` (smoltcp 0.14.0), `net-tls`, and the proposed `net-broker` integration [R8, R12] | N01, N02 accepted; **N03 (authenticated transport) open; N04 (enforceable network permissions) open** [R6] |
| Per-destination network permission (LP-23) | engine-agnostic | engine-agnostic | `net-broker` with a production policy issuer (proposed N04 integration) [R12] | **open** [R2, R6] |
| Fonts (enumeration, parsing) | Linux Font Service replaced sandbox IPC for fontconfig [C5] | unverified | none: window session uses "pre-generated glyph images ... without a runtime font parser" [R7] | **absent** |
| Files, downloads, uploads (portal) | `content` exposes injection points; file chooser is embedder work [C9] | unverified | `objects`, `volume`, `catalog` services [R8]; LP-09: internet-only app must not reach documents [R2] | storage exists; **browser file portal absent** |
| Clipboard | `ClipboardDelegate` (Ozone) [C6] | unverified | native text clipboard contract [R8] | partial (U02 open) |
| Time, entropy | engine needs (unverified detail) | (same) | RTC wall-time, `virtio-rng`, keyring random [R8] | B01 key infrastructure accepted [R6]; RTC is not a trusted certificate-time source [R13]; authorized time and identity, native peer verification and the engine-to-OS TLS boundary remain open |
| Audio, media decode | (not assessed) | RDD/utility decoders, GMP for CDM [G3] | `virtio-snd` driver [R8] | media pipeline **absent** |
| C/C++ runtime, libc-like layer, dynamic loading | clang + libc++ assumed (unverified detail) | clang + Rust [G7] | none: own static ELF64, "no host libc, TLS or dynamic linker" [R3] (TLS here means thread-local storage, not transport security) | **absent** (largest single gap) |
| Target triple for cross-compilation | GN `target_os` list includes `fuchsia` [C18] | unverified | none | **absent** |

*Analysis.* The gaps marked absent are common to both engines. They do not by
themselves discriminate between Chromium and Gecko, but they set the BR2 entry
conditions: a C/C++ runtime, threads, writable shared memory, larger address spaces,
a font service and a file portal must exist before either engine can run natively.
Writable shared memory crosses a recorded owner decision (ADR-L01) and needs a new
K/B decision, not an engine decision.

---

## 3. Sandbox mapping draft (BR-06 input, not a threat model)

*Analysis by this draft.* In both engines the sandbox subtracts authority from a
process that starts with ambient OS rights (token reduction, namespaces, seccomp
syscall filters). In a capability microkernel a process starts with only the
capabilities it is handed, so the equivalent mechanism is **what the broker grants
at spawn time**, plus the residual set of syscalls every process may call.

| Engine role | Upstream mechanism | Capability-style equivalent (proposal) | Open question for B/K |
|---|---|---|---|
| Browser (broker) | privileged, sets policy, spawns targets [C1] | holds: IPC endpoints to children, compositor surface, file-portal client, broker-issued network grant | Which rights may it delegate, and can it be revoked mid-session (LP-10)? |
| Renderer (per site) | lowest privilege; locked to one site [C1, C11] | only: its IPC endpoint to the browser, its own memory; no network, file, device or surface capability | Residual syscall surface (time, memory, yield) must be enumerated; JIT memory rules unverified |
| GPU / compositor client | separate process, lower integrity than browser on Windows [C1] | one compositor surface channel; no network or file rights | No GPU driver; software raster inside this process |
| Network service | utility process "houses only the network service" [C10] | destination-bound grant from `net-broker`; no file or surface rights | Depends on N04; certificate verification placement (N03) |
| Utility / media / CDM | sandboxed utilities [C1]; GMP sandboxes third-party CDM binaries [G3] | decoder gets input/output buffers only | A closed CDM binary needs its own threat model (B) |
| seccomp-bpf / syscall filter | per-syscall BPF filter [C2] | per-process syscall allowlist or rely on capability-only syscalls | Does the kernel ABI have ambient syscalls that need filtering? |
| Namespaces / chroot | empty PID/network namespaces, empty root [C2] | absence of capabilities; no global namespace | Confirm there is no global name lookup reachable by children |
| File broker | `syscall_broker` [C3]; Gecko filesystem broker [G2] | file-portal service with user-action-bound grants (LP-09) | Portal design not started |

---

## 4. Media and DRM boundary (Widevine)

Facts:
- "A license agreement is required for the use of Widevine products or services";
  Widevine states it charges no fee [W1]. Documentation access "is contingent upon
  licensing Widevine and the access level granted" [W2].
- The supported-platform table lists Chrome, Chromium, CEF/Electron, Firefox, Edge and
  Opera among browsers, plus Android, ChromeOS, Roku, PlayStation, Tizen/WebOS TVs; it
  marks Safari (desktop), tvOS, Nintendo Switch and Xbox unsupported [W1]. No
  independent operating system of this kind is listed.
- Device integration involves provisioning, keybox and OEMCrypto components and
  requires contacting Widevine [W1].
- Firefox runs third-party CDM binaries in a dedicated sandboxed GMP process, launched
  only when DRM content loads [G3].
- Whether the Chromium source tree contains or excludes the CDM binary: unverified
  (`third_party/widevine/cdm` returned HTTP 503).
- Whether a new operating system can obtain a CDM build for its own ABI, and on what
  terms: **unverified**. How the CDM is distributed (closed binary or otherwise) was not
  established from the pages read: unverified. *If the CDM ships only as a
  licensor-built binary, a Baryon OS build would need one compiled for its own ABI,
  which only the licensor could provide.*
- The statement that Netflix requires Widevine comes from the assignment; it was not
  verified against a Netflix primary source in this pass.

*Consequence.* Widevine availability is outside the project's control and is
independent of the engine choice: both engines would depend on the same licensor.

---

## 5. Provisional recommendation (for A; uncertainty high)

**Provisional lean: Chromium/Blink via the `content` layer and an out-of-tree Ozone
platform, consistent with the owner's default.** Confidence: low to moderate; based on
documentation only.

Discriminating reasons found on the desk:
1. **Documented port route.** Ozone states which classes a new platform must write,
   offers stubs for most of them and a software-only `headless` platform, and describes
   the out-of-tree path [C6]. `content`/`content_shell` give a bounded embedding layer
   [C9]. No comparable Gecko porting guide was found.
2. **Non-Linux in-tree port.** Fuchsia is an in-tree target with a separate sandbox-policy
   directory and a `flatland` Ozone platform [C6, C18, C19], and Mojo already carries
   `zx_handle_t` handles [C8]. *This suggests the abstraction layers have been exercised
   against a non-Linux kernel; whether Fuchsia's model resembles Baryon OS closely enough
   to reuse is unverified.*
Not a discriminator: Chromium's network stack is a separate Mojo service process [C10],
which is a candidate seam for `net-broker` grants, but Gecko's network-process placement is unverified,
so this cannot be weighed. The broker must authenticate the real principal and bind each permitted
destination and generation across any multiplexing hop; caller-supplied PID, URL or resolved address
is not authority. BR1 must test an allowed connection, an ungranted redirect or helper request,
and a retained operation after revocation [R12]. Gecko was examined less deeply than Chromium in this pass
(no porting guide, embedding API or `widget/headless` source was read); reason 1 rests
partly on that asymmetry.

Reasons that count against Chromium on the desk:
1. **Rebase load.** Two-week milestones and weekly security refreshes [C12]; Extended
   Stable builds target enterprise Windows/Mac, but security backports are available on the branch to embedders [C12]. Both Chromium Extended Stable and Gecko ESR offer slower feature bases; their actual security patch and port costs remain unmeasured [C12, G18].
2. **Build weight.** ≥100 GB disk and >16 GB RAM recommended [C14] versus ≥30 GB and
   8 GB+ [G5]; relevant to CI cost and runner budget.
3. **Toolchain.** Chromium uses a bundled nightly Rust compiler [C15] while Baryon OS
   pins stable Rust 1.90.0/1.91.1; Gecko uses stable Rust [G6].

**Conditions that would reverse the lean toward Gecko:**
- BR-02 host measurement shows the Chromium port and privacy patch delta cannot follow
  weekly refreshes within the agreed patch budget, while a Gecko ESR delta can.
- BR-01 capture shows Chromium background connections need substantially more patches
  to remove than Gecko's.
- A maintained Gecko widget/IPC porting route or a prior non-Linux, non-desktop-OS Gecko
  port is found by a deeper Gecko pass.
- CI capacity cannot carry Chromium-scale builds within the recorded budget.
- The bundled nightly Rust toolchain conflicts with the project's pinned-toolchain rule
  without an exception under the applicable project-owner decision and toolchain governance.

**Conditions that would pause both options:** the C/C++ runtime, threads, writable
shared memory and address-space gaps of §2 are not resolved by K/B; or N03/N04 remain
open, since a browser without enforceable destination permissions cannot meet LP-23.

---

## 6. Not run

| Item | Reason | Needed |
|---|---|---|
| BR-01 telemetry removal | needs host builds and network capture | host build per candidate, capture of start/idle/search/browse/shutdown |
| BR-02 measured patch delta | needs checkouts and several upstream security updates | rebase trial across ≥3 security refreshes per engine |
| BR-03 site breakage | needs host builds and test suite | fixed site suite |
| BR-04 targeted exceptions | needs privacy profile implementation | BR1 build |
| BR-05 fingerprinting surface | needs host builds | repeatable API test set |
| BR-06 threat model | §3 is a mapping draft only | B-owned threat model |
| BR-07 third-party code volume | needs a checkout (`README.chromium` count, `license.html` content) | scripted inventory on a host checkout |
| BR-08 consumer task trial | needs builds and participants | U-owned task trial |
| Build-time and disk measurements | no builds permitted in this task | host build on CI-class runner |

---

## 7. Open findings

1. **OF-DRM (Widevine).** A licence agreement is required [W1]; availability of a CDM
   for a new OS ABI is unverified. Owner/legal question; independent of engine. Without
   it, Encrypted Media Extensions streaming services relying on Widevine would not play.
2. **OF-PATCH (patch budget).** Neither engine's patch delta is measured. Chromium's
   weekly refresh cadence [C12] makes rebase latency the dominant maintenance risk;
   the ESR alternative trades latency for a slower feature base.
3. **OF-SHM (sandbox gap: shared memory).** Both engines rely on writable shared memory
   [C7, G1]; ADR-L01 deliberately excludes generic writable shared memory [R4].
   Needs a K/B decision on a bounded, capability-scoped writable mechanism.
4. **OF-THREADS (sandbox gap: threads).** The earliest contract allows one thread per
   address space [R3]; the current allocator documents one user thread per process [R10].
5. **OF-RUNTIME.** No libc-like layer, thread-local storage or dynamic linker [R3]; a C/C++ runtime and a
   compiler target for Baryon OS are prerequisites for either engine.
6. **OF-GPU/FONTS.** No GPU driver and no runtime font parser [R7, R9]; first port must
   evaluate a bounded software-rendering path and a font service. SwiftShader WebGL fallback carries the upstream JIT warning [C21]; SWGL is a candidate [G9], not a validated production solution.
7. **OF-NET.** N03 and N04 open [R6]; the browser network service needs both.
8. **OF-TRADEMARK.** Mozilla's `LICENSE` grants no rights to Firefox marks [G13];
   Chromium's licence forbids endorsement use of Google's name [C13]. The distribution owner must establish the actual trademark and redistribution rights for each selected artifact; no legal clearance is implied.
9. **OF-SOURCES.** Several Mozilla and Chromium pages were unreachable (§8).

---

## 8. Sources not reached

- `chromium/src/+/main/docs/linux/sandboxing.md` (HTTP 404).
- `chromium/src/+/main/docs/rust.md` (404; tag 140.0.7339.80 used instead).
- `chromium/src/+/main/third_party/widevine/cdm/` and `.../README.md` (503 / 404).
- `support.mozilla.org/en-US/kb/switch-to-firefox-extended-support-release-esr` and
  `support.mozilla.org/en-US/kb/enable-drm` (page did not render).
- Gecko widget porting guide: none found; `widget/index.html` index only.
- Chromium `chromium/src` files were intermittently rate-limited (HTTP 503); retries
  succeeded for C11 and C16.

## 9. Sources (accessed 3 December 2026 unless otherwise dated)

Chromium (https://chromium.googlesource.com/chromium/src/+/main/ unless stated):
- [C1] `docs/design/sandbox.md`
- [C2] `sandbox/linux/README.md`
- [C3] `sandbox/linux/` (directory listing)
- [C4] `docs/linux/zygote.md`
- [C5] `docs/linux/sandbox_ipc.md`
- [C6] `docs/ozone_overview.md`
- [C7] `mojo/README.md`
- [C8] `mojo/public/cpp/platform/README.md`
- [C9] `content/README.md`
- [C10] `services/network/README.md`
- [C11] `docs/process_model_and_site_isolation.md`
- [C12] `docs/process/release_cycle.md` (first 100,000 characters read)
- [C13] `LICENSE`
- [C14] `docs/linux/build_instructions.md`
- [C15] https://chromium.googlesource.com/chromium/src/+/140.0.7339.80/docs/rust.md
- [C16] `docs/adding_to_third_party.md`
- [C17] `docs/fuchsia/README.md`
- [C18] `docs/fuchsia/build_instructions.md`
- [C19] `sandbox/policy/fuchsia/` (directory listing)
- [C20] https://swiftshader.googlesource.com/SwiftShader
- [C21] https://chromium.googlesource.com/chromium/src/+/main/docs/gpu/swiftshader.md (4 December 2026)

Mozilla:
- [G1] https://firefox-source-docs.mozilla.org/ipc/ipdl.html
- [G2] https://wiki.mozilla.org/Security/Sandbox (page partly outdated; levels not cited)
- [G3] https://firefox-source-docs.mozilla.org/dom/ipc/process_model.html
- [G4] https://wiki.mozilla.org/Project_Fission
- [G5] https://firefox-source-docs.mozilla.org/setup/linux_build.html
- [G6] https://firefox-source-docs.mozilla.org/writing-rust-code/update-policy.html
- [G7] https://firefox-source-docs.mozilla.org/build/buildsystem/toolchains.html
- [G8] https://firefox-source-docs.mozilla.org/gfx/RenderingOverview.html
- [G9] https://searchfox.org/mozilla-central/source/gfx/wr/swgl/README.md
- [G10] https://searchfox.org/mozilla-central/source/widget (listing);
  [G10a] https://firefox-source-docs.mozilla.org/widget/index.html
- [G11] https://searchfox.org/mozilla-central/source/security/sandbox (listing)
- [G12] https://searchfox.org/mozilla-central/source/ipc/chromium (listing; content
  not inspected)
- [G13] https://searchfox.org/mozilla-central/source/LICENSE
- [G14] https://www.mozilla.org/en-US/MPL/2.0/
- [G15] https://whattrainisitnow.com/calendar/ and
  https://whattrainisitnow.com/release/?version=esr (Mozilla release calendar)
- [G16] https://wiki.mozilla.org/Release_Management/ESR_Landing_Process
- [G17] https://firefox-source-docs.mozilla.org/networking/index.html
- [G18] https://support.mozilla.org/en-US/kb/firefox-esr-release-cycle (4 December 2026)

Widevine (Google):
- [W1] https://developers.google.com/widevine/drm/overview
- [W2] https://developers.google.com/widevine
- [W3] https://www.widevine.com/ (no CDM licensing detail found)

Baryon OS repository (`origin/main` `b1cdcb335812`):
- [R1] `docs/PRIVACY-BROWSER-RESEARCH.md` (§7 BR-01..BR-08, §9 BR0..BR4)
- [R2] `docs/LOCAL-PRIVACY-CONTRACT.md` (LP-09, LP-10, LP-23, §1 internet rules)
- [R3] `docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md` (26 Oct 2026, M2–M4)
- [R4] `docs/DECISIONS.md` ADR-L01-ARTIFACT-MAP-20261127; ADR-025
- [R5] `docs/implementation/K05-PROCESS-MANAGEMENT.md`
- [R6] `docs/progress.json` (K05/K06/U01/N01/N02/B01 accepted; N03/N04/U02/A04 open)
- [R7] `docs/implementation/NATIVE-WINDOW-SESSION.md`, `NATIVE-COMPOSITOR.md`
- [R8] `services/` tree; `NATIVE-TCP.md`; `NATIVE-NET-INTEGRATION.md`;
  `NATIVE-CLIPBOARD.md`; `RTC-WALLTIME.md`; `drivers/` tree
- [R9] `docs/implementation/GRAPHICS-G0.md`, `NATIVE-DISPI-MODESET.md` (names only)
- [R10] `docs/implementation/USER-ALLOCATOR.md` (one user thread per process; inspected 3 December 2026)
- [R11] https://github.com/BaryonOS/BaryonOS/issues/536#issuecomment-7219526385 (owner-decision relay, 27 November 2026)
- [R12] `docs/DECISIONS.md` ADR-NET-ISSUER-20261125; N consultation https://github.com/BaryonOS/BaryonOS/pull/859#issuecomment-7405353127
- [R13] `docs/implementation/RTC-WALLTIME.md` (RTC is not trusted certificate time)

This draft implements nothing and closes no criterion; the project score is unchanged.
