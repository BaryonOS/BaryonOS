# Privacy and security

[← Home](https://github.com/BaryonOS/BaryonOS/wiki)

**The design combines useful internet functionality with explicit permissions, local control of keys and a fixed security baseline.** The agreements below are product requirements; not all have already been fully implemented natively.

Historical editorial baseline: 8 November 2026, [`6e429de`](https://github.com/BaryonOS/BaryonOS/commit/6e429de98b5c692ccceaa12973818eecb1622062); English translation: 9 November 2026. The [current binding privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) is authoritative; [accepted project decisions](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DECISIONS.md) record revisions and their scope.

## Follow a permission through a task

The [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) covers offline use, normal authorised connections and recovery. Section 5.1 adds external observability. A disclosure test checks both who received content and whether other signals could identify the same person or installation across contexts.

- [Apps and grants](https://github.com/BaryonOS/BaryonOS/wiki/Apps-and-permissions) explains what remains after revocation.
- [Personal storage](https://github.com/BaryonOS/BaryonOS/wiki/Personal-storage) follows an offline edit between devices.
- [Networking and privacy](https://github.com/BaryonOS/BaryonOS/wiki/Networking-and-privacy) separates permission from server identity.
- [Local AI](https://github.com/BaryonOS/BaryonOS/wiki/Local-AI-and-quantum) separates model delivery from inference.
- [Updates and trust](https://github.com/BaryonOS/BaryonOS/wiki/Updates-and-trust) distinguishes a test chain from release authority.

## Where may data be stored?

| Storage location | Requirement |
|---|---|
| User's own device | Core local tasks continue without networking or external storage. |
| Personal NAS | Explicit pairing and identity verification; content and sensitive names/metadata are encrypted before transmission. |
| NAS belonging to friends or family | The same separation between content keys and storage administration; a separate namespace and assigned quotas. |
| External storage provider | Optional and explicitly selected; receives only opaque objects encrypted on the client, never Baryon OS content keys. |

An unreachable destination causes a visible pause, not silent migration to another provider. The design excludes a mandatory vendor cloud, provider key custody, silent relay/fallback and external OS telemetry. Encryption does not automatically hide file sizes, timing or connection metadata and does not guarantee availability. [Privacy contract, §§1–2.4](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md)

## Who may do what?

The **user** retains the content keys and selects paired storage. The **NAS administrator** may invite users, set quotas, revoke access and delete copies on the administrator's own NAS without a decryption key or guest consent. This grants no permission to read content or erase local files on other devices.

A **transport service** receives only permission to carry authorised encrypted objects to the paired identity. A displayed name, IP address or shared Wi-Fi network is not proof of identity. Existing permission applies to the paired identity and agreed scope; a new identity or broader permission requires a new decision. [Privacy contract, §2](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md)

## Apps, AI and the Security Floor

Installing an app grants no general access to documents, NAS, networking, camera, microphone or system administration. A *capability* is a bounded permission for a particular operation or resource. Permissions must actually be enforced at the controlled boundary.

The **Security Floor** is the fixed security baseline: process and kernel isolation, memory protection, capability enforcement, key isolation, package/update authenticity and protection of unshared data. A user may expand data sharing or disable supplementary privacy explanations; this does not disable that baseline.

Built-in **system AI** must run locally on the user's own device, without direct or delegated network permission. Models and updates use separate download paths. A missing model or insufficient resources results in a local limitation, not cloud inference. This is a design requirement; implementation and acceptance are recorded in the current criterion register. [Privacy contract, §§3–4](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) · [Criterion register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress.json)

## Limits of protection and evidence

An app allowed both to read a document and contact an external server may be able to transmit that document. Revocation stops future controlled operations; it does not retrieve previously permitted external copies. A signature establishes provenance under a key, not the trustworthiness of the app.

The project distinguishes native component evidence from host probes for NAS storage and hybrid TLS. A passing loopback probe does not demonstrate a complete native NAS service or secure internet product. Post-quantum key exchange, post-quantum authentication, physical quantum execution and a local quantum simulator are also separate matters. Consult the [current checkpoint](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) and exact evidence bundles for implementation status.

Claims such as 'unbreakable', 'fully formally verified', 'quantum-proof' or 'works on every device' are not established project properties. [Project agreements](https://github.com/BaryonOS/BaryonOS/blob/main/AGENTS.md)
