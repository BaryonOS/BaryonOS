# ADR-CONFLICT-COPY-20261224 — A document app keeps both versions without a right to create files

**Status:** Proposed on 24 December 2026. A design; nothing of it is built. It needs a security reading before any service code.

**Decision:** When a document changed while an app had it open, the volume service itself can store the content of the app as a second document. The service chooses the place and the name, does it only at a real conflict, and moves the right of the app to the new document. The app never gets a right to create, name or list documents.

**Builds on:** [ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md) and [VOLUME-ENDPOINT-BINDINGS](../implementation/VOLUME-ENDPOINT-BINDINGS.md), sections 3.4 and 4.4.

## Problem

Sheets has a right on one document. When Files or another app saves that document in the meantime, the save of Sheets is refused. The person then has two choices: keep the cells on the screen without a way to store them, or read the stored version and lose them. Files offers "keep both", because Files may use every document. Sheets may not, and must not get that authority for this.

[The vision](../design/FUTURE-VISION-2026-2051.md) asks for the consequence before the decision (principle 3) and for tools that work only within the authority they were given (principle 4). A forced loss of work fails the first; a right to create files in general fails the second.

## The operation

BEGIN gets a second meaning when `count` is 1 (`BESIDE`). The object is still the document of the right. `count` is 0 in every BEGIN today.

| Step | What the service does |
| --- | --- |
| BEGIN with `BESIDE` | Checks the conditions below, takes the lowest free place of domain 0 and stages the upload for it, tagged with the right. The answer holds the number of that place and the chosen name. Nothing is stored yet |
| APPEND, ABORT | As today, with the document of the right as object |
| COMMIT | Stores the new document in one step. Only after that the right moves: it now names the new document and its first revision. The right on the first document is gone |

Conditions, all checked by the service at BEGIN and again at COMMIT:

1. The app has a right to save on the document, and the document is present.
2. **There is a real conflict:** the stored revision differs from the last one that this app knows under this right. That is the revision that Files gave, or the result of the last own save under this right, whichever is later. The service keeps it in the right; the request cannot supply it. An app that saves by itself never causes a conflict.
3. The limits of 4.4 hold: a free place exists (`Full`), and the largest document of Files still fits afterwards (`Quota`).

When condition 2 fails, the answer is `Invalid`. Without a right it is `Access`, as for every other request.

**The name.** The service takes the name of the first document and puts a number before the extension: `Budget (2).csv`, or the first higher number that no document of domain 0 has. When the name becomes too long, the part before the number is shortened at a character boundary. A number needs no translation. The app sends no name, so it cannot place text in Files.

## What an app can do with it

- **One document for each change by someone else.** After COMMIT the right is on a document that only this app has, so there is no second conflict until Files or another app with a right on it changes it. An app cannot fill the store with copies.
- **No other document changes.** The first document keeps its content, name, labels, revision and history. The new one starts without labels, kind, collection and older versions.
- **What it learns.** The number of a place that was free, and whether names with the same beginning exist, through the number in the name. The first is close to what `Quota` tells today. The second is new and small, and it is accepted here.
- **No right on two documents instead of one.** The right moves and does not multiply; the limit of two rights for an app stays.

## When something fails

- **Power cut or failed write:** the new document exists completely or not at all. The first is never written.
- **Uncertain COMMIT:** as today the service instance closes, and all rights end with it. Sheets keeps the cells and asks to open the document again.
- **COMMIT stored, answer lost:** the app asks STAT for the place that BEGIN named. `Ok` means that the right moved and the copy is stored. `Access` means that it did not. The app does not send the copy a second time before it knows.
- **An older service** does not know `BESIDE`. Its answer is a refusal, and Sheets shows the choices of today.
- **Files takes the upload away** with a save of its own: the next APPEND gives `Access`, the right stays on the first document, and the person can choose again.

## What the person sees

At a conflict the person can look at both versions before choosing, and can come back from every choice.

- **See both.** *Show the other version* puts the stored table in the same window, to read only, with a title that says which version it is. The same button goes back to the own cells, which stay in memory unchanged. This needs no wider right: the app may already read the present version. Cells that differ are marked with a sign and a text, not with colour alone.
- **Keep both** is the first choice, because it loses nothing. It names the result before the choice: *Your table is saved as a second file; the changed file stays as it is.* Afterwards the title of the window shows the new name, and the status line says that both files are in Files.
- **Use the other version** puts the stored table in place of the own cells as one step that Undo takes back. Then the cells are there again, and saving them is a conflict again.
- **Later** closes the question. The cells stay on the screen and are not saved.

Changing one's mind after *Keep both* means removing one of the two files in Files. It goes to Recently deleted and can be put back from there. Undo in Sheets lasts until the table is closed; the window says so when unsaved cells would be lost.

Words, order and form are for the design and language work.

Files numbers the copy that it makes itself in the same way, or keeps its own mark ("copy"). That choice is for the design work and does not change this operation.

## Earlier versions in Sheets: no wider right

The same check refuses an app the older versions of its document, and that stays. The history can hold content that the person removed before opening the document in the app.

Files already shows older versions. It gets one action there for a table: *Open this version as a new file*. Files makes the copy with its own authority and gives Sheets the usual right on that one new document. The present version is not replaced. The service does not change for this.

## Not chosen

- **A right for the app to create a document.** It needs a limit on number, names and time, and gives more than a conflict needs.
- **Files makes the copy on request of the app.** It needs a new message from an app through init to Files, and it fails when Files has ended, which is a moment when the cells may not be stored anywhere else.
- **The content of the app replaces the stored version, which goes to the history.** The history is limited, so the change of the other could disappear later without a question.

## Tests before a release

- **Host, refused:** without a right; with a right to read only; without a conflict; after an own save, with the revision of before that save; a second copy directly after the first; a deleted document; no free place; too little space for Files; COMMIT after the conflict was solved by a new right; an app that names the new place itself before COMMIT, and the first document after it.
- **Host, result:** the first document is byte for byte the same, with its labels and history; the name, also for long names, names with other scripts, names without an extension and `(2)` that exists; the right of another app does not move.
- **Host, faults:** a power cut at every write, a failed write and a failed flush at every place, and the random test of all domains.
- **Native:** Files changes an open table, Sheets keeps both, both files are correct after a cold start; the same with a lost answer; Files ended; the lock during the save.
- **Coming back:** the other version and back again leaves every cell equal; Undo after *Use the other version* gives the own cells back, and saving them asks again; a file removed after *Keep both* can be put back.
- **Accessibility:** both versions and the question by keyboard only, in high contrast and at 2x.

## Limits

- Files counts a new label or a new name as a change of the document. Sheets then sees a conflict although the text is the same, and the person can make a copy that was not needed.
- Domain 0 has few places until table version 7 is on `main`. A full store refuses the copy; the cells stay on the screen.
- When Files gives a right again after unlocking (ADR-OPEN-DOCUMENT, condition 2, not built), it has to know that the right moved. Until that is designed, the person opens the copy again from Files.

**Rollback:** Remove the meaning of `count` in BEGIN and the choice in Sheets. The documents that were made this way are ordinary documents.
