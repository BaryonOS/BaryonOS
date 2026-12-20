# Material

**Material** refers to the data and permission model called *Materiaal* in earlier documents and technical names. The current [naming decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/design/FILES-AND-PROJECTS-NAMING.md) places **Projects** inside **Files**. People can choose to group related work or open individual files directly.

## One picture, two tools

Imagine selecting a photo for a report. A tool needs permission to read the selected source. The report editor needs a defined way to receive the result. Creating an independent copy and linking to a source revision have different consequences. A copy can stay fixed when the source changes. A link needs a rule for what happens if the source changes or access ends.

The [product specification](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-SPEC.md) explains the underlying model. The [desktop design](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/DESKTOP-SHELL.md) explains how it fits a familiar desktop. [BYUF](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) is a file format with its own acceptance cases. Changing a suffix cannot grant permission to an object.

Compare the [native example](https://github.com/BaryonOS/BaryonOS/blob/main/sdk/examples/materiaal/README.md), [browser prototype](https://github.com/BaryonOS/BaryonOS/blob/main/ui/prototype/README.md) and [U03 evidence](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/u03-acceptance-20261216/U03-ACCEPTANCE.md) before drawing conclusions about what the OS enforces.

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Desktop and Files](https://github.com/BaryonOS/BaryonOS/wiki/Desktop-and-Files) · [Project state](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)
