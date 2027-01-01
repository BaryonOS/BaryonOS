# ADR-APP-QUESTIONS-20261224 — One system window asks the person what an app may have

**Status:** Accepted by Builder and Verification on 24 December 2026, as a design. Since 1 January 2027 Spreadsheets asks in this way, in #2570; "Afterwards" and the question of Photos are not built. Both readings, one of them a security reading, are readings by a second AI, not a human audit. The appearance and the words are decided in the design work, not here.

**Decision:** An app never shows its own window to choose a document or to ask for a right. It sends a request without content. The display service draws one question window for the whole system, and the person chooses: this one, something else, nothing, or later. The service that owns the data gives the right, on the one thing that was chosen. The window itself holds no right and gives none.

This extends what exists: the question of the project service (`sdk/examples/window-session/src/question.rs`) and the right on one document ([ADR-OPEN-DOCUMENT-20261222](ADR-OPEN-DOCUMENT-20261222.md)). It adds no second dialog, no kernel change and no new holder of access to all documents.

## Who does what

| Part | Task | Must not |
| --- | --- | --- |
| App | Asks for one document, to read or to read and save | Send a name, a reason or other text for the window; learn what was proposed or searched |
| Init | Recognises the app by the sender that the kernel stamps, records which process asked, applies the limits, passes the question on | Give a right; see the content of a document |
| Files | Names one proposal, shows the list after "something else", asks the volume service for the right | Answer for the person; ask for a right for an app without an open question or an opening by the person in Files itself |
| Display service | Draws the window, takes the choice | Hold a right; list documents |
| Volume service | Gives, checks and ends the right | Trust a message about who the app is |

Files stays the only app with access to all documents. The display service gets one name for one question and forgets it afterwards.

## Course of a question

1. The app sends init a request with the kind and "read" or "read and save". It contains no text. Init records the process that asked.
2. Init checks rules 1 to 3 and asks Files for one proposal: the newest document of a kind that this app can open. Files answers with a number, a revision and a name, or with "none". This is one request with one answer; init drops a late or a second answer. When Files is silent for two seconds or does not run, the window appears without a proposal. Init does not wait for it: the messages of other apps go on.
3. Init sends the display service the question: its number, the place of the app in the list of the system, the kind, the proposal, and "read" or "read and save". The display service checks rule 1 again just before it draws. The window shows the name and the icon of the app from the system, never from the app, and it shows whether the app may only read or may also save.
4. The person chooses.
   - **This one:** the app gets the right on that document and that revision. When the document has changed or is gone, the question returns without that proposal, as a new state (rule 5).
   - **Something else:** Files comes to the front and shows its own list, with the question above it. A choice there gives the right on that document. Going back returns to the question, as a new state.
   - **Nothing:** the app gets the answer "none".
   - **Later:** the app gets the same answer "none". The question stays in Notifications as a reminder without any right. Opening the reminder first brings the app to the front and then starts a new question at step 2, if the same process still runs.
5. When the volume service refuses the right, for example because two apps have rights already or the app has two documents, the window says that this document cannot be opened now and why, and the app gets "none".

## Route of a choice

| Step | What travels | Check by the receiver |
| --- | --- | --- |
| Display service to init | number of the shown state, document, revision, read or save, choice | the sender is the display service that is running; everything equals what init sent for that state; the same person is signed in, and the screen has not been locked since the question appeared. That shown state is then over, and a second answer to it does nothing. The question itself ends with a right or with "none"; after "something else" it can come back as a new state |
| Init to Files | number, app, "this one" with the document and the revision that the person saw, or "something else"; read or save | the sender is init; Files has no other open request. Files never acts on a message of the display service or of an app |
| Files to the volume service | the right for this app on this document and revision | the existing rules for a right |
| Files to init | the existing notice, or "nothing chosen" | the sender is the Files process that is running; the number is the request that init sent. After "this one" the document and the revision must equal the choice of the person; otherwise init ends the right, passes nothing on and the app gets "none" |
| Init to the app | the existing notice (VOLUME-ENDPOINT-BINDINGS, section 5.2a), or "none" | the app accepts it only from init |

The right is for the process that asked. When that process has ended, init answers nobody, tells Files to stop, and ends a right that the volume service gave in the meantime. A new process of the same app gets nothing from an old question.

Closing the window, the Escape key, locking, switching to another person, the end of the app, a lost connection and a replaced display service all count as "none". Unlocking does not bring the question back. When the display service is replaced, init first ends the open question. Numbers only go up during one start of the system, so an old number never counts again.

## Rules

1. **Who may ask.** Only an app in the fixed list of init that is marked for the kind, whose window is in front, while a person is signed in and the screen is not locked. The person must also have pressed a key or a button in that app within the last five seconds, and one press allows one question. The display service keeps that time, because it routes the input; an app cannot send or extend it. All of this is checked at the request and again just before the window is drawn, with the same lock epoch.
2. **One at a time.** The system shows one question, and an app has at most one. A question of the project service follows the same order.
3. **Pause after refusals.** Three questions in a row of one app without a right start a pause of five minutes for that app, as the project service has now. "Later" and closing count; an end that the person did not cause, such as a lock, does not. One such end counts all the same: an app that ends while its question is on the screen, because ending would otherwise be a way around the pause. The pause belongs to the app and its place in the list, not to its process, so stopping and starting does not clear it. "Later" leaves at most one reminder for each app.
4. **One answer for every refusal.** An app that is not in front, a locked screen, a question of another app and a pause all give the same answer. Only "your own question is still open" differs.
5. **Every shown state is new.** Each state of the window has its own number: the first one, one with another proposal, and one after coming back from the list. A new state starts rule 6 again.
6. **No accidental yes.** Input counts only after the first whole frame of the state was on the screen. A choice that gives something, and "something else", counts only after one second in which the person pressed no key and no button; every press starts that second again. "Nothing" and "Later" give nothing, so they count at once, and also after "this one" for as long as the right has not been given. A key that was already down and a repeated key do not count. The focus starts on the heading, so Enter or Space chooses nothing until the person moves. The list of Files after "something else" follows this rule too, with nothing selected at the start. Assistive technology chooses only under item 7 of [ADR-U04-ASSIST-RIGHTS-20261209](ADR-U04-ASSIST-RIGHTS-20261209.md).
7. **The window cannot be covered.** The display service draws it above all windows of apps, and no message of an app can close it, move the focus in it or answer it. While it is open, apps get no input. The one exception is Files, only between "something else" and the end of that list. Going from that list to another window ends the question, as "nothing". When a question closes by itself, a press that was under way, and the next one within a second, goes nowhere, so it does not land in the window below.
8. **Names are data.** A name of a document is shown between quotation marks, with steering characters replaced, as the project service has it now. A name that could not be verified is said to be so.
9. **An imitation gives nothing.** An app can draw a copy inside its own window, and a press there gives no right. What an app cannot copy lies outside its window: a real question dims the whole screen, the bar of the system and all other windows included, and stands in a fixed place with the compact mark ([BRAND](../design/BRAND.md), "Trust"). The mark alone proves nothing. The window never asks for a password, a code or a key.
10. **No answer is stored.** A right is for this document and this run of the app. "Always allow" does not exist.

## Afterwards

- The window title of the app and Haven show which document an app may use, and whether it may save. This list comes from the volume service, not from the app.
- Haven offers "Take back". The display service sends init the run of the app, the number of the document and the revision that was given, and init ends the right at the volume service. Init accepts this only from the display service that is running and only for a right in the list of the volume service; otherwise the answer is "already ended". The message has no form that gives or widens a right. Taking back needs no sign-in and no agreement of the app.
- A right that was taken back does not return by itself. The rule of ADR-OPEN-DOCUMENT that Files gives a right again after unlocking does not hold for it: init remembers it for this run of the app and tells Files. Only a new choice of the person gives a right on that document again.
- A save checks the right at every step and the revision at its beginning (VOLUME-ENDPOINT-BINDINGS, section 4.4). Taken back before the last step, the save does not happen and the stored version stays. Taken back after it, the save is complete. There is nothing in between.
- The right also ends as ADR-OPEN-DOCUMENT describes: when the app closes the document, when the document is deleted, when the app stops, and by the rule for locking there.

## The case of activation consent fits in this window

[ADR-S09-CONSENT-ROUTE-20261202](ADR-S09-CONSENT-ROUTE-20261202.md), still a proposal, describes a trusted dialog for backups. It is one more kind of question in the same window:

| Need of that dialog | Here |
| --- | --- |
| The dialog acts on the control lane, not through a broker | The kind names the service that asks. That service, and not init, gets the answer |
| Sender pin | The service accepts an answer only from the pinned sender, as in the route above |
| Session check before every decision | The first check of the route, with the values recorded when the question appeared |
| Two choices, allow first, no preselection, focus on the heading | A kind says which choices exist. Consent has no "something else", so the window shows two |
| Escape is a counted refusal; an end by a lock is not counted | Rules 3 and 6 |
| Counters for each profile and destination | They stay in that service. Rule 3 is only the limit of init for apps |
| Device names as untrusted text | Rule 8 |

**Who holds the roots.** Not this window. A small consent service holds the roots of the control lane and uses this window; item 1 of that proposal is changed accordingly, and its item 6 stays as it is. The consent service is built only when backups need it.

## Tests before a release

- **Host:** every row of the two tables of steps; every end that is not a choice; the pause; an old number; a changed revision; hostile names; a silent Files; a replaced display service; a right that is taken back twice; one answer for every refusal of rule 4.
- **Native, who may ask, each as a refused attempt:** an app that is not in front; an app without a press of the person; an app under the lock; a second app; an app that leaves the front while Files looks for a proposal; an app that stops and starts during its pause.
- **Native, no accidental yes, each as a refused attempt:** Tab and Enter typed without pause across the first second; a click at the moment the proposal changes; a key held down from before; Enter held into the list of Files; a press on an imitation of the window; a press that lands when the question closes by itself.
- **Native, false or late messages, each as a refused attempt:** an app that sends an answer itself; an app that draws, takes the focus or sends without pause while the window is open; Files that asks for a right without an open question; Files that gives a right on another document or revision than the person chose; an app that ends and starts again between question and right; the old answer after the same person locked and unlocked; a display service that stops with a question open; Files that stops after "something else".
- **Native, the right itself, each as a refused attempt:** a save with a right to read only; a right taken back before the last step of a save; a right taken back, then lock and unlock.
- **Native, as a whole route:** ask, choose, open, save, see the right in Haven, take it back, and a refused save after that.
- **Accessibility:** keyboard only, high contrast, the 2x interface, and every choice available to assistive reading.

## Limits

- An app learns that some document was chosen, and through the notice its place in the volume and its revision. The revision counts the changes of that one document. An app does not learn what else exists.
- The time until "none" tells an app something: a quick end is a lock or a stopped Files, a slow one is a person.
- An app can draw a false question inside its own window. It gives no right, but it can mislead. Rule 9 gives a visible sign, not a certainty that people notice it.
- Files can propose a wrong document. The window shows its name before anything is given, and Files can already open every document.
- Whether people understand the window within three seconds needs a trial with people. No test above shows it.
- The quiet second of rule 6 can feel slow. The design shows when the choices become active, so that nobody presses in vain.
- The first version has one kind: one document. Folders, photos, people and devices follow when a service exists that can give a right on them.

**Rollback:** Remove the request and the question. The right on one document and opening from Files work as before, and nothing about a question is stored on disk.
