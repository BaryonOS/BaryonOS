# ADR-ADAPTIVE-SETTINGS-PILOT-20261208 — Native automatic settings pilot and collective hardware intelligence

**Status:** Project-owner-directed long-term product and architecture decision, proposed for protected integration. Native implementation and acceptance remain outstanding. This record neither changes the current full-test-release acceptance matrix nor establishes a new immediate release blocker; scope, dependencies and scheduling of the native work must be reconciled by the integration owner.

**Decision:** The complete autonomous, hardware-specific, workload-aware OS configuration and runtime adaptation capability belongs exclusively to native BaryonOS. Autoference is a separate, general-purpose distributed hardware/software research platform; its direct consumer benefit on supported third-party operating systems is local AI optimization, not persistent system-wide configuration. Its controlled experiments, cumulative knowledge and predictors supply evidence and candidate policies to BaryonOS through a portable, declarative, versioned interface. See the [Autoference product and scope decision](https://github.com/BaryonOS/Autoference/blob/e7750cedec753564314151508af1390ebcf94de9/docs/architecture/adr-006-baryonos-exclusive-adaptive-engine.md) and its [integration PR](https://github.com/BaryonOS/Autoference/pull/49). The referenced record is proposed in that PR; its merge and implementation status must be checked independently.

## Product objective and boundary

Ordinary users should rarely need to manage technical OS performance settings manually. BaryonOS should discover supported hardware at installation and first boot, select the best known suitable initial policy, and continuously adjust eligible settings to current technical workloads and resource constraints. This is a product requirement and research objective, not evidence of universal hardware support or a mathematically global optimum.

The native settings pilot is a permanent BaryonOS product distinction. Existing-OS Autoference adapters may temporarily apply supported, authorized, bounded, reversible research controls and configure local inference engines; they do not manage third-party operating systems persistently. This avoids unnecessary OS-specific privilege, compatibility and maintenance burdens. It is not a claim that existing operating systems cannot implement any adaptive features.

The research model is inspired by the reciprocal utility of historical reCAPTCHA: an independently useful service also generates knowledge at scale. Autoference provides useful AI optimization and conducts explicitly disclosed, controlled research; it does not conceal its secondary purpose or observe actual user behavior. Neither BaryonOS usage nor access to its native settings pilot requires Autoference research participation, a vendor account, OS telemetry or a permanent cloud connection. Existing licensing, local privacy and independent legal/safety gates remain unchanged.

## Technical direction

- A portable verified knowledge representation describes normalized component classes and properties, parameter applicability, conditional effects with direction/magnitude/uncertainty, workload-specific outcomes, parameter and component interactions, provenance and compatibility. It must not depend solely on exact whole-machine matching, nor contain persistent device identifiers.
- A lightweight isolated userspace policy/prediction service consumes locally available authenticated, versioned knowledge snapshots or compact predictors. It combines relevant capabilities, necessary ephemeral technical resource/deadline signals and trusted workload requirements. No LLM, cloud call, persistent user behavior history or continuous training is necessary for routine adaptation.
- Native kernel, drivers and services retain authority over fast-path scheduling, resource management and independent security/safety enforcement. Typed capability-mediated policy interfaces may allow supported CPU topology/core allocation, scheduling/priorities, memory/locality/cache/buffers, GPU/rendering/frame pacing, I/O, IPC/batching, eligible background services, thermal/power and local inference policies. Separate runtime-safe, quiescence/restart-required and prohibited settings.
- Select and validate settings against a safe reference and preserve the best eligible known policy for each comparable hardware/workload/objective context. Adapt to changing and simultaneous workloads, not a single fixed global setting or an application-name tracking history. Optimize throughput, tail latency, responsiveness, smoothness and efficiency jointly under hard correctness, stability, accessibility, essential-service, security and data-integrity constraints.
- Apply bounded changes transactionally, with compatible fallbacks, hysteresis, minimum residence times where justified, overhead limits, user override, failure recovery and artifact invalidation after relevant hardware/driver/firmware/OS changes. Unknown or stale recommendations, service loss or failed activation must not render the system unusable.
- Preserve the [Local Privacy Contract](../LOCAL-PRIVACY-CONTRACT.md) and Security Floor. Do not weaken isolation, capability enforcement, package/update authenticity, memory protection or key/data protection for a performance score. No arbitrary remote execution, unrestricted kernel/firmware control, external AI broker or forced privileged changes are authorized.

## Research and evidence

Autoference must generate repeatable workloads on available hardware, independently of personal application usage: AI, office, browser-like, graphics/gaming, audio/video, compilation, cache/memory/compute, storage/I/O, scheduling/IPC, mixed workloads, idle and transitions. Individual components and their interactions are investigated through controlled comparisons, with eligible positive and negative results and uncertainty retained. Do not infer causation from a selected benchmark winner.

Cross-platform findings can supply transferable hardware observations or hypotheses, but cannot certify BaryonOS-native scheduling, IPC, drivers, power or display policies. Native microkernel and service benchmarks can be developed incrementally before desktop completion. Use the existing OS-native interfaces, test gates and virtual-first development route; distinguish software, VM, bare-metal and physical evidence. No physical deployment, real-device installation or privileged experiment is authorized here.

## Consequences and acceptance

Autoference owns research/experiment contracts, collective scientific data, training/evaluation and portable recommendation/reference interfaces; BaryonOS owns native policy decisions, enforcement, runtime behavior and native acceptance. Coordinate interface changes with existing responsible specialists. Do not import a second OS kernel, duplicate a collective backend, silently change a task owner, alter fixed progress scores or claim implementation because the document exists.

The native work must ultimately demonstrate, with traceable evidence:

1. Compatible hardware discovery and versioned offline knowledge verification, including stale, missing and malformed inputs.
2. Independent native safety/permission enforcement; unauthorized or insecure changes rejected.
3. Reproducible native component, system and transition workloads with generated inputs, correctness checks and representative held-out scenarios.
4. Comparison of safe static baseline, fixed qualified profiles, rules and learned policies: performance, tail latency, resource contention, energy where measurable, stability, starvation, transition costs and controller overhead.
5. Safe install-time defaults, mixed-workload adaptation, bounded changes, rollback after failed application or controller crash, user override, and preserved operation across hardware/software updates and offline conditions.
6. No actual usage history collection, personal-content access or OS telemetry; separate permissions for any optional independently authorized Autoference research.

New native implementation and acceptance criteria are to be planned through the existing lead-owned decision, work-queue and progress processes. This ADR does not certify performance, security, physical compatibility or legal compliance, activate participation, or supersede any current mandatory release feature.

**Rollback:** If a candidate predictor or adaptive policy is unavailable, incompatible, invalidated, unsafe, unstable or inferior under its qualified objective, revert to the last compatible verified safe policy or conservative native defaults. Disable the affected adaptive action, not the essential subsystem. Preserve recovery, local assets, existing security protections and user overrides. Reconsider the proposed architecture through a reviewed ADR if evidence invalidates its assumptions.
