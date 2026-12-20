# Everyday applications

The [application rows of the release matrix](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#basisprogrammas-en-appbeheer) define fifteen everyday outcomes. A package, a service, a working example and an application in the ordinary desktop image can be at different stages. These examples show where to check the difference.

| Release rows | What the person needs to do | Source to inspect |
|---|---|---|
| FR-A01–A02 | Find a document, edit its contents and reopen the saved version. | [Files and revisions](https://github.com/BaryonOS/BaryonOS/wiki/Desktop-and-Files), [native document scenario](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-DOCUMENT-SCENARIO.md) and [first-save format](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) |
| FR-A03–A04 | Open an image or PDF, zoom and navigate real content. A rendered page alone cannot establish accessible reading order. | [Image viewer](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/image-viewer/README.md), [image test](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/NATIVE-IMAGE-GATE.md) and [PDF rendering](https://github.com/BaryonOS/BaryonOS/blob/main/services/pdf-render/README.md) |
| FR-A05 | Browse and download to an authorised destination. Test cancellation and refusal as well as a completed transfer. | [Download portal](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/download-portal/README.md) and [network boundaries](https://github.com/BaryonOS/BaryonOS/wiki/Networking-and-privacy) |
| FR-A06–A07 | Play audio and video, seek and keep sound in sync after a pause. | [Audio player example](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/audio-player/README.md), [audio protocol](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/AUDIO-BROKER-WIRE.md) and [media requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#media-and-connected-hardware) |
| FR-A08 | Edit an expression and check the result, including a rejected input. | [Native Calculator](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/NATIVE-CALCULATOR.md) and [desktop check](https://github.com/BaryonOS/BaryonOS/blob/main/docs/progress/assessments/2026-12-20-builder-horizon-native-desktop.json) |
| FR-A09–A10 | Capture only the intended screen area, inspect system information or obtain help without exposing private data. | [Capture cases](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#displays-and-screen-capture) and [diagnostics example](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/diagnostics-help/README.md) |
| FR-A11–A13 | Install, update or remove an app and choose the tool used to open a file. | [Packages and permissions](https://github.com/BaryonOS/BaryonOS/wiki/Apps-and-permissions) |
| FR-A14–A15 | Update a table or presentation and verify that the contents survive reopening and exchange. | [Spreadsheet](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/spreadsheet/README.md) and [slide rendering](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/presentation/README.md) are host examples. |

## Does an exchange preserve the work?

An imported document may look right while a formula has become a fixed number. Change an input, recalculate and compare the result. Inspect page breaks, accessible names and reading order separately. The [import](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/document-import/README.md) and [export](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/document-export/README.md) examples cover distinct paths. Check the [document fidelity requirement](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-RELEASE-ACCEPTANCE-20261220.md) before claiming compatibility.

More demanding tasks, such as a six-page publication, a layered image or a synchronised timeline, appear in the [professional suite guide](https://github.com/BaryonOS/BaryonOS/wiki/Professional-applications).

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)
