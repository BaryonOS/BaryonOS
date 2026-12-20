# Security Model

A capability is a bounded authority to act on a resource. In the project design, processes use kernel-validated handles rather than gaining authority from arbitrary names or pointers. IPC (interprocess communication) carries requests across process boundaries. The [kernel and security contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/KERNEL-AND-SECURITY-CONTRACT.md) defines rights, validation and isolation requirements.

Isolation limits what one process can access; it does not automatically make a service trustworthy. Each service also needs defined inputs, delegated rights and failure behavior. The [security model](https://github.com/BaryonOS/BaryonOS/blob/main/docs/SECURITY-AND-QUANTUM.md) and [verifiable security specification](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VERIFIABLE-SECURITY-AND-PQC.md) describe assumptions and review boundaries.

The Security Floor is a design requirement: a privacy preference must not disable process isolation, capability enforcement, key isolation, memory protection or package/update authenticity. See [the privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) for the binding rule. This is not a claim of complete enforcement or a formal proof of the whole OS; implementation and measured scope remain in [project state](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) and [verification](https://github.com/BaryonOS/BaryonOS/tree/main/docs/verification).

For vulnerability handling, consult [SECURITY](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md). Do not infer that a reporting channel or supported release exists from this explanation.

## Authority in everyday tasks

An [assistive reader](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-U04-ASSIST-RIGHTS-20261209.md) may announce a control without operating it. An [application](https://github.com/BaryonOS/BaryonOS/wiki/Apps-and-permissions) may open one document without being allowed to send it. A [storage administrator](https://github.com/BaryonOS/BaryonOS/wiki/Personal-storage) may remove a stored object without being able to read it. Each test must include a refusal at the boundary it claims to enforce.

[Startup and updates](https://github.com/BaryonOS/BaryonOS/wiki/Updates-and-trust) concern the software being loaded. [External observability](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-EXTERNAL-OBSERVABILITY-20261219.md) concerns what others can infer during normal use. Neither result substitutes for an [independent human review](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-SECURITY-REVIEW-PHASES-20261219.md).

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Canonical project status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)
