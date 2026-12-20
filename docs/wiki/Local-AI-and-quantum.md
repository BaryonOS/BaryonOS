# Local AI and quantum execution

Three different operations can appear in the same project description. A language model works on authorised context. A simulator computes the behaviour of a circuit in software. Post-quantum protection concerns the security of stored or transmitted data. Each requires different evidence.

## What happens when a user asks for help with a document?

Under the [on-device AI contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md), a separate downloader may retrieve a selected model. It receives no access to the user's prompts, documents or search indexes. The [model store](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/ai/model-store-contract/README.md) and [read-only mapping design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/LOCAL-AI-L01-MODEL-MAPPING.md) address model identity and access to weights.

The inference process runs on the device without network access. The user selects context for a task. If the device lacks a suitable model or capacity, the permitted responses include queuing, offering a smaller local model, disabling the function or reporting the problem. A NAS may hold an authorised encrypted backup. It cannot run the request on the user's behalf.

The [first experiment](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/LOCAL-AI-L01-PROPOSAL.md) has a specific model and budget. The [reference calculation](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/ai/reference-forward/README.md) and [native job](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/ai/native-job/README.md) answer narrower questions than everyday usefulness. The [release requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#opslag-netwerk-nas-en-lokale-ai) separately require model management, control over context, cancellation and authority over actions.

## What ran under the Baryon OS kernel?

The [L02 acceptance record](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/L02-ACCEPTANCE.md) describes a caller and a simulator service running as isolated processes. The caller submits a bounded job over IPC. The test covers reference circuits, resource limits and cancellation. The [job protocol](https://github.com/BaryonOS/BaryonOS/blob/main/experiments/quantum/job-protocol/README.md) explains the request and result.

The words **native** and **simulated** both apply. The service runs under the project's kernel and the circuit runs in software. See the [simulator specification](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/QUANTUM-SPEC.md), [research direction](https://github.com/BaryonOS/BaryonOS/blob/main/docs/QUANTUM-RESEARCH.md) and [protection requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VERIFIABLE-SECURITY-AND-PQC.md). The result establishes neither physical quantum execution nor an acceleration claim.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
