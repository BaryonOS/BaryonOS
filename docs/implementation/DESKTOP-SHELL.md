# Desktop, taskbar and search — design

Original design: 30 October 2026 (ADR-058). Status as of 9 November 2026:
**design** (§§1–5); **host-rendered implementation** (§7, `ui/graphics` and
`ui/native`, PR #214). There is no new native QEMU evidence for the Horizon
appearance and no measured usability study. The accepted progress remains
**39/100**; no additional criterion is accepted by this change.
Design source: [DECISIONS.md](../DECISIONS.md), ADR-058.
Sign-in and users: [PROFILES-AND-USERS.md](PROFILES-AND-USERS.md).

## 1. Goal

Anyone who knows Windows, macOS or a common Linux desktop can use Nieuw OS
right away: start apps, search, arrange windows, find files again,
change settings and shut down, without explanation. On top of that Nieuw OS offers
things that familiar platforms do not offer this way by default (§4). Those additions
must never replace or get in the way of the familiar path.

Rules:

- **Familiar first.** A standard action uses the place, the gesture and
  the shortcut that consumers expect.
- **Own house style.** No copied icons, images, fonts,
  brand names or trade dress. The existing Materiaal tokens (mineral
  background, deep green tones, clear typography) are the starting point.
- **Rights remain rights.** A trusted-looking window or a familiar
  place grants no capability. Permission dialogs are drawn by the trusted
  shell in a layer that apps cannot draw over. Password, PIN
  and administrator password are entered only on a surface of the
  session service, reached via the lock screen or Ctrl+Alt+Delete; the
  shell and apps never receive those keystrokes
  ([PROFILES-AND-USERS.md](PROFILES-AND-USERS.md) §4, invariant 8). An app
  can imitate pixels; that is why the system never asks for a
  secret outside that route.

## 2. Components and chosen conventions

| Component | Behaviour | Choice where platforms differ |
|---|---|---|
| Desktop | Background; optional shortcuts; right-click: new document, change background, display settings | Empty desktop with only a background by default |
| Orbit (dock) | Zenit button (own horizon brand mark, no "Start"), Signaal (search), pinned and open apps with indicator, system tray, clock/date, notifications | Compact floating capsule at the bottom, centered; the location stays familiar |
| Zenit (launcher) | Search field at the top (typing directly searches), pinned apps, all apps, recent files, user and power menu | Opens with the OS key or the brand mark in Orbit |
| Search | Apps, settings and own files, indexed locally; results appear directly while typing. A result opens its place and never runs it: Lock, Shut down and Restart open Session | No internet search by default; only if the user turns it on and chooses a search service |
| Windows | Title bar with minimize, maximize and close; dragging; resizing via the edges; double-click on the title bar maximizes | Buttons on the right |
| Window arranging | Dragging to an edge or corner, or OS key+arrow, puts the window in a half or quarter | — |
| Switching | Alt+Tab with thumbnails; click on a taskbar button | — |
| System tray | Network, sound, battery, privacy indicator (§4); click opens quick settings (Wi-Fi, volume, brightness, do not disturb) | Built: a Quick controls button beside the clock, also Super+S. It opens the pinned settings and Notifications; a new person sees theme, text size, reduced motion and the screen timer, and nothing is stored until they choose. Network, volume, brightness and do not disturb are not there yet |
| Notifications | Notification center from clock/date; do not disturb | A new message in the header fades in for at most 140 ms; only with Reduce motion off does it also come a short way down, in 220 ms. When frames come too late it is there at once |
| Files | Files app with sidebar (Recent, Desktop, Documents, Pictures, Downloads, NAS/devices) and address bar; Materiaal provides history, rights and storage status | Known folders as fixed entry points |
| Settings | Categories: System, Devices, Network and internet, Personalization, Apps, Accounts, Time and language, Accessibility, Privacy and security, Update | Search field in Settings |
| Recycle bin | Deleting goes to the recycle bin first; emptying it is permanent | — |
| Screenshot | Print Screen and OS key+Shift+S | — |

### Default keyboard shortcuts

| Key | Action |
|---|---|
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+S, Ctrl+A, Ctrl+F, Ctrl+P | Save, select all, find, print |
| Alt+Tab, Alt+F4 | Switch, close window |
| OS key | Zenit with Signaal |
| OS key+E / +I / +L / +D | Files / Settings / lock / show desktop |
| Ctrl+Alt+Delete | Trusted system screen (lock, switch, sign out, task manager) |
| Ctrl+Shift+Esc | Task manager |

"OS key" means the key with the logo, also called the Super
key. On Mac keyboards Cmd serves as the OS key.

## 3. Current native base and what is missing

| Exists (native, tested in QEMU) | Missing for this shell |
|---|---|
| Ring-3 compositor with one assigned surface for one app, focus and tile blit ([NATIVE-COMPOSITOR.md](NATIVE-COMPOSITOR.md)) | Multiple clients and surfaces, window management (move, resize, stack, arrange), a protected system layer, taskbar and start menu as trusted shell |
| Native input service with PS/2 source and focus route via the compositor ([NATIVE-INPUT-DAEMON.md](NATIVE-INPUT-DAEMON.md)) | Visible mouse pointer, interrupt-driven input, shortcut handling by the shell, secure attention sequence to the session service |
| Materiaal and document session ([NATIVE-MATERIAAL.md](NATIVE-MATERIAAL.md)) | Files app with folder view, search index |
| Multiple ring-3 processes ([K05](K05-PROCESS-MANAGEMENT.md)) | Generic starting/stopping of apps from the start menu (FR-K02, FR-A rows) |
| UEFI framebuffer, fixed 800×600 ([DISPLAY-INPUT-NATIVE-PROBE.md](DISPLAY-INPUT-NATIVE-PROBE.md)) | Higher resolutions, scale factor, a graphics driver |

## 4. Better than familiar (additions)

These additions come on top of §2, never in place of it:

- **Local assistant in search:** questions about self-chosen files,
  entirely on the device without network right (FR-L01/L02).
- **Privacy indicator:** the system tray shows which app is currently using network,
  microphone, camera or location; one click shows or revokes the right.
- **Clear permission dialogs:** who, what, for how long, in plain language,
  drawn by the trusted shell.
- **History for every file:** restore earlier versions from the
  Files app (Materiaal revisions).
- **Continue working on a second own device** via the own NAS.
- **Finish:** smooth, short animations that can be turned off; no waiting for
  screens that visibly build up.

## 5. Steps

Each step is only done with native QEMU evidence, including failure cases. A
browser mock or screen design is product evidence, not system evidence.

| Step | Result | Depends on | Acceptance |
|---|---|---|---|
| D0 | Controls usable (= step 0 of PROFILES-AND-USERS): pointer, keyboard, complete frames, IRQ input | Compositor, input | See there |
| D1 | Screen design in own house style for desktop, taskbar, start menu, windows, lock and sign-in screen; clickable prototype, labelled as simulation | ADR-058 | Task trial with people who are not administrators: start an app, find a file again, arrange a window, shut down without explanation |
| D2 | Multiple clients and surfaces in the compositor; window management: title bar, move, resize, stack, arrange, Alt+Tab | D0 | Two apps at once; focus, overlap and closing; an app cannot move or draw over another window |
| D3 | Taskbar, start menu and power menu as trusted shell; starting apps from the menu | D2, generic process management | Starting, closing, crash of an app leaves the shell standing; crash of the shell recovers without session loss |
| D4 | Search across apps, settings and own files, locally | D3, catalog, PROFILES-AND-USERS step 3 | Only files of the signed-in user; no network traffic without explicit choice |
| D5 | Files app and Settings app | D3, PROFILES-AND-USERS steps 2 and 6 | FR-U and FR-S03 acceptance |
| D6 | Higher resolution and scale, then graphics driver | Driver work | Separate contracts |

### 5.1 Boundaries between apps, the shell and the system services

The [assessment of 97 future concepts](../design/future-concepts.json) found six
choices that later features share. These rules fix them now. Each rule is built
when its part is changed for another reason. None of them is a reason for a
separate project.

| Subject | Rule | Present base |
|---|---|---|
| Object of a window | An app reports the object identity of the open document to the shell, on its own app link and not in the frozen SUR1 protocol. The report is a claim. The shell takes the name and the state from the storage service, and only after that service confirms that the app has access. No app can read the object of another window. The relation ends with the session, except for the resumption that [LC-07](../decisions/ADR-SYSTEM-LIFECYCLE-20261222.md) allows. | The shell shows app names only |
| Versions, access and source | The volume service and the project service are the only stores of versions and access. An app keeps no versions of its own. The undo steps of an open draft stay in the app. When a version names the app that wrote it, the service takes that name from the kernel-stamped sender, never from text of the app. | `Version` in `services/volume` with revision and source revision; the project service |
| Functions of an app | An app has one list of its functions. An entry has a stable identity, a name, the kind of object, the effect (reads, changes, removes, leaves the device), the way back and the reason when it is not available. Menu, keys, search and assistive technology use this list. The list grants nothing: a function that starts from it is user input under INV-2 and INV-5 of the [accessibility broker](U04-ACCESSIBILITY-BROKER.md). | `ShellCommand` of the shell; `SemanticNode` actions |
| Paste, drag and temporary holding | ADR-062 applies to all three: one action on a trusted surface gives one object or selection to one app, once. The user can withdraw it until delivery. The app interface has no general right to the clipboard or to files. | CLP1; the policy model in `sdk/task-grant-core` |
| Records of the system | Recovery, updates and decisions about access use the record types of `crates/system-journal`. There is no second log. An entry has no content, no file name and no text of an app. For access, only the decision is recorded (given, refused, withdrawn), not each use, because a list of uses is a behaviour record. | `crates/system-journal` |
| Settings | A stored setting keeps its origin (default, user, automatic adjustment) and an optional end. At the end the previous value returns. The settings service has the only timer for this. When the clock is not reliable, the end counts as reached at the next start, unless the temporary value is the stricter one: that value stays until the clock is reliable. A setting cannot lower the Security Floor, also not temporarily. | `sdk/settings-core`, schema 13: values only |

Schema 6 adds the language in a byte that was zero until then. It needs no
migration: older records read as "no choice", and a record without a language is
still written in its older schema. The record keeps this form until a setting
needs an origin or an end. The migration to a next schema then adds both at once.

**Time zone.** The clock of the computer is read as universal time (UTC). The clock and
the date on the screen show the time of the zone in Settings, Time and language.
Until somebody chooses a zone, the language that was chosen decides: Dutch gives the time of
Berlin and Paris, English gives universal time. The language says
nothing certain about the place, so that zone is an assumption. Summer time follows
from the date, by the rules in a table that the build has from the IANA Time Zone
Database (`sdk/settings-core/src/zones.rs`). New rules arrive with a system update; the
system reads no time zone file. There are five choices: universal time,
the Azores, Lisbon and London, Berlin and Paris, and Athens and Helsinki; other
places need a list on a page of its own. Schema 8 keeps the choice in seven bits
that were zero. Schema 10 can hold any of the 419 places of the table, by number;
Settings cannot choose those yet. "Restore defaults" keeps the zone, as it keeps the language. The
zone is for display only: no lock, permission or certificate uses it.

**Correction of the clock.** Some computers keep local time in their clock, not
universal time, mostly because another system set it. Schema 11 can hold a correction for
the shown time, from fourteen hours back to fourteen hours ahead in steps of a quarter
hour. It describes the computer, so Undo leaves it alone. The settings service stores it
and sends it with each answer; the desktop does not ask for it or use it yet. As with the
zone, no lock, permission or certificate uses it.

**Keyboard layout.** Schema 12 can hold the number of the keyboard layout, from the list in
`crates/ui-core`. It describes the computer, so Undo leaves it alone. A number that this
system does not know stays stored and gives US English; it never makes the record damaged.
Every later schema keeps it in the same place, so after a return to an older version of the
system the service still answers the layout, with the defaults for all else.
The settings service stores it and sends it with each answer. Search and the fields for
a name, a password and a recovery key type with it; the apps still read keys as US
English. While the settings cannot be read the layout is unknown, which is not the same
as US English: the keys type US English. The sign-in form names the layout that its
password is typed with; the pages of the setup and the recovery key do not name it yet.
An answer that brings another layout clears a typed password, and asks a chosen one
again, without a message. The text of a key that has a sign outside ASCII is not taken
in a name or a password, also without a message, and an accent and its letter are one
text. The built-in font of an English or Dutch desktop lacks some letters of the names,
such as Č and ų. No page chooses a layout yet, so in practice every system still types
US English.

**Undo in Settings.** Display, Time and language, and Accessibility end with "Undo
last change" once a change is stored. The row puts the whole record of before that
change back, and pressed again it brings the change again. It covers one change, needs
a stored record of before it, so not the very first change of a new system, and ends
with a reset, a lock or leaving Settings. An undo per setting that outlasts
Settings needs a history in the settings service and is not built. Settings shows no row
that cannot do anything: "View permissions" and "Recovery settings" return when they
work.

**Language.** The person changes the language in Settings, Time and language, and
every open window follows without a restart ([#1625](https://github.com/BaryonOS/BaryonOS/issues/1625)).

- The settings record holds the choice as a number from a fixed list of the 24
  official languages of the European Union. Without a choice, or with a language
  that the image does not have, the language of the image is used.
- The shell passes the choice on with the colours of a window
  (`Event::Appearance`), as two lowercase letters. The letters are zero for an app
  that did not ask for the theme. The language is public and grants nothing.
- An app takes the words of that language and draws its window again. Text that is
  being edited, the caret, open files and questions that wait for an answer stay.
- The reset of the settings keeps the language, so that the person can still read
  the screen.
- The native test [`run_window_files_projects.py`](../../tools/run_window_files_projects.py)
  changes the language with an unsaved text open, saves it and starts again.
- English and Dutch are in every image; an image with the settings service
  also holds a file with the others, 24 in all. Texts in a rendered PDF page and in
  the command-line examples still follow the image. Sheets [follows the selected interface
  language](../../sdk/examples/table-editor/src/app.rs#L394-L396). A
  [host test](../../sdk/examples/table-editor/tests/language.rs#L44-L99) checks
  English and Dutch rendering and retention of the open table.
- Until the settings service has answered at a start, the shell uses the language
  of the image.

### 5.2 Proposals, decisions and activities

These rules are acceptance conditions for the Horizon functions that change more
than one item, prepare a result for the user or continue earlier work. A function
that has the right appearance but breaks one of them is not finished.

1. The present state and the proposed state are visible beside each other. The
   original does not change before the user decides.
2. Exceptions come first. After that, the order stays as it is while the user works.
3. A decision belongs to one version of an object, never to a path alone.
4. A new version of a source reopens only the decisions that depend on it. The
   other decisions stay.
5. Resuming returns the place, not the access. Every right is checked again.
6. Stop, withdraw and restore are three different actions. The interface says what
   cannot be undone, such as a copy that another person already received.

The differences between present, proposed, adjusted and conflicting are clear with
text and keyboard alone.

**One kind of activity.** An activity is a project with the resumption rules of
LC-07. There is no second store for activities.

**Place of a function.** A function is finished when it works at the place where it
is used. A card in Settings alone is not enough. Settings has preferences.

**Lock screen.** [PROFILES-AND-USERS.md](PROFILES-AND-USERS.md) sets the content:
background, clock and date, and no notification content. If that rule later allows
more by the user's choice, the lock screen receives only the chosen item, such as
the next appointment, and not its source.

## 6. Evidence boundary

Sections 1–5 describe the intended interaction design. Section 7 records a
host-rendered desktop implementation. Its fixtures and unit tests do not
demonstrate native Horizon execution, consumer usability, or feature parity
with another operating system. Familiarity requires measured user-task trials
(U06).

## 7. Appearance 2030 — "Horizon" (5 November 2026)

Status: **host-rendered** via the existing desktop fixtures in `ui/native`
(768×536, 1280×720, 1920×1080); no new native QEMU evidence and no measured
usability trial.

User decision (Simon, 5 November 2026): no "Start" button or an icon
reminiscent of an existing OS logo, and no shape that feels like a
pimped-up classic taskbar. The **location** of the controls stays familiar
(bottom, search, apps, sign out); shape, name and lighting are our own.

Design language "Horizon":

- **Light as material.** Background: a dark sky above the glowing
  rim of a planet, with atmospheric light, an iris haze and sparse
  stars. The rim is computed with 1/16-pixel precision, so that it also stays sharp on
  FHD, QHD and 4K screens. Integers only, so every
  tile renders identically.
- **Floating glass with a light rim.** Surfaces are dark translucent glass
  with a fine edge and a highlight from above (`rim`). There are no white
  form cards.
- **One command dock, not a taskbar.** A centered capsule contains the
  original Zenit horizon mark, compact Signaal search, pinned Nebula and
  power. The privacy light is visual status only. The running-app light
  strip is **planned**, not currently visible: opening Nebula switches
  to the Material page, where Orbit is not rendered.
- **Privacy as light, not as a pop-up.** A calm mint-green glow
  "Lokaal" (local) in the dock. It is not a control and asks nothing. It says
  only what is true in this VM session: your workspace is on this device.
  Mint means "stays with you" everywhere. The full indicator from §4 waits for
  a capability source.
- **Centered composition** for large screens: "Verder waar je was" (pick up where you left off) as
  the first view, instead of a panel at the top left.

Deliberately not yet done:

- a clock or date: the UI has no time source;
- fake apps in the overview;
- animation;
- scale above 2×: 8K needs a 4× glyph atlas, and the renderer currently knows
  three font sizes at 1× and 2×;
- large display typography: that requires an extra atlas size.

### Names (user decision 5 November 2026, family "Kosmos")

Only the visible names change; code identifiers and document names
(`Materiaal`, `nieuw_os_materiaal`) stay in place to avoid churn.

| Known as | Nieuw OS | Status |
|---|---|---|
| Desktop / start screen | **Horizon** | Visible in the VM shell |
| Taskbar / dock | **Orbit** | Visible (compact capsule) |
| Start / launcher | **Zenit** | Visible (brand mark, label) |
| Explorer / files (was Materiaal) | **Nebula** | Visible in shell and app |
| Search | **Signaal** | Visible (button and search panel) |
| Settings | **Kern** | No app yet |
| Store | **Haven** | No app yet |

### Direction: what an OS of 2030 must give the consumer

| What people miss now | Answer in Nieuw OS | Building block |
|---|---|---|
| Privacy costs dozens of settings and cookie-like pop-ups | Privacy is on by default; rights are chosen once per **object and consequence** when installing or pairing, silent afterwards; a permanent light status in the dock instead of notifications | Capabilities, §4 privacy indicator |
| Work is scattered across apps, cloud and folders | One command field for apps, material and actions, indexed locally; "Verder waar je was" as the starting point | D4, Materiaal |
| "Where is my version from yesterday?" | History per file, restore from Files | Materiaal revisions |
| A second device means a cloud account | Continue working via the own NAS, end-to-end encrypted | NAS sync |
| AI assistants send data to the cloud | Local assistant in the command field, without network right | FR-L01/L02 |
| High-resolution screens look blurry or too small | Vector-like, integer-exact rendering; scale 1×/2× now, 3×/4× (8K) as the next step | Glyph atlas, D6 |
| Updates and errors feel scary | Undoing updates and clear recovery routes | Signed updates, recovery |

"Feels futuristic" and ease of use remain hypotheses until the task trial
(U06).
