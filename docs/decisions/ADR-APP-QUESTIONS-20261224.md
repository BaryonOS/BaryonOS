# ADR-APP-QUESTIONS-20261224 — One system window asks the person what an app may have

**Status:** Draft of 24 December 2026, for reading by Builder and Verification. Nothing of it is built. The appearance and the words are decided in the design work, not here.

**Decision:** An app never shows its own window to choose a document or to ask for a right. It sends a request without content. The display service draws one question window for the whole system, and the person chooses: this one, something else, nothing, or later. The service that owns the data gives the right, on the one thing that was chosen. The window itself holds no right and gives none.

This extends what exists: the question of the project service (`sdk/examples/window-session/src/question.rs`) and the right on one document ([ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md)). It adds no second dialog, no kernel change and no new holder of access to all documents.

## Who does what

| Part | Task | Must not |
| --- | --- | --- |
| App | Asks for one document, to read or to read and save | Send a name, a reason or other text for the window; learn what was proposed or searched |
| Init | Recognises the app by the sender that the kernel stamps, applies the limits, passes the question on | Give a right; see the content of a document |
| Files | Names one proposal, shows the list after "something else", asks the volume service for the right | Answer for the person |
| Display service | Draws the window, takes the choice | Hold a right; list documents |
| Volume service | Gives, checks and ends the right | Trust a message about who the app is |

Files stays the only app with access to all documents. The display service gets one name for one question and forgets it afterwards.

## Course of a question

1. The app sends init a request with the kind and "read" or "read and save". It contains no text.
2. Init checks the limits below and asks Files for one proposal: the newest document of a kind that this app can open. Files answers with a number, a revision and a name, or with "none".
3. Init sends the display service the question: its number, the place of the app in the list of the system, the kind and the proposal. The window takes the name and the icon of the app from the system, never from the app.
4. The person chooses.
   - **This one:** Files asks the volume service for the right on that document and that revision. When the document has changed or is gone, the question returns without that proposal.
   - **Something else:** Files comes to the front and shows its own list, with the question above it. A choice there gives the right on that document. Going back returns to the question.
   - **Nothing:** the app gets the answer "none".
   - **Later:** the app gets the same answer "none". The question stays in Notifications as a reminder without any right. Opening it starts a new question at step 2, if the app still runs.
5. After a right was given, the app hears it through the existing notice (VOLUME-ENDPOINT-BINDINGS, section 5.2a).

Closing the window, the Escape key, locking, switching to another person, the end of the app and a lost connection all count as "none". Only a choice of the person gives a right. The app cannot tell "nothing", "later" and the other ends apart.

## Rules

1. **Who may ask.** Only an app in the fixed list of init that is marked for the kind, whose window is in front, while a person is signed in and the screen is not locked. Init refuses every other request without a window.
2. **One at a time.** The system shows one question, and an app has at most one. A second request of the same app gets the answer that one is open. A request of another app is refused and may be repeated after the first has ended. A question of the project service follows the same order.
3. **Pause after refusals.** Three questions in a row of one app without a right start a pause of five minutes for that app, as the project service has now. "Later" and closing count. An end that the person did not cause, such as a lock, does not count.
4. **No accidental yes.** Input counts only after the first whole frame of the question was on the screen. "This one" counts only one second after that. A key that was already down and a repeated key do not count. The focus starts on the heading, so Enter or Space chooses nothing until the person moves.
5. **The window cannot be covered.** The display service draws it above all windows of apps, and no message of an app can close it, move the focus in it or answer it. While it is open, apps get no keyboard or pointer input.
6. **Names are data.** A name of a document is shown between quotation marks, with steering characters replaced, as the project service has it now. A name that could not be verified is said to be so.
7. **An answer belongs to one question.** Every answer carries the number of the question. Init accepts it only from the display service that is running, only for the open question and only when the same person is still signed in. An answer that comes late does nothing.
8. **No answer is stored.** A right is for this document and this run of the app. "Always allow" does not exist.

## Afterwards

- The window title of the app and Haven show which document an app may use, and whether it may save. This list comes from the volume service, not from the app.
- Haven offers "Take back". The display service asks init, and init ends the right at the volume service. Taking back needs no sign-in and no agreement of the app.
- The right also ends as ADR-OPEN-DOCUMENT describes: when the app closes the document, when the document is deleted, when the app stops, and by the rule for locking there.

## The case of activation consent fits in this window

[ADR-S09-CONSENT-ROUTE-20261202](ADR-S09-CONSENT-ROUTE-20261202.md), still a proposal, describes a trusted dialog for backups. It is one more kind of question in the same window:

| Need of that dialog | Here |
| --- | --- |
| The dialog acts on the control lane, not through a broker | The kind names the service that asks. That service, and not init, gets the answer |
| Sender pin | The service accepts an answer only from the pinned sender, as for rule 7 |
| Session check before every decision | Rule 7, with the values recorded when the question appeared |
| Two choices, allow first, no preselection, focus on the heading | A kind says which choices exist. Consent has no "something else", so the window shows two |
| Escape is a counted refusal; an end by a lock is not counted | Rules 3 and 4 |
| Counters for each profile and destination | They stay in that service. Rule 3 is only the limit of init for apps |
| Device names as untrusted text | Rule 6 |

**Open:** that proposal lets the dialog hold the roots of the control lane, while the window here holds nothing. Either a small consent service holds them and uses this window, or the two texts must change. Builder decides this together with the owners of that proposal.

## Tests before a release

- Host: every row of "Course of a question"; every end that is not a choice; the pause; an old number; a changed revision; hostile names.
- Native, each as a refused attempt: an app that is not in front asks; an app asks while the screen is locked; a second app asks; an app sends an answer itself; an app draws, takes the focus or sends without pause while the window is open; a key held down from before; an app that stops while its question is open; Files that stops after "something else".
- Native, as a whole route: ask, choose, open, save, see the right in Haven, take it back, and a refused save after that.
- Accessibility: keyboard only, high contrast, the 2x interface, and every choice available to assistive reading.

## Limits

- An app learns that some document was chosen, and through the notice which one. It does not learn what else exists.
- Files can propose a wrong document. The window shows its name before anything is given, and Files can already open every document.
- Whether people understand the window within three seconds needs a trial with people. No test above shows it.
- The first version has one kind: one document. Folders, photos, people and devices follow when a service exists that can give a right on them.

**Rollback:** Remove the request and the question. The right on one document and opening from Files work as before, and nothing about a question is stored on disk.
