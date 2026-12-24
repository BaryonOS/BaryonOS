# ADR-OPEN-DOCUMENT-20261222 — A document opens in another app through a right on that one document

**Status:** Proposed by Builder on 22 December 2026, together with its implementation. On 23 December 2026 two readers approved the rules of the volume service and the wiring in the kernel and in init, one of them in a separate security review. After these reviews two points of the security review were repaired (what happens when Files or an app stops) and the document apps moved to the endpoint of init (condition 4); these changes still need a review. The profile `native-window-session-apps` connects Sheets to the volume service, and a test profile runs the negative tests of condition 3 in a virtual machine, without the two restarts. Since the addition of 23 December 2026 below, Files gives the right for Sheets.

**Decision:** Files stays the only app with access to all documents. When a person opens a document in another app, the volume service gives that app a temporary right on that one document, and the app then reads and saves it directly at the volume service. The app cannot list, find, rename or delete documents.

## Why this route

The other route was that Files reads the document and passes the content on, and saves for the app as well. Then every save depends on Files, Files must keep the content of other apps in its memory, and a crash of Files loses work in another app. With a right in the volume service, the existing rules for saving also hold for the app: a save is complete or did not happen, and a save on top of a newer version is refused.

## The right

- A right is on one document in the person's document domain, to read or to read and save. Since 24 December 2026 an app can hold two for a short time (Builder's decision on issue 1800): the document that it is working on and the next one. It saves the first, ends that right itself and then opens the next. A third is refused, and Files says that the app cannot open another file now. Unsaved work therefore never depends on Files. A request to end a right names the document and the revision that was given.
- The volume service recognises the app by the sender that the kernel stamps on each message, never by something the app sends. The app receives no secret that it could pass on.
- Settings and protected projects cannot be opened this way. Protected projects in other apps need their own decision, see [ADR-BYUF-PROJECT-SERVICE-20261222](ADR-BYUF-PROJECT-SERVICE-20261222.md).
- A save keeps the stored name. The service refuses another name; renaming stays with Files.
- The app does not see older versions of the document.
- The right ends when the app closes the document or has saved it to open another one, when the document is deleted, and when the app or the volume service stops. A lock of the screen does not end it yet; that is condition 2 of the release.

The exact rules are in [VOLUME-ENDPOINT-BINDINGS](../implementation/VOLUME-ENDPOINT-BINDINGS.md), sections 3.4 and 4.4.

## Product choices

- **One product profile.** The apps become part of `native-window-session-net`, and `native-window-session-apps` disappears, so the fault and test profiles test what is released. The apps must first stop using the processor when idle. A test profile that would exceed 16 processes leaves the apps out and says so.
- **The image viewer** stays out of the product until a person can bring a picture into Files.
- **Closing** ends the app and its rights. A person can open an ended app again; that is separate work and replaces the earlier choice to hide the window.
- **A name that ends in `.csv`** stays a plain file, also when new documents become protected projects by default.

## Addition of 23 December 2026: how the app hears it

Files asks the volume service for the right and then tells init which document it is. Init accepts this only from the Files process that is running and passes it to the app; it adds no request to the volume service. The notice itself gives no access, because the service checks every request. Builder chose this route over a message of the service to the app and over a direct link between Files and the app. The form is in [VOLUME-ENDPOINT-BINDINGS](../implementation/VOLUME-ENDPOINT-BINDINGS.md), section 5.2a.

Opening an ended app again is not built yet: until then Sheets opens nothing until the next start, and Files says so. Since 24 December 2026 the window of the app comes to the front when a document opens and when the app refuses a shutdown for unsaved work: init asks the display service, which does it only while Files is in front or has ended and nothing covers the windows. A question from a shutdown under the lock appears after the sign-in. The code limit of Files grows from 176 to 192 KiB, which Builder approved on 23 December 2026.

## Conditions for the release

1. The independent security review of the service rules and of the wiring in the kernel is complete, including the repairs made after the first two reviews (#1703). Files gives the right in the product image since the addition of 23 December 2026, so this review must be done before the release.
2. **Locking.** As soon as sign-in is wired, init decides about locking and ends the rights itself at that moment. The display service sends no notice for it. Only Files can give a right, so init does not renew it: when the same person unlocks, Files gives the right again for the document that is still open in the app, and that person continues without opening it again. Another person gets no right.
3. The negative tests also run in the native image: another document, an ended right, a restart of the app and a restart of the volume service.
4. Document apps send to the volume service on the endpoint of init, and the service tells them apart by the sender that the kernel stamps. This is safe only because the kernel keeps a place in the queue for each sender ([ADR-QUEUE-SHARE-20261223](ADR-QUEUE-SHARE-20261223.md)); without that rule the apps need an endpoint of their own again. The volume service then uses three of its four endpoints, so an image with document apps has room for one more client, such as the project service. A native test shows that an app that keeps sending cannot stop init from closing the volume at shutdown, within two seconds.
5. Init waits a limited time for the end of a right and for the closing of the volume, and ends the right of an app that has ended.

## Limits

- Files and an app cannot save at the same moment. A save that Files starts takes the place of an unfinished save of the app, which must then start again. An app waits while Files is saving.
- When Files or an app stops, init reports it once. The service then drops the unfinished save of that process and accepts nothing more from Files, or gives that app no new right. Only a restart of the system changes that.
- The end of Files does not end a right. After init has closed the volume an app with a right can still read its document; it can no longer save.
- When the document changed in the meantime, the app gets a conflict. What the person then sees is part of the work on each app.
- In Files a label, a collection, a new name or the removal of older versions also raises the revision of a document. An app that has the document open then reports a conflict although the text is the same. Nothing is lost.
- The volume keeps two older versions of a document. An app that may save can push these out by saving several times, as Files can.
- A right does not protect against an app that misuses the document it was given. That app has no network right.
- The service has room for two apps with rights.
- An app can save only while room for one largest document (64 KiB) stays free for Files. The document domain holds 160 KiB, older versions included, so an app can no longer save when more than 96 KiB would be in use. Files can still save, and can make room.
- One app can keep another from saving, by not finishing a save. This lasts until Files saves or until the right of the first app ends; its right ends when it stops. By sending without pause an app can slow the other down, but not keep it out.
- An app can also slow init down in this way. At most 15 requests of apps are answered before a request of init, so a right can end and the volume can close that much later. The time depends on the disk.
- An app can learn how full the document domain is, because a save is refused when it does not fit, and that another save is running. This is accepted. It does not learn when the document was last changed, its labels, its kind or its collection.

**Rollback:** Remove the binding and the calls that give and end a right. Nothing about it is stored on disk, so no document or volume changes, and older images read every document that was saved this way.
