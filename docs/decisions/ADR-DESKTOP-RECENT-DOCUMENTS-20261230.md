# ADR-DESKTOP-RECENT-DOCUMENTS-20261230 — The desktop shows six document names while the computer has one account

**Status:** Accepted by the project owner on 30 December 2026, as a design. The proposal had two readings by a second AI, not a human audit. It is built under issue #2409, which holds the message format.

**Decision:** While the computer has exactly one account, Files may send the desktop the names of at most six documents, the last changed ones, and the desktop may ask Files to open one of them. The desktop receives no right on a document. Any wider connection between the desktop and documents stays on hold.

## What the desktop gets

- At most six lines, each with a name of bounded length and a number that is valid only in that list. No content, path, document key or right to read.
- The possibility to let Files open one of these six and bring it to the front. A misused desktop can do this without a click of the person. The display service draws every window, so a misused one can then also see the text that Files shows of that document. The display service also passes on all input, so a misused one can probably do this today as well. New are the six names without a visible Files window, and a direct way to open these documents.
- No date and no "last opened": the store keeps only an order of change.

The volume service and the kernel do not change. Files gets no `AUTH_QUERY` right, no user and no session number. From a request for a new list Files can conclude that the desktop is in view again, and so sometimes that the screen was unlocked. The owner accepted this signal.

## Rules

1. The existing connection between Files and the display service is used. A message with another sender, from an earlier process or with an old list number is refused.
2. When the screen locks, it is covered at once and waits for no service. The desktop clears the names at that moment and takes no list until it is in view again.
3. After unlocking the list is empty until Files sends a new one. The same holds when Files has ended.
4. The desktop brings Files to the front only on an answer to a click made after the last unlock.
5. The number of accounts is the total in the account list that the authentication service already sends to the screen. Not exactly one, unknown or not read means no names.
6. Names never appear on the lock screen. A setting turns them off.
7. Names are drawn as plain text and never interpreted.
8. A document that is recognised as a protected project never gives a name. Projects have their own storage domain and object numbers (`PROJECT_DOMAIN`), and Files takes the six names only from the list of ordinary documents. A project file can also lie among those as ordinary bytes, for example after a copy. So before Files sends a name, it reads the start of that revision and leaves the document out when the project signature is there (`refuse_project` in `sdk/document-session/src/volume.rs`, the first eight bytes). A copy with damaged first bytes, or a project inside another file, looks like an ordinary document and is not recognised. A document that cannot be read, or whose revision has changed since, is unknown and is left out too. The cost for each new list is one short read for each ordinary document, for its order of change, and one for the first bytes of each document until six names are taken. With the eight documents that Files can hold, that is at most sixteen.

## Limits accepted with this decision

- A click from just before the lock can still make Files open that document while the screen is locked. After unlocking it can be open in Files. The earlier requirement that nothing from before a lock is prepared does not apply to this one action, with one account. Files refuses to open another document over unsaved text.
- Clearing depends on the display service alone, not also on the kernel.
- The lock clears the names in the desktop. Files keeps its open document and its own list of names through a lock, as it did before this decision.

## Exception to an earlier decision

[ADR-APP-QUESTIONS-20261224](ADR-APP-QUESTIONS-20261224.md) says that the display service must not list documents, and that Files never acts on a message of the display service. For these six names, and for opening one of them, this decision is an exception to both rules. For questions of apps they stay as they are.

## Before a second account

The rules above are not enough for two people. Before the computer can have a second account, the names need a connection that the kernel makes for each signed-in person and closes at the lock, so that waiting messages disappear with it, and Files must be bound to one person. That is a separate decision.

## Tests

These cases have a test: a list that arrives while the screen locks; a waiting click; a late answer; Files restarted; a foreign sender; names that are too long or hold unusual characters; zero and two accounts; a protected project, project bytes in an ordinary document, and a document that cannot be read: none of these three gives a name.

**Rollback:** Remove the messages and the list. The desktop then shows apps as before. Nothing about the list is stored on disk.
