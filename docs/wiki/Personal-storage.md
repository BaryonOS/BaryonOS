# Personal storage and synchronisation

The [personal storage contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NAS-SHARING-AND-INTERNET.md) allows a device to use local storage, storage on an explicitly paired personal network-attached storage device (NAS), or space offered by another person. A separately selected external provider can hold client-encrypted objects under the [encrypted storage requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/ENCRYPTED-OBJECT-STORAGE.md).

| Role | Authority and limits in the design |
|---|---|
| User | Chooses where data goes and controls the content keys. Pairing requires an identity check. |
| Storage administrator | Can offer space, set a quota, block a guest and reclaim stored copies. This role grants no permission to read the guest's documents. |
| Transport service | Carries authorised objects to the approved destination. It does not choose a fallback provider. |
| External provider | Holds opaque encrypted objects. Connection details, timing and sizes may still be observable. |

## An offline edit

Imagine taking a laptop offline, editing a file and reconnecting after another device has saved a different version. The user needs to distinguish a queued change from one acknowledged by the destination. If the two edits conflict, the [synchronisation requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#opslag-netwerk-nas-en-lokale-ai) call for a recoverable choice. A silent overwrite would lose evidence of one version.

The [client queue model](https://github.com/BaryonOS/BaryonOS/blob/main/services/nas/native-client/README.md) covers resumption. The [guest-volume decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-P02-GUEST-VOLUME-20261209.md) addresses restricted local storage for a specific probe. The [sealing lifecycle](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NAS-SEAL-LIFECYCLE.md) and [device-key proposal](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NAS-DEVICE-KEYS-PROPOSAL.md) cover distinct parts of the design. The [NAS source guide](https://github.com/BaryonOS/BaryonOS/blob/main/services/nas/README.md) distinguishes host research from native components.

## When access ends

Revoking a grant should prevent new controlled operations. An administrator may remove the NAS copy even when the guest is offline. Neither action can recall bytes a recipient already received. The [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) explains the roles and the [independent restore requirement](https://github.com/BaryonOS/BaryonOS/wiki/Storage-and-recovery) explains why synchronisation alone cannot guarantee recovery.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
