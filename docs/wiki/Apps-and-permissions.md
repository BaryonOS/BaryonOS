# Apps, installation and the SDK

Suppose a photo editor needs one image. Its installation establishes which package is present. Choosing the image establishes the input for this task. Saving a copy, using an extension or contacting a destination can each require a different permission. The [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) keeps these decisions separate.

## From package to running app

| Question | Where to check |
|---|---|
| Is the package authentic and compatible? | The [package format](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/APP-PACKAGES.md) covers verification, supported sources, catalogue changes and recovery after interruption. |
| How are downloaded bytes staged? | The [artifact store contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/ARTIFACT-STORE-CONTRACT.md) separates storing an artifact from admitting it for use. |
| How should installation survive a restart? | The [installer proposal](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/A02-NATIVE-INSTALLER.md) describes a persistent service. Check the [release matrix](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#basisprogrammas-en-appbeheer) for the required end-to-end route. |
| Which actions can the running process request? | The [SDK guide](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/README.md), [runtime](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/runtime/README.md) and [task grants](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/task-grant-core/README.md) describe the interfaces used by applications. |

The [first professional release](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-SCOPE-20261203.md) focuses on the managed, signed suite. The wider installation policy covers additional sources in a later profile. **Haven** is the user-facing name in the [naming guide](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/NAMING-AND-IA.md). An entry in a catalogue cannot establish successful native installation or grant general access.

## Try to explain a refusal

A grant may cover a particular input and operation. If an app can read an image, it still needs authority for the destination of an export. An app with both reading and network access raises a different question about what may leave the device. Review the [download portal](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/download-portal/README.md), [task broker example](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/task-grant-broker/README.md) and [network boundaries](https://github.com/BaryonOS/BaryonOS/wiki/Networking-and-privacy).

The [stopped-app check](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#release-tasks-20261220) asks whether the user can inspect and withdraw access while the app is closed and see the refusal after reopening. [SDK acceptance](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/A01-ACCEPTANCE.md) covers the SDK on its recorded profile. Package management, permission handling and useful applications have their own acceptance requirements.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
