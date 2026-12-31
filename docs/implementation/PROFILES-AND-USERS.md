# Profiles and multiple users — step plan

Date: 30 October 2026. Status: **design; user model decided**
(ADR-058 in [DECISIONS.md](../DECISIONS.md)). It has been decided that setup,
sign-in and user management must be recognisable to consumers coming from
Windows, macOS and Linux. The detailed choices were left to the design;
§3 records them. The profile kinds were decided on 23 December 2026
([below](#profile-kinds)). No code has yet been written for this plan and nothing has been
tested natively. The desktop itself is described in [DESKTOP-SHELL.md](DESKTOP-SHELL.md).
Source base: main `c0b7147b`. Progress proposal: **34% → 34%**; this document
closes no criterion.

## 1. Motivation and desired outcome

The current native test build shows one app (Materiaal): create a document,
type, save and reopen. There is no first-start setup, no profile,
no sign-in or lock screen, no settings screen and no second
person on the same PC. main contains no code for onboarding, profiles or
user sessions. The corresponding release rows are open in
[FULL-TEST-RELEASE.md](../FULL-TEST-RELEASE.md):

- **FR-S01** — first use and setting up a local profile (rubric U01, U05, B01);
- **FR-S02** — locking and unlocking the session with real authentication (U01, U05, B02);
- **FR-S03** — changing settings and finding them again after a restart (U05, S08).

Desired outcome for a consumer: at first start, create a personal profile in a few
steps, without a vendor account; afterwards sign in,
lock and switch between multiple people on the same PC, while
everyone can read only their own data.

There is as yet no design for **multiple people on one device**. The
P2 simulation (S01 `#/start` in [PRODUCT-SPEC.md](PRODUCT-SPEC.md)) has one
local profile without real password entry; [DESIGN-AMBITION.md](../DESIGN-AMBITION.md)
and [LOCAL-PRIVACY-CONTRACT.md](../LOCAL-PRIVACY-CONTRACT.md) describe
multiple *devices* of one user and NAS guests, not multiple local
users.

### Observations from the manual trial (agent, not acceptance)

On the Windows PC concerned, bundle `eabc27b`, Windows QEMU 11.1.0, TCG:

- The first image appeared after about 30 s. Enter on the start screen
  did not open a document after 15 s; a mouse click on **Nieuw** (New) did. A
  guest mouse pointer was not visible in the screenshots.
- The screen visibly refreshes strip by strip ("magnetic
  drawing board"). This matches the existing design: Materiaal performs one
  tile transaction per bounded iteration ([NATIVE-MATERIAAL.md](NATIVE-MATERIAAL.md))
  and the compositor blits each tile via `DisplayClient.blit` to the
  screen ([NATIVE-COMPOSITOR.md](NATIVE-COMPOSITOR.md)). The kernel writes
  those tiles directly (volatile) into the visible GOP framebuffer
  (`kernel/src/framebuffer.rs`); there is no back buffer, page flip or vsync.
  That explains the visible build-up; the refresh time has not been measured.
- Input is polled: IRQ1/12 does not yet wake the input wait
  ([NATIVE-INPUT-IDLE-WAIT.md](../contracts/NATIVE-INPUT-IDLE-WAIT.md)).
- A separate trial with `-accel whpx` started up to `MATERIAAL:FOCUS:READY` and
  drew the start screen; QEMU reported `Ignoring request for interrupt
  vector 0`. Input under WHPX has not been tested. WHPX is not an accepted
  profile.

These points are one user session and screenshots, not a measurement or
user research.

## 2. Existing building blocks

| Building block | What exists | What is missing for profiles |
|---|---|---|
| [B01 Key Service](B01-ENTROPY-AND-KEYS.md) | Entropy, master key, two fixed domains with sixteen key indices each (B01 trial boundary), revocation, recovery secret without escrow | No key domain or master key per user, no TPM protection, no password KDF |
| [B02 records](B02-SECURE-RECORDS.md) | Authenticated records; persistent key-state blob with one `master[32]` per volume under an external 32-byte secret; "a separate user/recovery agent supplies the external secret" | That agent does not exist; no key state per user; cold rollback anchoring and write-ahead are open |
| [Encrypted storage](ENCRYPTED-OBJECT-STORAGE.md) §5 | Target model DEK per object; Argon2id (RFC 9106) as preferred candidate for password recovery | No implementation or measured parameters |
| Volume/catalogue (M6) and document session | Native objects, catalogue and commit | No namespace per user; no encryption at rest (FNV-64 only detects corruption) |
| Capabilities, compositor, input router | Focus only via the trusted compositor; apps cannot inject input | Compositor serves one assigned surface; no session owner, secure input route, lock screen or user switching |
| [TPM CRB transport](../contracts/TPM2-CRB.md) | Bounded transport core, opt-in fixture | No product grant or key binding |
| [NAS management model](NAS-SHARING-AND-INTERNET.md) | Administrator may set quota and wipe, not read | Not yet applied to local users |

## 3. User model and fixed choices (ADR-058)

Guideline: what Windows, macOS and common Linux desktops have in common. Where
they differ, the chosen variant is stated below.

| Role | May | May not |
|---|---|---|
| Administrator (the first account; several at once are allowed) | Add/remove users, allocate space, wipe a user and their local data, approve system settings and updates; follow a child profile as a parent (who counts as parent: [proposal](#profile-kinds)) | Read content, document names or keys of other users (for the files of a child: undecided, refused until decided); reset another user's password while retaining their data |
| Standard user | Manage own files, settings, apps and permissions | Change other users or system administration without the administrator password |
| Child | Use own files and the apps and sites that are open to the child | Open what is closed by default, or see other users' data. Further limits are [proposals](#child-profile) |
| Guest | Temporary session; everything is wiped on sign-out | Keep anything or see other users |

| Topic | Choice | Familiar from |
|---|---|---|
| First account | Becomes administrator; may remain the only user | All three |
| Administrator actions | A standard user or app asks for the administrator password in a trusted system window (dimmed background) | UAC, macOS administrator prompt, `sudo`/polkit |
| Password | Mandatory at setup; no password hint | All three |
| PIN | Optional, at least 4 digits, with increasing delay after failures. Without TPM binding the PIN only unlocks a locked session and never protects keys on disk; after a reboot the password is required, with that explanation on screen | Windows Hello PIN; "password required after restart" on macOS/phones |
| Locking | Every lock ends the key service and erases its keys, as sign-out, shutdown and guest sign-out do; unlocking starts it again ([SIGN-IN-CONTRACT](SIGN-IN-CONTRACT.md)). A lock does not erase or encrypt open documents: apps keep them in memory. Before sleep (S3) keys, derived keys and session plaintext are erased, otherwise S3 refuses (ADR-KEYRING-LOCK-20261126, O2 and OQ1) | All three |
| Automatic locking | By default after 5 minutes of inactivity, configurable | All three |
| Guest account | Available, off by default; can be turned on in Settings > Accounts. Guest data is held under an ephemeral key that exists only in memory | macOS, Linux |
| Recovery | Show the recovery key at setup and have it stored; later a second own device. No vendor account, backdoor or escrow | BitLocker/FileVault recovery key |
| Vendor account | Never mandatory; not silently via the network either | Local account on all three |
| Sessions | First version one active session; switching = lock and choose another user. The locked session continues to exist and falls under invariant 9. Visibly concurrent work follows later | Fast user switching |

<a id="profile-kinds"></a>
### Profile kinds

**Project-owner decision of 23 December 2026**, given in the project chat:

- There are three kinds of profile: administrator, user and child.
- A PC can have several administrators at the same time.
- An administrator never gets access to the files of a profile that is not a
  child profile. An administrator can still delete such a profile.
- Parents can follow what a child does.
- What is unsuitable for a child, such as unsuitable sites and social media, is
  closed by default in a child profile.
- The child profile can be configured.

"Standard user" in this document is the user profile.

**Project-owner decision of 23 December 2026 on company files**, given in the
project. It is a decision only; no part of it is built. An organisation may open
a file in its own company space when an employee is no longer available, under
all of these conditions:

- Two people open it together. One administrator can never do this alone.
- They give a reason.
- The opening is written to a log.
- The employee is told.

This applies to the company space only. Private files always stay closed, and
the rule above for the files of other profiles does not change. How the keys of
a company space make this possible has not been designed in this document. Before
it is built, that design must be reconciled with the rules against key escrow in
this document and in `docs/LOCAL-PRIVACY-CONTRACT.md`.

**Proposals, not decided.** They fill gaps in the decision and need the
approval of the project owner before implementation:

| Topic | Proposal |
|---|---|
| Parent | A parent is an administrator whom the child profile names as parent. Other administrators cannot follow that child. |
| Profile type | The kind is set when the profile is made and is shown in Settings > Accounts. An administrator or user profile never becomes a child profile. Otherwise the change would open files that the decision keeps closed. |
| Deletion | Lock the profile for 30 days before it is erased. The administrator sees its size, never its content. |
| Administrators | The last administrator cannot be removed. Removing another administrator needs their consent or a notice of seven days. |
| Growing up | A child profile changes into a user profile with new keys. The parent overview ends and is erased. |
| Guest | The guest session stays available and off by default. |

<a id="child-profile"></a>
### Child profile

Decided is that a parent can follow the child and that unsuitable things start
closed. The table is the proposed form and is not decided either.

| Topic | Proposal |
|---|---|
| Parent overview | Shows time per app, visited and refused sites, installed apps and requests. It stays on the device and is readable only by the named parents. |
| Messages and files | Their content is not shown to a parent by default. |
| Openness | The child can always see that a parent follows the profile and what the parent sees. |
| Helplines | Sites and numbers for help stay open and never appear in the overview. |
| Sites | A young child opens only sites on an allowed list. The list widens with age. A parent can open one site for a chosen time. |
| Role and limits | A child cannot become an administrator or change the limits. A closed item opens only through a parent. |
| Hours | Time allowance and allowed hours follow [case 148](PRODUCT-TASKS.md) in a later version. |
| Apps | An app from a store or another device needs approval by a parent. |

The overview is a separate record that the system policy service writes. It
gives no key to the files of the child and does not change invariants 1, 5 and
7 for any other profile. Whether a parent can open the files of a child at all
is still open. No list of unsuitable sites exists yet; its source, language
coverage and licence need a choice. A closed site can still be reached on
another device, and the limits must say so.

### Family folder

Members of one household can share a chosen folder through a local group,
[case 256](PRODUCT-TASKS.md#connections-browser-and-accounts). Each member
keeps a private profile. Adding someone to the group never opens a home folder.

### First start (OOBE: out-of-box experience)

1. Language and region.
2. Keyboard layout, with a field to test it.
3. Network (Wi-Fi/cable) with a clear **Skip for now** button.
4. Create account: full name, account name (suggested from the name),
   password and confirmation, optional profile picture.
5. Show the recovery key (herstelcode); the user writes it on a recovery
   card and re-enters it in full; continue only after a match. v1 has no
   print, file or USB save (docs/design/RECOVERY-UX.md, ADR-O2-RECOVERY).
6. Optionally set a PIN.
7. Storage: by default only on this device; pairing an own NAS can be done now
   or later (FR-S01). There is no vendor storage as a default.
8. Privacy: one screen explaining that Nieuw OS sends no telemetry;
   location and similar permissions are off by default.
9. Done: the desktop appears with a short, skippable tour.

Going back is possible at every step. An interruption leaves no half account behind;
after a restart, setup begins at step 1 or at the last completed step,
without half-created keys.

### Signing in, locking and signing out

- **Lock screen:** background, clock and date; no notification content.
  A key press, click or swipe shows the sign-in screen.
- **Sign-in screen:** drawn by the session service, not by the shell or an
  app. The most recently used user is preselected with a password
  or PIN field; other users (and guest, if enabled) are shown as a list
  with name and picture. **Forgot password?** leads to recovery with the
  recovery key. Power button with shut down and restart.
- **Power menu in the start menu:** lock, sign out, switch
  user, sleep, restart, shut down.
- **Keyboard shortcuts:** OS key+L locks; Ctrl+Alt+Delete opens a
  trusted system screen with lock, switch user, sign out and
  task manager. Ctrl+Alt+Delete is the secure attention sequence: the
  input router delivers that combination exclusively to the session service, never
  to an app or the shell. An administrator password for an action by
  a standard user is also entered on a surface of the session service
  (invariant 8).
- **Settings > Accounts:** change password and PIN,
  profile picture, automatic locking, manage users and guest
  (administrator).

## 4. Threat model and invariants

Protected against (goal; only demonstrated after steps 2–5): another local
user, including an administrator or someone with their own password and the disk;
a malicious or compromised app, including one that imitates a sign-in
window; and reading a powered-off PC or a detached disk. Today
the document volume is not encrypted; that protection therefore does not yet exist.
Not protected: a compromised kernel or trusted system service,
physical attacks on a running PC, and, without TPM binding, an offline
brute-force attack on the password with the disk in hand (Argon2id makes that
more expensive, not impossible). These boundaries must be visibly stated in the explanation.

Invariants (design first, then interface, then code and negative tests):

1. An app receives capabilities exclusively within the namespace of the
   signed-in user; a guessed object ID, catalogue name or handle of
   another user yields nothing.
2. The password does not leave the session service, is not logged and is not
   directly a key, and no key is derived from the password alone (owner
   decision O2, ADR-KEYRING-LOCK-20261126). Together with a TPM-protected,
   high-entropy factor bound to the trusted boot chain, it unlocks a random
   secret of **that user**; Argon2id remains the candidate hardening of the
   password factor. That secret only unlocks that user's own key state (own
   master key and DEKs). There is no shared volume key
   with which one user's password decrypts another user's
   content. The PIN never protects keys on disk.
3. A wrong password, aborted attempt or I/O error unlocks nothing and
   grants no partial access (fail closed); attempts are rate-limited.
4. While locked, apps receive no input and no app can draw over the
   lock screen; only the trusted session service owns that surface.
5. The owner can wipe a user without that user's secret, but has no
   operation that decrypts user content.
6. An interrupted setup leaves no half profile behind.
7. A user's content and document names are stored encrypted on disk with
   that user's own keys ([ENCRYPTED-OBJECT-STORAGE.md](ENCRYPTED-OBJECT-STORAGE.md)).
   Anyone who has the disk and their own password cannot decrypt another user's objects and
   names.
8. A password, PIN or administrator password is entered exclusively
   on a surface of the session service, reached via the
   lock screen or the secure attention sequence (Ctrl+Alt+Delete). The shell
   and apps never receive those keystrokes. An app can imitate pixels;
   therefore the system never asks for a secret outside that route.
9. On user switching, apps of the locked user receive no
   input, do not draw on the active user's screen and do not read
   that user's surfaces, clipboard or objects. Conversely, the new
   user cannot use the key state, objects and capabilities of the
   locked user either; see the transition below.
10. Guest data is held under an ephemeral key that exists only in memory.
    After sign-out, a crash or power loss it is unreadable and the
    next start cleans it up.

### Key transition A to B and back

This is a contract to be implemented, not an existing session service:

- Before B becomes active, the session service locks A and renders A's
  session-bound input, surface, clipboard and key-operation handles
  unusable via revocation or generation checking. An error along the way keeps
  the transition locked; no partial B session is activated.
- The lock erases A's keys. While B works, no process holds a key of A.
  Every key operation checks the user and the current session. B receives no
  key handle, memory mapping or object grant of A; there is no global
  'current user' key context that redirects old handles to B.
- Pre-authorised background synchronisation may only continue with its own
  delegation, separately bound to A. That delegation has no key of A and
  handles only content that is already encrypted. A user switch does not
  grant or broaden that delegation and never makes it usable by B.
- Returning to A requires authentication again. Only after that are
  new session handles issued within A's existing permissions; old
  handles do not silently become valid again.
- If this separation cannot be guaranteed, switching is refused
  until A explicitly signs out; signing out wipes A's keys. The interface reports
  that boundary, without silently discarding unsaved work.

Native negative acceptance for A -> B -> A: B cannot use A's key state, objects
and old handles, A's apps receive nothing from B, stale handles
remain invalid after returning, and an error between revocation and activation
leaves both domains locked. Check permitted A background sync
separately for the same identity, scope and revocation, without B access.

No home-made cryptography: reuse the existing
XChaCha20-Poly1305/HKDF-SHA-256 from the Key Service. An Argon2id implementation
is only added after the dependency check (provenance, licence,
maintenance, `no_std`, build scripts, pinned version); no crate has been chosen yet.

## 5. Steps

Each step is only done with native QEMU evidence, including the failure cases.
Host tests, a build or an AI review are not acceptance.

| Step | Result | Depends on | Acceptance (native, with negative cases) |
|---|---|---|---|
| 0. Usable controls | Visible mouse pointer; keyboard activation on the start screen; show a frame only when it is complete; redraw only changed regions; input via IRQ1/12 instead of polling only | Existing input and Materiaal contracts; a display/compositor contract change for a back buffer or complete-frame commit (the kernel currently writes directly into the visible framebuffer) | Measured time from key press to visible pixel in the fixed TCG profile, before and after; no half-drawn frame visible; existing pixel, focus and input gates stay green |
| 1. User model decision | ADR-058 and §3–4 of this document | — | **Decided** 30 October 2026; security review of the invariants follows at step 3 |
| 2. Foundation | B02 cold rollback anchoring and write-ahead; key state and master key per user (more than the current two B01 domains); per-user encryption at rest of objects and document names; Argon2id with measured, versionable parameters; persistent settings storage | B01, B02, volume, ENCRYPTED-OBJECT-STORAGE | Restart preserves key state and settings; old snapshot, wrong password and corrupted record are rejected; offline trial: with the disk image and A's password, B's objects and names cannot be decrypted (independent oracle) |
| 3. Session service | Ring-3 service that registers users in encrypted form, verifies the password and issues capabilities per user | Step 2 | User A cannot open B's catalogue/objects, not even with guessed IDs; rate-limited attempts; no secret in logs or serial; an app or the shell receives no keystrokes from a sign-in or administrator prompt; an app that imitates a sign-in window obtains no secret; an administrator action by a standard user is refused without the administrator password |
| 4. First start (FR-S01) | Native setup: language/controls, name, password (mandatory), optional PIN, recovery key, storage choice | Steps 0 and 3 | Back/cancel; failure cases (empty or mismatching passwords, setup without password refused); power interruption during setup without a half profile; then start locally |
| 5. Sign in, lock, switch (FR-S02) | Sign-in screen, locking, switching user | Steps 3 and 4 | Repeated lock/unlock; wrong secret; aborted attempt; input race; increasing delay; PIN refused after cold restart; locked apps receive no input and do not draw over the lock screen; when switching, A's apps draw and read nothing of B (invariant 9); recovery with recovery key: wrong or revoked key, another user's key and interrupted reset give no partial access |
| 6. Settings and administration (FR-S03) | Per-user settings; owner adds and removes users; guest account on/off | Steps 2–5 | Setting survives cold restart; change and revert; invalid value, full storage and I/O error without false confirmation; wiping by owner without read access; guest data unreadable and cleaned up after sign-out and after crash/power loss |
| 7. Child profile | Child kind with closed defaults and a way for a parent to follow the child | Steps 3 and 6, FR-N04, browser (FR-A05) | [Cases 149 and 273](PRODUCT-TASKS.md); a child cannot raise its role (proposal), a parent sees no other profile, and restart or a changed clock opens nothing |
| Later | TPM binding on supported hardware, second own device, NAS sync, concurrent sessions | Hardware profile, NAS service | Separate contracts |

Step 0 can run in parallel with step 2: it touches other files and resolves the
usability complaints that would otherwise make a sign-in screen unusable.
Steps 4 and 5 draw in the house style and screen layout of
[DESKTOP-SHELL.md](DESKTOP-SHELL.md); the desktop appears only after sign-in.

## 6. Evidence boundary

This document is a plan. It proves no working profile, no secure
authentication and no usability. User research (U06), an
independent human security review and physical hardware remain
separate requirements. On completion of each step, PROJECT-STATE,
the progress meter and, where necessary, DECISIONS are updated in accordance with AGENTS.md.
