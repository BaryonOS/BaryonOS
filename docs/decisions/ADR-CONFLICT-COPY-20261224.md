# ADR-CONFLICT-COPY-20261224 — A document app keeps both versions without a right to create files

**Status:** Proposed on 24 December 2026. The service part is built and tested on the host; Sheets does not use it yet. A first security reading by a second AI asked for changes; this text holds them, and the second reading had no more objections. The code needs its own reading.

**Decision:** When a document changed while an app had it open, the volume service itself can store the content of the app as a second document. The service chooses the place and the name, does it only at a real conflict, and moves the right of the app to the new document. The app never gets a right to create, name or list documents.

**Builds on:** [ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md) and [VOLUME-ENDPOINT-BINDINGS](../implementation/VOLUME-ENDPOINT-BINDINGS.md), sections 3.4 and 4.4.

## Problem

Sheets has a right on one document. When Files or another app saves that document in the meantime, the save of Sheets is refused. The person then has two choices: keep the cells on the screen without a way to store them, or read the stored version and lose them. Files offers "keep both", because Files may use every document. Sheets may not, and must not get that authority for this.

[The vision](../design/FUTURE-VISION-2026-2051.md) asks for the consequence before the decision (principle 3) and for tools that work only within the authority they were given (principle 4). A forced loss of work fails the first; a right to create files in general fails the second.

## The operation

BEGIN gets a second meaning when `count` is 2 (`BESIDE`). `count` is 0 in every BEGIN today. The COMMIT of that upload holds the same value, so that neither side can take one kind of save for the other; 1 is `REPLACE` there. The object and the revision in the request are those of the document of the right, the source; the name must be empty. The write goes to another place, the target. The staged upload holds both: the source with the right, to compare with each request, and the target with the revision that its place had at BEGIN, to check before the write.

| Step | What the service does |
| --- | --- |
| BEGIN with `BESIDE` | Checks the conditions below, takes the lowest free place of domain 0 as target and stages the upload, tagged with the right. The answer holds the number of that place. Nothing is stored yet |
| APPEND, ABORT | As today, with the source as object |
| COMMIT | Checks the conditions again, checks the target against its expected revision and never the source, chooses the name, and stores the new document in one step. Only after that the right moves to it |

**A free place** has no document and no older versions. A deleted document keeps its content as an older version until it is purged, so that its place can be restored; such a place is not free. A purged place keeps its revision number, so the first revision of the copy is not always 1. The right takes the revision from the stored entry.

Conditions, all checked by the service at BEGIN. COMMIT checks the right and the free place again. It does not have to check the conflict and the space again: revisions only rise, so a conflict cannot disappear, and the upload has its space.

1. The app has a right to save on the source, and the source is present.
2. **There is a real conflict:** somebody else changed the source since the right was given or since the last own save under it. The service keeps the revision of that moment in a field of its own in the right; the request cannot supply it, and reading a newer version does not change it, and neither does Files giving the right again while the app still has it: opening the document again from Files must not take away the choice to keep both. An app that saves by itself never causes a conflict.
3. The limits of 4.4 hold: a free place exists (`Full`), and the largest document of Files still fits afterwards (`Quota`).
4. At COMMIT the target is still free and has the revision of BEGIN. Otherwise the answer is `Stale` and nothing is stored.

When condition 2 fails, the answer is `Invalid`, also when the request names the revision that is stored: the app can then save as usual. Without a right it is `Access`, as for every other request. Only a right on one document (`Binding::Object`) can use `BESIDE`. Files (`Full`), a right to create one file (`CreateOnly`) and a right to read (`ReadOnly`) get `Access`, and no upload of theirs ends by it.

**The right after the move** names the new document, but keeps the document and the revision that Files gave as its identity. Files ends a right by that pair, and does not know that the right moved. END_GRANT therefore matches the identity, or the document that the right names now together with the revision of the copy at the move or a later one: an app that lost the answer reads the copy later, perhaps after Files changed it. An earlier revision ends nothing. A right that Files gives on the copy replaces the moved one and is ended only by its own revision. The document that the right names now goes first, because Files can give the first document again under the same name. Otherwise the right would stay after Files ended it, and would keep one of the two places.

**The name.** At COMMIT the service takes the name of the source and puts a number before the extension: `Budget (2).csv`, or the first higher number that no document of domain 0 has at that moment. When the name becomes too long, the part before the number is shortened at a character boundary. A number needs no translation. The app sends no name, so it cannot place text in Files. It reads the chosen name with STAT after the move.

## What an app can do with it

- **One document for each change by someone else.** After COMMIT the right is on a document that only this app has, so there is no second conflict until Files or another app with a right on it changes it. Two apps together do not get further: a copy costs its maker the right on the source. An app cannot fill the store with copies.
- **No other document changes.** The first document keeps its content, name, labels, revision and history. The new one starts without labels, kind, collection and older versions.
- **What it learns.** The number of a place that was free, which is close to what `Quota` tells today. After a stored copy also whether names with the same beginning exist, through the number in the name; that is new and small, and it is accepted here. A place where a document was deleted for good counts its revisions on, so the first revision of the copy tells about how often that earlier document changed; its dates are not told. BEGIN does not tell the name, so an app cannot follow other names by asking again and again.
- **No right on two documents instead of one.** The right moves and does not multiply; the limit of two rights for an app stays. Files can give the first document again afterwards. That is a new right with its own end, and the right on the second document stays, so the person can have both open.

## When something fails

- **Power cut or failed write:** the new document exists completely or not at all. The first is never written.
- **Uncertain COMMIT:** as today the service instance closes, and all rights end with it. Sheets keeps the cells and asks to open the document again.
- **COMMIT stored, answer lost:** the app asks STAT for the place that BEGIN named. `Ok` means that the right moved and the copy is stored. On `Access` it asks STAT for the source: `Ok` there means that nothing was stored. `Access` for both means that the right has ended, and the app says that it does not know whether the copy was stored. The app does not send the copy a second time before it knows.
- **An older service** does not know `BESIDE`. Its answer is `Invalid`, the same as without a conflict, so Sheets cannot tell the two apart. It shows the choices of today in both cases.
- **Files takes the upload away** with a save of its own: the next APPEND gives `Access`, the right stays on the first document, and the person can choose again.

## What the person sees

At a conflict the person can look at both versions before choosing, and can come back from every choice.

- **See both.** *Show the other version* puts the stored table in the same window, to read only, with a title that says which version it is. The same button goes back to the own cells, which stay in memory unchanged. This needs no wider right: the app may already read the present version. Cells that differ are marked with a sign and a text, not with colour alone. All pieces of the other version are read under one revision; at `Stale` the reading starts again, so parts of two versions are never mixed.
- **Keep both** is the first choice, because it loses nothing. *Later* has the focus, so that somebody who types on chooses nothing. The question names the result before the choice: *Your table is saved as a second file; the changed file stays as it is.* Afterwards the title of the window shows the new name, and the status line says that both files are in Files.
- **Use the other version** puts the stored table in place of the own cells as one step that Undo takes back. It takes the version that was shown; when there is a newer one by then, it says so and shows that one first. Undo brings back the cells together with the revision that they were based on, so the next save gets `Stale` and asks again. Bringing back only the cells would silently replace the change of the other. When the person saved in between, that own save is the newest version and Undo leads to an ordinary save: the version of the other is then among the older versions in Files, for as long as those last.
- **Later** closes the question. The cells stay on the screen and are not saved.
- **The right ends while the person looks at the other version**, because the document was deleted or the right was taken back. The own cells are still there.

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

- **Host, refused:** without a right; with a right to read only; without a conflict; after an own save, with the revision of before that save; a second copy directly after the first; a deleted document; no free place; too little space for Files; COMMIT after the right was given again; `BESIDE` from `Full`, `ReadOnly` and `CreateOnly`; `BESIDE` with a name; a target whose purged place was purged again between BEGIN and COMMIT, which raises its revision; an app that names the new place itself before COMMIT, and the first document after it.
- **Host, result:** the first document is byte for byte the same, with its labels and history; the name, also for long names, names with other scripts, names without an extension and `(2)` that exists; the right of another app does not move; a place with a deleted document that can come back is never the target, and that document still comes back; a purged place, with a first revision above 1; another document that got the expected name between BEGIN and COMMIT; END_GRANT of Files after the move ends the right and frees its place.
- **Host, faults:** a power cut at every write, a failed write and a failed flush at every place, and the random test of all domains.
- **Native:** Files changes an open table, Sheets keeps both, both files are correct after a cold start; the same with a lost answer; Files ended; the lock during the save.
- **Coming back:** the other version and back again leaves every cell equal; Undo after *Use the other version* gives the own cells back, and the save after it gets `Stale` and asks again; the same after a save in between; the document changes again while the other version is on the screen; the right ends at that moment and the own cells remain; a file removed after *Keep both* can be put back.
- **Accessibility:** both versions and the question by keyboard only, in high contrast and at 2x.

## Limits

- Files counts a new label or a new name as a change of the document. Sheets then sees a conflict although the text is the same, and the person can make a copy that was not needed.
- Domain 0 has few places until table version 7 is on `main`. A full store refuses the copy; the cells stay on the screen.
- When somebody deletes the document while it is open in Sheets, the right ends. Then this operation cannot help and the cells cannot be stored. They stay on the screen.
- When all rights ended, for example at a lock, a new right starts at the version that is stored then. The service then no longer knows of a conflict from before and refuses the copy; the cells stay on the screen.
- A lost answer and a lock together: a new right on the first document then says nothing about the copy. Sheets shows the conflict, although the copy can exist; Files shows it.
- Undo goes back to the cells of one replaced version, the last one, and not past changes that the history forgot. Closing asks while such cells are left.
- *Show the other version* compares cell by cell. After an inserted row every later row is marked.
- When Files gives a right again after unlocking (ADR-OPEN-DOCUMENT, condition 2, not built), it has to know that the right moved. Until that is designed, the person opens the copy again from Files.

**Rollback:** Remove the meaning of `count` in BEGIN and the choice in Sheets. The documents that were made this way are ordinary documents.
