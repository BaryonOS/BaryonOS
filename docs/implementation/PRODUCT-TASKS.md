# Baryon OS product tasks

These open assignments extend the [release matrix](../FULL-TEST-RELEASE.md#acceptance-matrix)
under the [product task decision](../decisions/ADR-PRODUCT-TASKS-20261220.md).
Use the three-digit case number and existing FR row in the owning task record.
Numbers preserve the feature comparison of 20 December 2026. Gaps include
merged cases, already described work and deliberate exclusions. The table counts
that comparison. New cases are listed under
[additions](#additions-of-23-december-2026).

| Work | Base | Option | Later | Total |
|---|---:|---:|---:|---:|
| Reuse | 24 | 2 | 0 | 26 |
| Refine | 64 | 116 | 14 | 194 |
| Add | 3 | 56 | 20 | 79 |
| Total | 91 | 174 | 34 | 299 |

- **Reuse** records an observation in an existing test. Use the same run and
  evidence for both references. **Refine** adds a specific outcome or failure
  case to the related work. The link identifies the source reviewed, which can
  be a design, proposal or boundary. It does not imply implementation.
- **Add** assigns a previously unspecified outcome to the indicated route.
  Extend the existing service and interface wherever possible. If equivalent
  work appears under another name, attach the case to it and record only the
  remaining difference. A three-digit number in a check identifies shared
  behaviour or evidence. It does not impose a new delivery dependency.
- **Base** exercises the agreed product profile. **Option** requires an
  explicit user choice or applicable supported configuration. **Later**
  belongs to a subsequent profile. All three are assigned work. A capture,
  personal service, listener or new device relationship stays off until chosen.
  Existing accessible defaults and normal authorised resumption remain available.
  A reference to an option or later profile never pulls it into the base release.

## Execution

The [professional application checks](SUITE-TASKS.md) extend the same tasks
across 32 applications. Apply their checks only to the remaining work and
retain the original profile, owner and acceptance conditions. The 401
application references include 5 reused checks, 289 refinements and 107
additional outcomes. They do not renumber the cases below.

Find the FR row in the [matrix](../FULL-TEST-RELEASE.md#acceptance-matrix)
and retain its owners, interfaces, failure cases and evidence levels. For
cross-domain work use the [scope decision](../decisions/ADR-RELEASE-SCOPE-20261203.md)
and [existing route mappings](../handoffs/G/RUBRIC-V3-PROPOSAL.md).
The FR reference anchors integration. It does not transfer decision authority.

| Existing work | How to combine results |
|---|---|
| R68, R71, R72 and R73 | Exercise input, background work, displays and peripherals on the selected scripts and devices. Test restored settings after a cold start with FR-S03. |
| R74 | Keep printer setup, job handling, scan and output in the same print and scan assignment. Use FR-A13 and FR-O06 for document exchange, H for device proof and FR-N04 for network access. |
| FR-S04 | For 177, 234 and 241 reuse the unsaved-work and shutdown tests. Check save, discard, cancel and failed flush. A refused shutdown never authorises an automatic retry. |
| UC01, UC03 and UC04 | Check mail and documents, one-window calling and photo exchange in the existing workflows. Verify what the recipient actually receives. |
| UC05 and UC06 | Keep creative and game evidence tied to the selected media and controller profile. A later graphics or gaming feature cannot substitute for either. |
| UC07, UC08, R78 | Share the transfer, recovery and migration fixtures. Reuse the [seven release packages](../FULL-TEST-RELEASE.md#release-tasks-20261220) for grants, hardware, patch delivery, format fidelity, upgrades, migration and website authentication. |
| UC09 and FR-U05 | Include keyboard, screen reader and agreed braille paths in each applicable run. Check names, focus, cancellation, recovery and operation without vision. Keep human U06 review separate. |

For each case use a controlled fixture and record the build, profile,
preconditions, expected and observed outcome, interruption or refusal,
recovery, and evidence location in the existing task. Test unsupported
hardware, missing resources or invalid input as applicable. Preserve source
data and uncommitted work on cancellation. Confirm visible and durable state
after restart where persistence is claimed. Use disposable targets for storage
and recovery. Physical tests require the named profile and existing authority.
A simulated service or host test cannot close a native or hardware requirement.

## Privacy checks for every case

Apply the [local privacy contract](../LOCAL-PRIVACY-CONTRACT.md) and FR-B04.
Check the relevant conditions below on a fresh profile and after use. Record
any inapplicable condition with its reason in the same evidence.

1. Complete local work offline without vendor enrolment. Check that the idle
   feature sends no personal data, telemetry, discovery requests or usage
   reports and creates no unsolicited listener. Keep update and model
   downloads separate from personal data. No advertising or cloud fallback.
2. Use the smallest selection, permission, lifetime and destination. Test
   refusal, an unrelated app or profile and withdrawal during use, including
   helpers and queued work. Verify enforcement after restart. Reuse valid
   permission for ordinary repetition. Ask again for a new boundary or
   consequential action. Hiding explanations never changes authority.
3. For sharing, identify the recipient and data before transmission. Use
   authorised authenticated transport. For personal storage use only local
   storage or approved end-to-end encrypted destinations with user-controlled
   keys. No provider or administrator receives content keys. Reject a protocol
   or configuration that cannot meet the applicable protection.
4. Check previews, notifications, recent items, clipboard, logs, caches,
   exports and temporary files for a synthetic private marker. Keep it out
   of unintended surfaces and other profiles through lock, logout and
   failure. Bound retention, support local removal and report the limits
   for independent copies. Keep raw user data out of evidence.
5. Keep inference local, removable and without network access. Use only
   chosen context, isolate model downloads and stop on withdrawal. No remote
   substitute on failure. Optional sensors, biometric enrolment, location,
   remote control and pairing require separate, revocable choices. Keep any
   new authentication or device-control path closed until its trust boundary
   is approved and independently reviewed.
6. Confirm that declining an option preserves ordinary local operation.
   Prefer the existing app or setting and a safe default. Check that the
   workflow adds no redundant prompt, mandatory account or parallel control.
   Preserve the Security Floor, trusted prompts, authentication and recovery.

## Cases

### Window management and desktop controls

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 001 | [Refine][files-and-projects-naming] | FR-U01 | Option | **Virtual desktops.** Create two desktops, move a window by keyboard and remove one desktop. Keep its windows reachable within the same unlocked profile. |
| 002 | [Refine][files-and-projects-naming] | FR-U01 | Option | **Per-display desktops.** Using 001, switch one display independently, then switch the group. Disconnect a display and recover all windows through 019. |
| 003 | [Refine][desktop-shell] | FR-U01 | Option | **Window groups.** Tile two apps, leave the group and return. Restore sizes and focus, including when one app has closed. |
| 004 | [Refine][desktop-shell] | FR-U01 | Base | **Full screen.** Enter and exit full screen by keyboard. Restore prior bounds and focus. Keep trusted recording indicators visible. |
| 005 | [Refine][rubric-v3-proposal] | FR-S03 | Base | **Login items.** List each startup item and its origin. Disable one, sign in again and check that it stays stopped. Re-enable without restoring revoked grants. |
| 009 | Add | FR-A02 | Option | **Text expansions.** Create a local abbreviation. Type it, check expansion and undo the replacement. Exclude secret fields and other profiles and keep text out of diagnostics. |
| 010 | [Refine][accessibility-matrix] | FR-S03 | Option | **Shortcut assignments.** Assign a shortcut, detect collisions before saving and restore defaults. Preserve trusted system controls and keyboard escape. |
| 011 | Add | FR-A02 | Option | **Smart punctuation.** Type the same quotes and dashes in prose and code. Check the chosen replacements, undo one and verify literal input in code, URLs and password fields. |
| 012 | [Refine][rubric-v3-proposal] | FR-U02 | Option | **Character picker.** Insert a symbol by keyboard into the focused field. Cancel without edits and exclude sensitive fields from recent choices. |
| 013 | Add | FR-S03 | Option | **World clocks.** Add two cities with different clock changes. Verify both offline across a transition and remove one without location access. |
| 014 | [Refine][accessibility-matrix] | FR-S03 | Base | **Quiet periods.** Schedule quiet delivery by time or activity. Test a boundary across a clock change and one summary on return. Apply 209 only when exceptions are offered. |
| 015 | [Refine][profiles-and-users] | FR-S03 | Option | **Break reminders.** Choose a break interval and verify the reminder and screen-time total. Exclude locked time and other profiles. Disable reminders, clear local totals and verify that no more alerts appear. |
| 016 | Add | FR-U01 | Option | **Desktop widgets.** Add a bundled local clock, move it and remove it. Check that removal ends its jobs and that adding it grants no network or file access. |
| 017 | [Refine][full-test-release] | FR-A13 | Base | **Link handlers.** Choose and reset a handler for one scheme. Reject unsupported schemes, preserve other defaults and recover after uninstall without sending a URL elsewhere. |
| 018 | [Refine][capability-matrix] | FR-A13 | Option | **Local shortcuts.** Compose two permitted actions, preview their data flow and cancel between steps. A revoked grant stops the affected action without elevation. Use [fl01 and fl13](SUITE-TASKS.md#workflows) for preview and revocation across steps. |

### Displays and screen capture

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 019 | [Refine][adr-release-scope-20261203] | FR-H02 | Base | **Dock recovery.** Place three windows on two displays. Undock during editing, keep every window reachable, then reconnect and recover layout, focus and unsaved content. |
| 020 | [Refine][rubric-v3-proposal] | FR-H02 | Base | **Display modes.** Change resolution and supported rotation on one monitor. Revert an unconfirmed or unreadable mode automatically without displacing other displays. |
| 021 | [Refine][accessibility-matrix] | FR-S03 | Option | **Evening colour.** Schedule a warmer display by local times or manually chosen region. Check a clock change and override without requiring location or altering exported colours. |
| 022 | [Refine][full-test-release] | FR-A09 | Option | **Video capture.** Start and stop a selected recording with a visible indicator. Exclude other surfaces and unselected sound. End capture on lock or source loss and handle full storage. |
| 023 | [Refine][capability-matrix] | FR-A09 | Option | **Text from images.** Recognise text locally inside a chosen capture only. Preview uncertain results, copy on request and discard intermediate images on cancel. Use [no10](SUITE-TASKS.md#notebooks) as the notebook fixture for this same test. |
| 024 | [Refine][full-test-release] | FR-A09 | Base | **Still capture.** Exercise each supported window, display and rectangle selection across scales. Cancel without a file. Exclude private overlays and pixels outside the selection. |

### Files and search

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 025 | [Refine][desktop-shell] | FR-A01 | Option | **Two folders.** Show two authorised folders side by side. Move a selection by drag and by keyboard. A refused destination leaves the source intact. |
| 026 | [Refine][desktop-shell] | FR-A01 | Option | **Folder tabs.** Open two folders, switch and close by keyboard. Keep selection per tab and remove stale names when access changes. |
| 027 | [Refine][full-test-release] | FR-A01 | Option | **Batch rename.** Preview source and target names. Handle duplicate targets and interruption with a recoverable change list. Cancellation before commit changes nothing. Check catalogue identity through [li16](SUITE-TASKS.md#photo-library) when renaming a photo series. |
| 028 | Add | FR-A01 | Option | **Names from music tags.** Feed selected local tags into 027. Show missing tags and collisions, reject path separators and preserve tracks and metadata when cancelled. |
| 029 | [Refine][full-test-release] | FR-O07 | Option | **Saved searches.** Save a query as a live folder. Rename an item and withdraw access to another. Refresh results and counts without exposing the withdrawn item. |
| 030 | [Refine][capability-matrix] | FR-O03 | Option | **File tags.** Tag a folder and file, find both offline and remove one tag. Keep labels private to the authorised profile and exclude them from ordinary exports. |
| 031 | [Refine][full-test-release] | FR-A01 | Option | **Quick preview.** Preview a selected file without launching its handler. On unsupported content, deletion or revocation show a safe fallback and clear cached previews. |
| 032 | [Refine][desktop-shell] | FR-A01 | Option | **Folder views.** Choose different columns and sort orders in two folders. Reopen after restart and check that another profile inherits neither setting. |
| 033 | [Refine][desktop-shell] | FR-A01 | Option | **Pinned folders.** Pin and unpin an authorised folder. A removed or inaccessible volume must leave no stale private path or newly granted access. |
| 034 | Add | FR-A01 | Base | **Hidden files and suffixes.** Reveal and hide hidden entries on request without broadening access. Show the real suffix of a double-extension file before opening it, including after switching views. |
| 035 | [Refine][desktop-shell] | FR-A01 | Base | **Path navigation.** Enter a permitted path and copy it explicitly. Handle invalid or restricted paths without enumerating inaccessible parents or keeping sensitive history. |
| 036 | [Refine][capability-matrix] | FR-A13 | Option | **File templates.** Create a file from a user-selected template. Keep the template unchanged and reject a missing or inaccessible source without creating an empty replacement. Use [no25](SUITE-TASKS.md#notebooks), [fo16](SUITE-TASKS.md#forms) and [bo05](SUITE-TASKS.md#board) to test empty copies without prior answers. |
| 037 | [Refine][desktop-shell] | FR-O03 | Base | **Recent items.** Clear one entry or the profile list, then disable recording and reopen a file. Verify that search suggestions and app menus respect the change after restart. |

### Space, backup and import

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 038 | [Refine][rubric-v3-proposal] | FR-O03 | Option | **Timed cleanup.** Preview eligible trash and temporary items and estimated space. Require a chosen retention policy. Skip active work, other users and sole recovery copies. |
| 039 | [Refine][full-test-release] | FR-P02 | Option | **Free local space.** Evict only a confirmed recoverable copy. Refuse unsynchronised or pinned work. Show offline unavailability and verify restoration when reconnected. |
| 040 | [Refine][full-test-release] | FR-A10 | Base | **Space usage.** Compare folder totals with known test files. Stop a scan, indicate incomplete totals and hide names and sizes outside the caller's authority. |
| 042 | [Reuse][full-test-release] | FR-O06 | Base | **Alternate restore destination.** Use TASK-UPGRADE-RESTORE to restore an older external copy to a different folder. Verify contents, access limits and preservation of the newer file. |
| 043 | [Refine][full-test-release] | FR-O06 | Base | **Backup exclusions.** Save an exclusion, explain its effect before backup and restore to an empty volume. Check excluded descendants and newly included items on the next run. |
| 044 | [Refine][rubric-v3-proposal] | FR-O06 | Base | **Backup schedule.** Set a frequency and display the last successful and next planned copy. Miss a run offline and resume once without overwriting the last good copy. |
| 045 | [Refine][adr-release-scope-20261203] | FR-O06 | Base | **Removable import.** Insert an unknown source without importing or launching anything. Remember a chosen action only for a recognised source and profile. Allow revocation before reconnect. |

### Documents, communication and local tools

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 048 | [Refine][capability-matrix] | FR-A04 | Option | **Visible signature.** Place a mark on a copy and reopen it. Label its visual nature separately from verified signatures. Discard the mark after use unless explicitly saved. |
| 051 | [Refine][capability-matrix] | FR-A06 | Option | **Voice notes.** Record with a visible microphone indicator, trim and reopen a local clip. Stop on lock or withdrawal, preserve the original and support discarding the take. |
| 052 | Add | FR-O05 | Option | **Locked notes.** Lock one note through the existing key service. Block its previews, search snippets, exports and notifications. Verify unlock and relock after restart. Keep another note independently accessible. |
| 053 | [Refine][accessibility-matrix] | FR-B01 | Option | **Credential vault.** Save and remove a test entry per profile. Offer filling only for the verified destination after explicit choice. Refuse a different destination or locked session. |
| 054 | Add | FR-B01 | Option | **Password warnings.** Use local synthetic weak and previously exposed entries with 053. Explain unavailable or stale local data. Never transmit entries or derived lookup values. |
| 055 | Add | FR-A02 | Option | **Offline translation.** Install a selected, authenticated language pack separately from text processing. Translate offline, remove the pack and report missing languages without remote fallback. |
| 056 | Add | FR-A02 | Option | **Dictionary.** Look up only a selected word locally. Handle missing entries and return focus and selection without sending or retaining surrounding text. |
| 057 | [Refine][capability-matrix] | FR-S03 | Option | **User fonts.** Install a validated font for one user. Isolate a corrupt file, report duplicates and restore readable fallback after removal without changing another profile. Check reversible activation and fallback in [ft08 and ft15](SUITE-TASKS.md#fonts). |
| 058 | Add | FR-A05 | Option | **Maps and routes.** Download a chosen region and plan an offline route between typed places. Work with location denied. Clear saved places and avoid implicit trip history. |
| 059 | Add | FR-A04 | Option | **Digital books.** Open a supported test book offline, change text size, mark a passage and resume after restart. Keep reading position private and support screen reading. |
| 062 | Add | FR-P04 | Option | **Household photo library.** Invite a member to a chosen encrypted album. Keep other photos private. Test membership withdrawal through 325 and explain the limits for copies already received. |
| 063 | [Refine][full-test-release] | FR-L02 | Option | **Writing help.** Improve or summarise selected text locally. Show a reversible preview and preserve the original on model removal, cancellation or refusal. For [w35](SUITE-TASKS.md#writer), accept or reject each proposed paragraph edit and exclude adjacent text. |
| 064 | [Refine][accessibility-matrix] | FR-L02 | Option | **Notification summaries.** Summarise only explicitly selected, eligible messages locally. Preserve originals and urgency. Exclude hidden content and fall back to ordinary grouping without AI. |
| 065 | Add | FR-S03 | Option | **Alarms and timers.** Run an alarm, timer and stopwatch offline. Test suspend and a clock change. Avoid duplicate alerts and state when wake from power-off is unsupported. |

### Assistive input and audio

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 066 | [Refine][accessibility-matrix] | FR-U05 | Option | **Live captions.** Select an authorised playback stream, caption it locally and change outputs. Exclude unrelated streams, stop on revocation and retain no transcript by default. |
| 069 | [Refine][accessibility-matrix] | FR-U05 | Option | **Eye pointing.** Calibrate a supported tracker locally. Test target selection, pause and loss of tracking. Fall back to switch or keyboard without storing gaze or images. |
| 076 | [Refine][accessibility-matrix] | FR-U05 | Base | **On-screen keyboard.** Sign in, change a setting and enter recovery with only pointer or touch. Keep secret input out of suggestions and history. Announce controls and masked feedback without speaking secret values. |
| 078 | [Refine][accessibility-matrix] | FR-U05 | Option | **Typed speech in calls.** Preview typed speech locally and send only on deliberate activation to the selected call. Cancel queued speech on disconnect and clear the draft. |
| 079 | [Refine][accessibility-matrix] | FR-U05 | Option | **Magnified text.** Enlarge the word at pointer or focus without losing the reading position. Respect masking and dismiss the overlay by keyboard. |
| 080 | [Refine][adr-release-scope-20261203] | FR-H03 | Later | **Hearing devices.** On the agreed future device profile, pair a chosen hearing aid, route speech and reconnect. Verify volume limits and prevent unexpected transfer to speakers. |
| 081 | [Reuse][accessibility-matrix] | FR-U05 | Base | **Accessible sign-in.** Reach speech, magnification and input aids before sign-in and in recovery. Verify keyboard operation without exposing the previous profile's settings or identity. |
| 083 | [Refine][accessibility-matrix] | FR-U05 | Option | **Personal speech output.** Enrol only the consenting speaker locally. Protect the voice profile, restrict use to authorised speech output and remove samples and model on deletion. |
| 084 | Add | FR-A06 | Option | **Background sounds.** Start a local sound at a chosen volume. Lower it for a call, stop on request and verify that playback needs neither microphone nor network. |
| 085 | [Refine][cursor-system] | FR-S03 | Base | **Primary mouse button.** Change the primary button, reopen the setting with the new primary button and restore it by keyboard. Verify clicks and menus independently of cursor appearance. |
| 087 | [Reuse][accessibility-matrix] | FR-H01 | Option | **Multi-finger gestures.** Map supported three- and four-finger gestures to actions. Cancel an incomplete gesture without activation and provide the same actions without a gesture. |

### Media and connected hardware

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 088 | [Refine][capability-matrix] | FR-H02 | Base | **Per-app volume.** Play music during a call. Mute only the player and change output. Preserve the call and confirm that restarting a different app cannot inherit its stream. |
| 089 | [Refine][adr-release-scope-20261203] | FR-H03 | Base | **Microphone switching.** Switch between two authorised sources during a test call. On unplug, mute and indicate loss. Require deliberate source selection before resuming. Withdrawal closes capture immediately. |
| 090 | [Refine][adr-release-scope-20261203] | FR-H03 | Option | **Speech isolation.** Compare local filtering on and off during a test call. Keep mute effective throughout and discard transient audio when capture ends. |
| 091 | [Refine][adr-release-scope-20261203] | FR-H03 | Option | **Background blur.** Preview the transmitted image locally. If processing fails, pause video before any unblurred frame is sent and offer an explicit choice. |
| 092 | Add | FR-H02 | Option | **Spatial audio.** Enable for a supported headset and compare with stereo. Return to a supported mode when changing outputs without sudden volume changes. |
| 093 | [Refine][capability-matrix] | FR-H02 | Option | **Combined audio interfaces.** Combine approved interfaces and measure channel order and drift with test audio. Detect the loss of one input without opening another. |
| 094 | [Refine][capability-matrix] | FR-H03 | Option | **MIDI routing.** Select an instrument and destination. Check notes, timing and reconnection. Stop held notes on detach and avoid routing events to another session. |
| 095 | [Refine][capability-matrix] | FR-H01 | Option | **Pen settings.** Bind the pen to one screen. Test pressure, absolute and relative tracking and button assignments after rotation, reconnect and profile switch. |
| 096 | [Refine][capability-matrix] | FR-H02 | Option | **Colour profiles.** Validate an imported profile and bind it to one display or printer. Reject a corrupt profile and restore the previous mapping independently per device. |
| 097 | [Refine][capability-matrix] | FR-H02 | Option | **Display calibration.** Use a supported instrument and reference patches. Record measured deviation and profile version. On interruption retain the prior mapping from 096. |
| 098 | [Refine][capability-matrix] | FR-H02 | Option | **High dynamic range.** Enable only on a capable display. Move a window to a standard display, verify readable controls and revert unsupported modes through 020. |
| 099 | Add | FR-H03 | Later | **Wireless projection.** Choose and verify one receiver for a display or projector. Indicate the shared area and offer a stop control. On lock or disconnect end transmission, including audio, without silent reconnection. |
| 100 | [Refine][device-families] | FR-H01 | Option | **High-speed accessories.** Report available USB4 or Thunderbolt functions. Refuse device access before authorisation or when required isolation is unavailable. Revoke on unplug. |

### Printing, drivers and power

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 101 | [Refine][rubric-v3-proposal] | FR-A13 | Base | **Print queue.** Pause a blocked job, resume one and cancel another. Verify ordering, absence of duplicate pages and isolation of names and spool data across profiles. |
| 102 | [Refine][rubric-v3-proposal] | FR-A13 | Option | **Page layout.** Preview duplex, booklet and multiple pages per sheet against device capabilities. Report unsupported combinations before submitting a single job through 101. |
| 103 | [Refine][rubric-v3-proposal] | FR-A13 | Option | **Consumable status.** Show valid ink or toner readings from the chosen printer. Distinguish stale or unavailable readings from empty without contacting a vendor. |
| 105 | [Refine][rubric-v3-proposal] | FR-A13 | Later | **Shared printer.** Offer only a selected printer to approved peers on a chosen network. Use 131 and 101. Withdraw sharing, reject new jobs and account for queued material. |
| 106 | [Refine][rubric-v3-proposal] | FR-A13 | Option | **Recent printer.** Offer the last approved printer for this profile. If it is unavailable or the network changes, require a destination choice before sending documents. |
| 107 | [Reuse][driver-architecture] | FR-A10 | Base | **Driver recovery.** Use TASK-HARDWARE-SUPPORT to identify the running driver and failure. Offer only an authenticated, policy-permitted prior version or explain why restoration is unavailable. |
| 108 | [Refine][device-families] | FR-B03 | Option | **Device firmware.** Check hardware identity, authenticated version, power and recovery conditions using a simulator. Reject mismatches and show a verified recovery route after interruption. |
| 109 | [Refine][hardware-targets] | FR-S05 | Base | **Battery condition.** Distinguish current charge from full-charge and design capacity. Test valid, missing and stale readings. Withhold health estimates when inputs are unreliable. |
| 110 | [Refine][hardware-targets] | FR-S05 | Option | **Charge limits.** Set and remove a charging limit on a capable controller. Verify measured behaviour after reconnect and show unavailable controls on unsupported devices. |
| 112 | [Refine][hardware-targets] | FR-S05 | Option | **Power modes.** Compare the same workload in balanced, economy and performance modes. Preserve thermal protection and expose unsupported modes without inventing savings. |
| 113 | [Refine][full-test-release] | FR-S05 | Base | **Lid and idle sleep.** Close the lid during an edit on battery, mains and dock. Check the selected response, work recovery and lock before revealing content on wake. |
| 114 | [Refine][quiet-session-spec] | FR-S05 | Base | **Time remaining.** Estimate from measured discharge under changing load. Mark uncertainty, invalidate stale samples and check that a charging device shows no false countdown. |
| 115 | [Refine][full-test-release] | FR-S05 | Base | **Sleep deferral.** Grant a bounded deferral to a presentation or long job. Expose its owner and release on expiry, failure or exit. Preserve lock and critical power actions. |

### Network access and local sharing

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 116 | [Refine][adr-release-scope-20261203] | FR-N01 | Option | **Laptop hotspot.** Join a test device to a deliberately started laptop hotspot. Restrict clients and upstream access and stop sharing on request or network change. Keep joining a phone hotspot independent. |
| 117 | [Refine][adr-release-scope-20261203] | FR-N01 | Option | **Hidden Wi-Fi.** Add a chosen network manually. Restrict discovery to the requested context. Forget it and verify that directed searches and credentials do not persist. |
| 118 | Add | FR-N01 | Base | **Airplane mode.** Disable all supported radios during transfer. Preserve the choice across sleep, check actual radio state and identify any exception. Resume only on user request. |
| 119 | Add | FR-N01 | Option | **Mobile data.** Use a supported modem or test eSIM. Choose a plan explicitly and keep roaming off initially. Verify switching to Wi-Fi, profile removal and cost controls under 122. |
| 120 | [Refine][adr-release-scope-20261203] | FR-N01 | Option | **Wi-Fi codes.** Preview network identity before joining from a code. Reject malformed or unrelated payloads. Discard captured images and exclude credentials from history. |
| 121 | [Refine][local-privacy-contract] | FR-N01 | Option | **Share network access.** Confirm the recipient and authority to share one connection. Verify protected delivery to that device only. Cancel without disclosure. Keep secrets out of the clipboard and explain limits on withdrawal. |
| 122 | Add | FR-N01 | Base | **Metered connections.** Mark one connection as metered. Defer bulk sync and downloads with a visible queue. Keep security updates visible and reachable. Resume once on an unrestricted link. |
| 123 | [Refine][local-privacy-contract] | FR-N04 | Base | **Network visibility.** Start undiscoverable on unknown networks. Switch from home to public and verify that permitted local sharing stops. A familiar network name alone conveys no trust. |
| 124 | [Refine][full-test-release] | FR-N01 | Base | **Connection profiles.** Switch between two saved configurations. Restore the selected addresses and routes only. Forget one and confirm that the associated secrets and overrides disappear. |
| 125 | [Refine][full-test-release] | FR-N01 | Base | **Manual addressing.** Set static addressing and DNS on one connection. Reject incompatible input, preserve the working configuration and return to automatic service without stale routes. |
| 126 | [Refine][adr-release-scope-20261203] | FR-H03 | Base | **Bluetooth visibility.** Separate discoverability from use of paired devices. Time out pairing visibility, retain approved connections and check withdrawal through 307. |
| 127 | [Refine][adr-release-scope-20261203] | FR-H03 | Later | **Bluetooth transfer.** Apply 133 to a supported Bluetooth transport. Confirm recipient and item, reject unsolicited delivery and discard incomplete transfers after interruption. |
| 128 | Add | FR-N01 | Later | **Managed links.** Configure a bridge, isolated VLANs and a bonded link in a test profile. Check separation and link failover and provide local rollback on configuration error. |
| 129 | Add | FR-O02 | Later | **NFS volumes.** Mount an authorised share with required protection. Interrupt a write, distinguish remote loss from local storage and avoid silent redirection or plaintext fallback. |
| 130 | Add | FR-N04 | Option | **Local media sharing.** Expose only selected media to named receivers on an approved network through 131 with an authenticated, protected channel. Test a private sibling item and stop discovery when leaving the network. |
| 131 | [Reuse][full-test-release] | FR-N04 | Base | **Inbound access.** Deny listening by default. Allow one app, interface and approved peer scope. Revoke while active and verify existing and new traffic stop at the enforcement point. |
| 133 | [Refine][full-test-release] | FR-P05 | Option | **Nearby file delivery.** Verify the peer, preview one selected item and require recipient acceptance. Cancel mid-transfer without leftovers, persistent pairing, automatic cloud relay or NAS dependency. |

### Companion devices

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 134 | Add | FR-P03 | Option | **Continue on another device.** Transfer the chosen document and editing position to an approved device. Resume there. Edit both offline and reconcile through existing conflict handling without dropping either revision. |
| 135 | [Refine][adr-release-scope-20261203] | FR-H03 | Option | **Phone camera.** Choose a paired phone as the video source. Indicate capture on both devices and stop on either device, screen lock or link loss without fallback to another camera. |
| 136 | [Refine][adr-release-scope-20261203] | FR-O06 | Option | **Insert a phone scan.** Request one scan for the active document, preview it and accept or cancel. Expose no gallery listing and clear temporary copies after transfer. |
| 137 | Add | FR-H02 | Option | **Tablet display.** Extend the desktop to an approved tablet. Confirm its identity, show a disconnect control and recover all windows through 019 on withdrawal. |
| 138 | Add | FR-U02 | Later | **Shared keyboard and pointer.** Indicate which approved device has focus. Transfer input deliberately, release held keys on switch and stop at either lock without sharing the clipboard. |
| 139 | Add | FR-H03 | Option | **Calls and messages.** Grant calling and SMS separately. Answer a test call and send a test message to a confirmed recipient from the chosen phone. Cancel queued delivery and stop routing on unlink without importing contacts. |
| 140 | Add | FR-P05 | Later | **Phone control.** Limit control to one explicitly approved session visible on both devices. End it from the phone and verify that both video and input stop. Repeat from the computer. Require fresh consent after lock, link loss or expiry. |
| 141 | Add | FR-S03 | Option | **Phone notifications.** Allow one phone app and optionally restrict its alert categories. Verify another app in the same category stays hidden. Redact on lock and during sharing under 208. Clear previews on unlink. |
| 142 | Add | FR-A15 | Later | **Slide remote.** Allow a paired phone to advance only the active presentation. Reject input outside that window and end the grant when the presentation closes. |
| 143 | Add | FR-P05 | Option | **Ring a phone.** Ring only the verified selected phone on request. Provide local stop and bounded timeout. Report an unreachable device without starting location monitoring. |
| 144 | Add | FR-S02 | Option | **Watch-assisted unlock.** Require a separately approved authentication design and deliberate local confirmation. Test authorised unlock, refusal after revocation and independent local recovery. Proximity alone never unlocks the session. |
| 145 | Add | FR-S02 | Option | **Lock on departure.** Opt in for one paired phone. Verify lock on departure, loss indication and manual fallback. Returning must never unlock the session or weaken the idle timer. |
| 146 | Add | FR-N04 | Option | **Home devices.** Pair a chosen local accessory and allow only the named control. Verify offline operation and revocation without vendor enrolment, continuous discovery or internet fallback. |

### Accounts and privacy

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 148 | [Refine][profiles-and-users] | FR-S03 | Later | **Family schedules.** Apply a time allowance and allowed hours to a test child profile and app. Exercise offline use, restart, clock changes and expiry with unsaved work. Limit records to the needed counters. |
| 149 | [Refine][profiles-and-users] | FR-A05 | Base | **Family browsing limits.** Start a new child profile with unsuitable sites and social media closed. Show accessible denial and let a parent open a site. Give the parent a local view of what the child does, with the content that the project owner approves. Test a missing or damaged rule list and another app as a way around. Keep other profiles unaffected and send no browsing report off the device. |
| 150 | [Refine][full-test-release] | FR-P05 | Later | **Lost device.** Enrol recovery explicitly. Separate locating, remote lock and key withdrawal. Test offline expiry and revocation. Keep continuous tracking off and explain undelivered requests. |
| 151 | Add | FR-N04 | Option | **Email aliases.** Create two independent aliases with a chosen mail service. Revoke one, verify delivery to the other and preview outgoing identity to avoid exposing the underlying address. |
| 152 | [Refine][privacy-browser-research] | FR-N04 | Base | **Mail tracking.** Open a test message with external images and receipt requests. Make no automatic tracking requests. Load a selected resource only within explicit sender-specific and network policy. |
| 153 | [Refine][privacy-browser-research] | FR-A05 | Base | **Private browsing.** Isolate private windows from the regular profile. Close the last window and restart after interruption. Check cookies, suggestions and history. Explain retained downloads. |
| 154 | [Reuse][privacy-browser-research] | FR-K03 | Base | **Location access.** Use TASK-APP-RIGHTS to grant one app bounded location access, deny a second and revoke during use. Verify that cached and background reads respect withdrawal. |
| 157 | [Refine][session-and-desktop] | FR-S02 | Option | **Smartcard sign-in.** Test an approved card, removal, cancellation and unavailable reader. Retain independent local recovery. Keep website passkeys and OS credentials separate. |
| 158 | [Refine][full-test-release] | FR-A05 | Base | **Download warnings.** Show origin, type and status before opening. Use local policy for warnings and display unknown status honestly. Do not send file contents, names or URLs to a reputation service. |
| 159 | [Reuse][local-privacy-contract] | FR-K03 | Base | **Protected folders.** Use TASK-APP-RIGHTS to withdraw write access during editing. Attempt a new save and replacement through a helper. Preserve the existing file and report refusal. |

### Storage and recovery

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 161 | [Refine][rubric-v3-proposal] | FR-R03 | Base | **Transfer ownership.** On disposable media, preview retained and removed data, verify recovery readiness and require deliberate confirmation. Test interruption, removal of old access and clean onboarding. |
| 162 | [Refine][full-test-release] | FR-O08 | Option | **Partition changes.** Preview new boundaries and capacity on a disposable disk. Check create, grow and shrink. Refuse unsafe sizes or active volumes and preserve unrelated partitions on failure. |
| 163 | [Refine][full-test-release] | FR-O04 | Base | **Drive health.** Compare healthy, degrading and unavailable readings. Offer independent backup before repair, distinguish missing data from health and verify no automatic destructive action. |
| 164 | [Refine][full-test-release] | FR-O04 | Base | **File system repair.** Inspect a damaged test volume read-only first. Offer a recovery copy and explicit repair only for supported cases. Reopen recovered files and report unresolved loss. |
| 165 | Add | FR-A10 | Option | **Read performance.** Measure reads on a named test volume without changing files. Report sample size, cache state and elapsed time. Stop promptly and avoid recording private paths. |
| 166 | [Refine][full-test-release] | FR-O08 | Base | **Reuse removable media.** Identify a disposable target again before confirmation. Require confirmation before erasure and refuse a swapped or busy target. Verify reinitialisation and disclose any limits of erasure without asserting physical sanitisation. |
| 167 | [Refine][full-test-release] | FR-O05 | Option | **Encrypted images.** Create a protected image through the approved storage service. Use 372 for mounting. Test lock, incorrect credentials and cancellation without a plaintext staging copy. |
| 168 | Add | FR-O02 | Later | **Mirrored storage.** Disconnect one simulated member, show degraded state and verify readable files. Rebuild only onto a confirmed replacement and compare contents. Preserve independent backups. |
| 169 | Add | FR-O08 | Later | **Volume expansion.** Identify the proposed additional device, preview capacity and interrupt expansion. Reopen consistent prior data, report partial state and refuse incompatible members. |
| 170 | [Refine][full-test-release] | FR-B02 | Option | **Boot a snapshot.** Select an authenticated, policy-permitted read-only system snapshot. Refuse an ineligible image and preserve current user data and a working recovery path. |
| 171 | [Refine][full-test-release] | FR-B03 | Option | **Restore points.** Create a point before a selected change, show covered state and restore within version policy. Test insufficient space and preserve later user work separately. |
| 172 | [Refine][full-test-release] | FR-R03 | Base | **Diagnostic startup.** Start a disposable installation with a nonessential service disabled. Keep authentication, accessibility and storage protection active. Return to normal startup with changes explained. |
| 173 | [Refine][full-test-release] | FR-R03 | Base | **Startup recovery.** Recognise repeated failed starts, bound recovery attempts and verify the selected image. On uncertain damage stop at an accessible recovery choice without overwriting user data. |
| 174 | [Refine][full-test-release] | FR-R03 | Base | **Recovery media.** Create and verify independent media before a simulated failure. Check version, destination and recovery without the original disk. Reject an incorrect target before any write. |

### Maintenance and diagnostics

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 176 | [Refine][rubric-v3-proposal] | FR-O06 | Option | **Settings migration.** Use TASK-MIGRATION-UNDO and 191 to transfer selected preferences and apps. Preview omissions, exclude secrets and grants and undo without reversing later edits. |
| 177 | [Reuse][j70-legal-acceptance-mapping] | FR-B03 | Base | **Update timing.** Choose active hours, show the permitted deferral and deadline and protect unsaved work. Use TASK-PATCH-DELIVERY to account for pending restarts and actual completion. |
| 178 | [Refine][driver-architecture] | FR-B03 | Option | **Optional drivers.** List only applicable authenticated choices with version and recovery status from 107. Declining an optional driver must not suppress required security updates. |
| 179 | [Refine][full-test-release] | FR-A10 | Base | **Health overview.** Reuse 109, 163 and 177 in one local report. Show source age and unresolved states separately. Never turn missing checks into an overall success. |
| 180 | [Refine][full-test-release] | FR-A10 | Option | **Component diagnostics.** Run an authorised non-destructive test for one supported component. Distinguish unsupported, interrupted and failed results with an accessible code and local next step. |
| 181 | [Refine][adr-release-scope-20261203] | FR-A10 | Base | **Memory pressure.** Compare per-process usage before and during a controlled workload. Distinguish shared memory and overall pressure and withhold other profiles' activity details. |
| 182 | [Reuse][full-test-release] | FR-A10 | Base | **Inventory export.** Use TASK-HARDWARE-SUPPORT for device data. Preview selected versions and fields, omit identifiers and paths by default and verify cancellation and the actual exported file. |
| 184 | [Reuse][adr-release-scope-20261203] | FR-S03 | Base | **Missed work.** Miss a scheduled backup through suspend. Revalidate permission, cost and power on wake. Run at most once or expose a reason for deferral through 044. |
| 185 | [Refine][rubric-v3-proposal] | FR-S03 | Option | **Event triggers.** Associate a chosen task with one permitted event. Bound repeated events and cancel a pending run on withdrawal. An event confers no additional authority. |

### Applications and managed environments

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 186 | [Refine][full-test-release] | FR-K02 | Option | **Disposable apps.** Launch an eligible app with temporary private storage and no inherited grants. Retain only explicitly exported results after exit or crash and check resource cleanup. |
| 187 | [Refine][full-test-release] | FR-K02 | Later | **Virtual machines.** Start a supported guest under resource limits, checkpoint and restore it. Keep host folders, devices and network unavailable unless separately selected. Reject an incompatible checkpoint. |
| 188 | Add | FR-K02 | Later | **Development containers.** Start two local environments with different toolchains. Isolate processes, storage, network and quotas. Remove one without deleting the other's state or selected source files. |
| 190 | [Refine][roadmap] | FR-U01 | Later | **Terminal sessions.** Open tabs and split panes from distinct profiles. Check focus, working directory, exit and history isolation. Closing a pane must expose pending work and clear secret input. Use [cd13](SUITE-TASKS.md#code) and [tr13](SUITE-TASKS.md#terminal) for a shared editor session. |
| 191 | [Refine][full-test-release] | FR-A11 | Option | **App selection export.** Export selected app identifiers and source references only. Reinstall through existing authenticity checks, report unavailable versions and skip private data and previous grants. |
| 192 | [Refine][full-test-release] | FR-A12 | Option | **Package history.** Inspect an update transaction and reverse it only within current version policy. Reject unsupported reversal and preserve user data and valid dependent packages. |
| 193 | Add | FR-A12 | Later | **System extensions.** List origin, version and permissions separately from apps. Require an approved extension boundary. Test signed update, removal and refused changes without privileged fallback. |
| 194 | Add | FR-B03 | Later | **Updates without restart.** Activate an eligible update without restarting. Verify the running version immediately and again after reboot. Test interrupted activation, recovery and restart-required fallback with 177. |
| 195 | [Refine][adr-release-scope-20261203] | FR-K02 | Later | **Group resource limits.** Set processor, memory and disk budgets for a test group. Exercise one member under load and verify containment, visible pressure and recovery without starving essential services. |
| 196 | Add | FR-K02 | Later | **Compressed memory.** Compare matched workloads with and without compression. Record peak memory, latency and recovery. Verify process separation and resource release after termination. |
| 197 | [Refine][roadmap] | FR-S01 | Later | **Single-app devices.** Limit a managed session to one approved app. Test restart, assistive controls, absence of previous user data and a separate authorised exit. |
| 198 | [Refine][roadmap] | FR-S01 | Later | **Directory accounts.** Join only an explicitly managed profile. Test offline policy, withdrawal, directory outage and independent local recovery. Preserve separate personal sessions. |

### Session, input and collaboration

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 202 | [Refine][adr-release-scope-20261203] | FR-S03 | Option | **Resume selected apps.** Distinguish session restoration from 005. Restore only selected apps after authentication and skip removed apps, private windows and expired document permissions. |
| 203 | Add | FR-U01 | Option | **Window placement rules.** Save size and position for one app in one profile. Apply 019 after a screen change. Keep controls reachable and allow a keyboard reset. |
| 204 | [Refine][rubric-v3-proposal] | FR-S03 | Option | **Per-app language.** Select a supported language for one app. Keep system and other app language unchanged and fall back visibly if the resource disappears. |
| 205 | [Refine][product-and-sovereignty] | FR-S03 | Base | **Regional formats.** Choose date, currency and units independently. Verify display after restart, preserve stored values and keep the interface language unchanged. |
| 206 | [Refine][rubric-v3-proposal] | FR-U02 | Base | **Composed characters.** For a supported layout enter, cancel and correct multi-key sequences. Discard unfinished text on focus change and check the saved Unicode result. |
| 207 | Add | FR-A02 | Option | **Spelling.** Check spelling in two installed languages offline. Undo a correction, keep source text out of network requests and exclude protected input from dictionaries and suggestions. |
| 208 | [Refine][profiles-and-users] | FR-B04 | Base | **Private notifications.** During UC03 share one chosen window. Trigger messages and a call. Check on the receiver that unrelated names, text and overlays stay hidden across focus changes. Repeat for full displays only in the later sharing profile. |
| 209 | [Refine][accessibility-matrix] | FR-S03 | Option | **Quiet exceptions.** Using 014, permit one chosen app or sender while others remain quiet. Remove the exception and verify that lock and sharing still hide private content. |
| 210 | [Refine][accessibility-matrix] | FR-U02 | Option | **Secondary click.** Hold to open a contextual menu without a primary action. Cancel by moving away. Provide equivalent keyboard access and respect timing settings. |
| 211 | [Refine][accessibility-matrix] | FR-U05 | Option | **Spoken shortcuts.** Bind a local phrase to a permitted action. Check ambiguous speech and withdrawal. Require normal confirmation for consequential actions and show microphone use. |
| 212 | [Refine][accessibility-matrix] | FR-H01 | Option | **Touchpad feedback.** Set force threshold and feedback independently on supported hardware. Disable vibration, test after wake and keep a non-pressure alternative usable. |
| 213 | [Refine][full-test-release] | FR-A03 | Option | **Image actions.** Rotate or convert selected files from Files with a preview. On an unsupported format or full destination retain originals and report partial results separately. |
| 214 | [Refine][full-test-release] | FR-O03 | Base | **Undo rename.** Undo a single rename using the identity of the changed item. If the old name is occupied, offer a new name without replacing unrelated work. |

### Media, gaming and power

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 220 | Add | FR-A03 | Option | **Duplicate media.** Compare two exact copies and an edited variant locally. Preview a merge and preserve edits, album references and metadata. Support undo and skip inaccessible items. |
| 221 | Add | FR-A13 | Option | **Offline tickets.** Import only a chosen itinerary or ticket. Show expiry and last refresh offline. Hide codes from lock, background previews and shared surfaces. |
| 222 | Add | FR-A05 | Option | **Feed reader.** Subscribe to selected RSS or Atom sources. Read cached items offline, block automatic third-party media and stop scheduled requests on unsubscribe. |
| 223 | [Refine][cursor-system] | FR-A09 | Option | **Colour sampler.** Use the capture boundary from 024 for one pixel. Return its colour and profile only, honour protected surfaces and end access on cancellation. |
| 224 | Add | FR-A08 | Option | **Function plots.** Plot a function with a discontinuity. Check scale and gaps against reference points, give an accessible value table and report invalid input without losing the expression. |
| 225 | [Refine][capability-matrix] | FR-A13 | Later | **Scripted tasks.** Use the developer profile and 018 for an explicitly selected local script. Preview required rights, enforce time limits and cancel pending runs on change or revocation. Check the pinned routine and live grant together in [fl13 and fl16](SUITE-TASKS.md#workflows). |
| 227 | [Reuse][adr-release-scope-20261203] | FR-H02 | Base | **Mixed display scales.** Move windows, focus indicators and the pointer between differently scaled displays. Verify target positions, text and clipping before and after reconnect. |
| 228 | [Refine][roadmap] | FR-H02 | Later | **Per-app graphics device.** Choose a supported processor for one app. Show the effective device and test removal or unavailability without data loss or weakening device isolation. |
| 229 | [Refine][adr-release-scope-20261203] | FR-H02 | Later | **Game latency.** Compare matched input-to-display measurements under load with and without the selected mode. Preserve thermal limits, assistive controls and background task quotas. |
| 230 | [Refine][adr-release-scope-20261203] | FR-H01 | Option | **Controller vibration.** Address each supported controller separately in UC06. Disable feedback and verify disconnect, focus loss and exit stop it without affecting other players. |
| 231 | [Refine][hardware-targets] | FR-S05 | Option | **Hibernation.** Persist only protected session state on supported storage. Never persist usable keys or plaintext. Simulate power loss, require authentication and refuse stale or unreadable state without reviving grants. |
| 232 | [Refine][hardware-targets] | FR-S05 | Option | **Backup power.** Simulate a NAS losing mains power with an external battery. At the configured threshold flush writes and shut down safely. Verify contents on restart and report missing readings. |
| 233 | [Refine][hardware-targets] | FR-S05 | Option | **Network wake.** Keep remote wake disabled initially. Enable a supported wake source in a chosen profile. Verify other networks cannot enable it and wake grants no session access. |
| 234 | [Refine][hardware-targets] | FR-S05 | Option | **Timed power events.** Schedule a supported wake or shutdown across a clock change. Cancel before execution, preserve unsaved edits and require normal authentication after wake. |
| 235 | Add | FR-S05 | Option | **Presence dimming.** Use an opted-in local sensor without retaining images or movement history. Dim on departure, restore brightness on return and verify that a locked session stays locked. |
| 236 | [Reuse][device-families] | FR-A10 | Base | **USB-C limitations.** With TASK-HARDWARE-SUPPORT, compare a capable dock with constrained power, display and data paths. Report only known causes, mark uncertainty and retest after replacement. |
| 237 | Add | FR-S05 | Option | **USB device sleep.** Suspend an idle accessory while another device writes. Verify active transfers continue and wake or detach leaves both data and permissions consistent. |

### Connections, browser and accounts

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 238 | [Refine][full-test-release] | FR-N01 | Base | **Preferred connection.** Choose between two usable routes. Lose the preferred one during transfer and apply 122 and 123 before fallback. Preserve destination limits on return. |
| 239 | [Refine][profiles-and-users] | FR-S02 | Option | **Face sign-in.** Require a separately approved local authentication design. Test cancellation, unavailable camera, deletion of enrolment and accessible fallback without retaining raw frames. |
| 241 | [Refine][adr-release-scope-20261203] | FR-A10 | Base | **End a stalled app.** Identify one unresponsive process, warn of unsaved changes and terminate only the authorised target. Release grants and recover other work without restarting the session. |
| 242 | [Refine][full-test-release] | FR-A10 | Base | **Compare boots.** Compare two local, bounded diagnostic runs. Distinguish missing events from success, redact identifiers and restrict another user's records and exports through 182. |
| 243 | Add | FR-O08 | Option | **Partition copy.** Confirm a disposable source and an empty target. Refuse insufficient space or changed identity. Interrupt a copy, verify the source and compare completed target contents before use. |
| 244 | [Refine][full-test-release] | FR-R03 | Option | **Online recovery.** Keep offline recovery available. After explicit network selection obtain only an authenticated, eligible repair image. Handle interruption without sending diagnostic or user content. |
| 247 | [Refine][local-privacy-contract] | FR-O02 | Later | **Network drive reconnect.** On login reconnect only an explicitly saved share after checking identity, access and network policy. Stay usable offline and stop retrying on removal or withdrawal. |
| 248 | [Refine][adr-release-scope-20261203] | FR-H03 | Option | **Accessory charge.** Show charge and sample age for the selected supported accessory. Mark stale values after disconnect and drop its identifying details on forget. |
| 249 | [Refine][rubric-v3-proposal] | FR-O06 | Option | **Browser import.** Use TASK-MIGRATION-UNDO for separately selected bookmarks and history. Preview duplicates, omit cookies, secrets and active sessions and preserve later edits on undo. |
| 250 | [Refine][privacy-browser-research] | FR-A05 | Base | **Browser profiles.** Use the same test site in work and personal profiles. Verify isolation of storage, history, downloads, suggestions and grants through restart and profile removal. |
| 251 | [Refine][privacy-browser-research] | FR-A05 | Base | **Site exceptions.** Grant one origin a time-limited playback or popup exception. Check another origin, expiry and immediate withdrawal without changing tracking protection or device rights. |
| 253 | [Refine][full-test-release] | FR-A11 | Option | **Website shortcuts.** Create and remove a labelled web entry through the approved browser. Display its origin, enforce existing site grants and never treat it as an authenticated system package. |
| 254 | Add | FR-A05 | Option | **Reading view.** Render a long article locally with headings, captions and keyboard navigation. Restore reading position on exit and avoid new third-party fetches. |
| 255 | Add | FR-A05 | Option | **Shared tab groups.** Preview chosen addresses and recipients, exclude private pages and sensitive URL data and share no session state. Verify concurrent edits, withdrawal and offline conflicts. |
| 256 | [Refine][profiles-and-users] | FR-K03 | Option | **Local groups.** Grant one local group access to a selected resource. Remove one member during use and verify withdrawal without changing unrelated grants or sharing private home folders. Include a family folder beside four private profiles. |
| 257 | [Refine][capability-matrix] | FR-S03 | Option | **Service accounts.** Connect a chosen service to one profile. Authorise mail independently of contacts and calendars. Disconnect one scope and stop its background jobs without changing local login. |

### Interaction, printing and notifications

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 261 | [Refine][rubric-v3-proposal] | FR-U02 | Option | **Word suggestions.** Switch between installed input languages and verify local suggestions. Clear learned words, disable learning and exclude private, secret and other users' text. |
| 262 | Add | FR-U05 | Option | **Real-time text.** Start a clearly indicated live text call with a consenting peer. Check character order, corrections, interruption and stop. Never send text from another field or silently log it. |
| 263 | Add | FR-U05 | Option | **Name alerts.** Use an explicitly enabled microphone to recognise a chosen test name locally. Test false positives, mute and withdrawal. Stop processing and retain no audio history. |
| 265 | [Refine][cursor-system] | FR-U02 | Option | **Middle-click paste.** Opt in for non-sensitive selections only. Use the existing clipboard broker with a fresh focus and permission check. Reject stale selection, lock or revoked access, without history. |
| 266 | Add | FR-U01 | Option | **Menu visibility.** Hide and restore the menu by keyboard, pointer and screen reader. Preserve focus and retain access to trusted privacy and stop indicators. |
| 267 | [Refine][capability-matrix] | FR-A02 | Option | **Desktop note.** Pin a chosen local note to one desktop. Respect 052 and 208, hide content on lock and unpin without deleting the original. |
| 269 | Add | FR-O06 | Option | **Optical writing.** Preview the selected files and target disc. Use test media to verify finalisation and readback. Report incomplete writes and warn when content cannot be withdrawn. |
| 270 | [Refine][rubric-v3-proposal] | FR-O06 | Base | **Multi-page scanning.** Select a scanner and assemble ordered pages into one local document. Interrupt between pages, resume without duplicates and discard temporary scans on cancellation. |
| 271 | [Refine][capability-matrix] | FR-A13 | Option | **Printer presets.** Save, rename and delete one preset per user and printer. Exclude document names. Revalidate it when device capabilities change before submitting through 101. |
| 272 | Add | FR-O06 | Option | **Cable music sync.** Preview selected tracks and the identified destination. Interrupt the cable and resume once. Preserve unrelated music and never infer permission to erase the device. |
| 273 | [Refine][profiles-and-users] | FR-S01 | Base | **Account roles.** Support administrator, user and child, with several administrators at once. Refuse an administrator the content of every other profile. Access to the files of a child stays refused until it is decided. Refuse the administrator role for a child if that [proposal](PROFILES-AND-USERS.md#child-profile) is approved. Distinguish a single approved action from changing an account role. Require explicit administrative approval, withdraw elevated rights promptly and preserve an independent recovery route. |
| 276 | [Refine][accessibility-matrix] | FR-S03 | Option | **Alert sounds.** Preview, replace or silence the local alert sound. Keep visual or tactile equivalents and verify profile-specific behaviour after restart. |
| 277 | [Refine][capability-matrix] | FR-S03 | Option | **Calibration reminder.** Use the recorded calibration date from 097 or 317. Prompt locally only when due, permit dismissal and avoid invented expiry when the date is unknown. |
| 278 | [Refine][rubric-v3-proposal] | FR-A13 | Base | **Print selection.** Preview range, order and supported paper size. Reject an invalid range before queuing. Verify physical order and quantities using the same job as 101. |
| 281 | [Reuse][accessibility-matrix] | FR-U01 | Base | **Notification actions.** Invoke one action by keyboard and open the correct app and item. Check current authority on activation. Expired actions and repeated activation must have no side effects. |
| 284 | Add | FR-S03 | Option | **Screen saver.** Choose a bundled local idle display. Keep private media hidden by default. Check that activation and dismissal never delay or dismiss the actual lock. |

### Apps and shared content

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 286 | [Refine][full-test-release] | FR-A11 | Option | **Reinstall from library.** Select a previously acquired app from a private local list. Reuse 191, recheck source and current eligibility and start without restored grants. |
| 287 | Add | FR-A13 | Option | **Personal avatars.** Create an avatar locally, preview precisely what a recipient gets and provide a text alternative. Strip source image metadata and support local deletion. |
| 289 | [Refine][full-test-release] | FR-L02 | Option | **Screen context.** Use 024 to preview a bounded selection before giving it to local inference. Mask protected content, prohibit continuous capture and discard transient context on cancel. |
| 290 | Add | FR-A07 | Option | **Shared playback.** Pair consenting peers and synchronise play, pause and seek for independently available media. Exchange only required timing and item data. Stop updates when either leaves. |
| 291 | Add | FR-A06 | Option | **Podcasts.** Use 222 for source selection. Download one episode on request, resume offline and verify unsubscribe stops downloads. Respect 122 and let the user remove listening progress. |
| 292 | Add | FR-O05 | Option | **Private journal.** Write offline using 052 for locked entries. Test protected search, a deliberate selective export and deletion with clear limits for backups. Exclude automatic location collection. |
| 293 | Add | FR-A05 | Option | **Watchlists.** Keep a chosen list locally. Use a selected data source only after network authorisation. Show timestamps and stale values offline. Remove the list and stop refreshes. |
| 294 | Add | FR-P04 | Option | **Voluntary location sharing.** Use a consenting person's fictional location for one recipient and duration. Show the point on a map and a visible stop control. Verify expiry and withdrawal with no location history or stale point presented as current. |
| 295 | Add | FR-A05 | Option | **Weather.** Use a manually chosen city with location denied. Show provider and update age. Test offline display and remove the city and its scheduled requests together. |
| 296 | [Refine][adr-release-scope-20261203] | FR-A03 | Option | **Camera photos.** Start preview with visible camera use. Save only a confirmed shot to the chosen destination. Cancel without a stored frame and stop the sensor on lock. |
| 297 | Add | FR-A07 | Later | **Optical playback.** Play an unrestricted test disc, select audio and captions and handle removal. Explain unavailable formats without seeking an external playback service. |

### Assistive workflows and devices

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 298 | [Refine][accessibility-matrix] | FR-U05 | Option | **Camera magnifier.** Select an authorised camera, adjust zoom and freeze locally. Keep frames transient, indicate capture and release the camera on exit, lock or withdrawal. |
| 299 | [Refine][accessibility-matrix] | FR-U05 | Base | **Read selection.** Speak only the selected accessible text locally. Pause and stop by keyboard and stop on profile change. Exclude masked fields and respect the active screen reader. |
| 301 | [Refine][accessibility-matrix] | FR-U05 | Base | **Accessibility shortcut.** Open the existing accessibility controls from sign-in, session and recovery by keyboard. Announce state and restore prior focus when dismissed. |
| 302 | [Reuse][full-test-release] | FR-U05 | Base | **Accessible backup and restore.** Use the same 042 and 043 runs using only keyboard and screen reader. Verify source, destination, exclusions, conflict choice and restored content without exposing secrets. |
| 303 | [Reuse][full-test-release] | FR-U05 | Base | **Accessible pairing.** Run 337 and 307 with speech and keyboard alone. Distinguish similar device names, verify both endpoints and reach cancellation without unauthorised disclosure. |
| 304 | [Refine][rubric-v3-proposal] | FR-A13 | Base | **Printer setup.** Add a chosen supported printer, edit its local name and location and remove it. Verify the destination after reconnect. Keep discovery and publishing independent. |
| 305 | [Reuse][rubric-v3-proposal] | FR-A13 | Base | **Paper jam.** Use a blocked job from 101. Indicate the actual interruption and uncertain page state. Resume after clearing the fault or cancel without silent duplicate submission. |
| 306 | [Reuse][full-test-release] | FR-H03 | Base | **Wi-Fi after sleep.** Sleep during a transfer. Reconnect only to an approved network, preserve active restrictions and explain a missing adapter, expired access or unavailable link separately. |
| 307 | [Refine][adr-release-scope-20261203] | FR-H03 | Base | **Forget an accessory.** Distinguish disconnect from forgetting. Remove local pairing material and stop automatic reconnection after restart. A new connection requires a fresh pairing decision. |
| 310 | [Refine][profiles-and-users] | FR-S05 | Base | **Display timeout.** Set display-off and lock timers independently. Wake before and after the lock deadline, verify that hidden content stays protected and test accessible controls. |

### Power, media and sharing

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 314 | [Refine][hardware-targets] | FR-S05 | Base | **Critical battery.** Drain a simulated battery during editing. Give accessible warnings, preserve work and stop safely. Verify locked restart and recovery, then repeat on the named hardware profile. |
| 315 | [Refine][device-families] | FR-S05 | Base | **Thermal control.** Apply a bounded workload and observe temperature, throttling and recovery. Handle missing sensors conservatively. Confirm limits on the exact approved hardware. |
| 316 | [Refine][full-test-release] | FR-H02 | Base | **Audio destination.** Choose a speaker and switch during playback. Identify the active sink, handle detach and keep private audio paused before rerouting to a public output. |
| 317 | [Refine][capability-matrix] | FR-H03 | Option | **Peripheral calibration.** Use reference input or printed targets for a supported camera, scanner or printer. Bind the measured profile using 096, verify 339 and preserve the previous profile on error. |
| 318 | [Refine][rubric-v3-proposal] | FR-A13 | Option | **Special paper.** Use 278 to preview an envelope or custom size. Verify orientation and printable area. Reject unsupported media before feeding paper. |
| 319 | [Refine][adr-release-scope-20261203] | FR-H01 | Base | **Basic touchpad.** Exercise two-finger scrolling and tap-to-click on the reference laptop. Toggle each separately and check accidental contact while typing and after wake. |
| 320 | [Refine][capability-matrix] | FR-U01 | Option | **Calendar in the shell.** Show upcoming items from selected calendars in local time. Update after offline edits, hide private details on lock and remove stale items when access ends. |
| 322 | [Refine][local-privacy-contract] | FR-L02 | Option | **Local image generation.** Use a selected, authenticated local model and explicit prompt. Test insufficient resources, cancellation and removal without network inference, retained prompt or implicit saving. Apply [ge02, ge11 and ge13](SUITE-TASKS.md#spectrum) to model limits, retention and export. |
| 323 | [Reuse][full-test-release] | FR-P04 | Base | **Received items.** Open a shared item through an eligible app with item-scoped access. Refuse an unavailable handler, refresh on withdrawal and remove stale listings and previews. |
| 324 | Add | FR-A12 | Option | **Subscription overview.** List only selected, supported recurring services with source and renewal date. Separate hiding from confirmed cancellation. Simulate an unavailable provider without initiating payment. |
| 325 | [Refine][full-test-release] | FR-P04 | Option | **Household removal.** Remove one member of 062 and check remaining access, future revisions and key changes on reconnect. Explain retained independent copies and preserve unrelated memberships. |

### Accessible workflows and device settings

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 326 | [Refine][accessibility-matrix] | FR-U05 | Option | **Touch timing.** Adjust hold delay and repeated-touch filtering. Test intentional and unintended repeats separately, allow cancellation and retain a reachable reset without timed gestures. |
| 327 | [Reuse][accessibility-matrix] | FR-U05 | Base | **Gesture alternatives.** Expose equivalent controls for every supported gesture, including 355, 344 on touchscreen devices and, where offered, 087. Complete each with one pointer or the keyboard, including cancellation and focus recovery. |
| 329 | [Reuse][full-test-release] | FR-U05 | Base | **Accessible updates.** Complete 177 by keyboard and screen reader without visual help. Announce version, timing, progress, failure, recovery and running version after restart in the existing update run. |
| 330 | [Reuse][full-test-release] | FR-U05 | Base | **Accessible support.** Navigate local help and a synthetic report by keyboard and screen reader. Review redacted contents and destination, cancel or submit to a test endpoint and hear the result. |
| 332 | [Refine][adr-release-scope-20261203] | FR-H02 | Base | **Mirror and extend.** Test cloning and extension separately on supported local displays. Preview the change, retain a usable confirmation path and recover through 019 on detach. |
| 334 | [Refine][full-test-release] | FR-O07 | Option | **Search sources.** Disable one app as a search source. Remove its names, counts and suggestions and preserve others. Re-enabling cannot override current object permissions. |
| 335 | [Refine][accessibility-matrix] | FR-U05 | Option | **Caret blinking.** Set slower blinking or a steady caret. Preserve visibility, text selection and reduced-motion choices across apps and after restart. |
| 336 | [Refine][full-test-release] | FR-N01 | Base | **Wi-Fi preference.** Prioritise one approved network and disable automatic joining for another. After restart and link loss check identity and never silently rejoin the excluded network. |
| 337 | [Reuse][adr-release-scope-20261203] | FR-H03 | Base | **Pairing request.** Open a bounded pairing window using 126. Identify and confirm the intended device, reject another request and test timeout with no residual pairing. |
| 338 | [Refine][rubric-v3-proposal] | FR-A13 | Option | **Paper source.** Submit 318 or 278 using a specific tray. Detect wrong or unavailable stock and wait for an explicit choice before substitution. |
| 339 | [Reuse][capability-matrix] | FR-H02 | Option | **Colour verification.** Apply a known test profile via 096, compare controlled samples before and after and detect disabled conversion. Restore the original device mapping afterward. |

### Touch, pointer and file selection

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 344 | [Refine][device-families] | FR-H01 | Base | **Touch navigation.** Required on every supported device with a touchscreen, including laptops and desktops, and not applicable without one. The complete release needs it; the first installable image does not. Navigate, select, scroll and cancel with touch across the system, including sign-in and recovery, with the on-screen keyboard from 076. Report touch, pen and mouse input as distinct types. Test rotation, unintended contact and a non-touch route through 327. |
| 346 | [Refine][hardware-targets] | FR-S05 | Base | **Idle dimming.** Dim before the 310 deadline, restore brightness on activity and test a long presentation under 115. Neither brightness nor a deferral changes the lock policy. |
| 347 | [Refine][adr-release-scope-20261203] | FR-H01 | Option | **Camera cards.** Use 045 through a supported reader. Detect a read-only card and removal during import. Preserve originals, report partial results and verify safe ejection. |
| 348 | [Reuse][full-test-release] | FR-U05 | Base | **Accessible browsing.** Run the existing browser journey with a screen reader. Navigate headings and forms, correct an error and handle download refusal without losing focus or announcing masked input. |
| 350 | [Refine][capability-matrix] | FR-O06 | Option | **Colour profile exchange.** Export one selected profile without private device identifiers. Import through 096 on another supported device and reject incompatible data without changing active settings. |
| 355 | [Reuse][accessibility-matrix] | FR-H01 | Base | **Touchpad drag.** Tap, hold and drag a file. Cancel mid-drag or disconnect the device. Release held state, retain the original and provide the 327 alternative. |
| 357 | [Reuse][local-privacy-contract] | FR-O06 | Base | **Photo location removal.** Default to a shared copy without location. Preview metadata and inspect the received file, including embedded previews. Preserve the local original and require explicit inclusion. |
| 359 | Add | FR-U02 | Later | **Phone touchpad.** Apply 138 to a paired phone as a pointer only. Keep keyboard, files and clipboard out of scope. Stop locally and verify input ends on either lock. |
| 360 | Add | FR-A01 | Option | **Select by pattern.** Preview matches and their count for `*.pdf` among mixed suffixes. Select all matches and only those matches. Test no matches and cancellation without modifying files or selecting inaccessible entries. |
| 361 | [Refine][native-input] | FR-H01 | Option | **Pointer motion.** Set speed and acceleration independently where supported. Check precision and reach across displays, profile persistence and keyboard reset. |
| 362 | [Refine][cursor-system] | FR-U05 | Option | **Locate pointer.** Find a pointer across displays by key or optional trail. Respect reduced motion, avoid retained movement history and provide a stationary cue. |
| 363 | [Refine][cursor-system] | FR-U02 | Option | **Hide pointer on typing.** Hide only while typing if enabled, restore on movement and respect the keep-visible preference. Never obscure keyboard focus or the text caret. |
| 364 | [Refine][accessibility-matrix] | FR-U05 | Option | **Drag without holding.** Latch a selection with one action and release it with another. Cancel on focus loss or lock and verify no accidental drop, including after device removal. |
| 365 | Add | FR-U02 | Option | **Scroll without activation.** Scroll the window under the pointer while editing elsewhere. Send subsequent text to the original field and respect modal and secure input boundaries. |
| 366 | [Refine][native-input] | FR-H01 | Option | **Wheel controls.** Change direction and step size, then check vertical and supported horizontal movement. Preserve separate touchpad settings and offer a reachable reset. |
| 367 | Add | FR-U05 | Option | **Pointer positioning.** Leave automatic positioning off initially. Test a chosen default button with and without the aid. Never activate it automatically or reposition over consent or destructive actions. |

### Video, language input and advanced storage

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 368 | Add | FR-A07 | Option | **Floating video.** Move, resize and dismiss a browser video by keyboard while using another app. Restore focus, respect source closure and keep trusted indicators visible. |
| 369 | Add | FR-H03 | Later | **Video-only casting.** Reuse receiver verification from 099. Send only the selected video and chosen sound. Check that messages and other windows stay local during pause, switch and disconnect. |
| 370 | [Refine][capability-matrix] | FR-U02 | Option | **Chinese handwriting.** Recognise touchpad strokes locally with a selected language pack. Choose or cancel a character, clear strokes on focus change and keep them out of learning by default. |
| 371 | [Refine][rubric-v3-proposal] | FR-U02 | Option | **Japanese conversion.** Compose kana and choose, revise or cancel a kanji candidate in editing, file names and search. Discard uncommitted text on focus change without sharing candidates. |
| 372 | [Refine][decisions] | FR-O02 | Option | **Virtual disks.** Create a bounded image and attach it as an authorised local volume. Test read-only access, invalid images, busy detach and clean removal without affecting the host volume. |
| 373 | Add | FR-B02 | Later | **File-backed startup.** Boot an eligible system image from a file on disposable storage without a guest machine. Preserve verified boot policy, refuse invalid images and recover the original selection. |
| 374 | [Refine][interaction-principles] | FR-O02 | Option | **Persistent volume names.** Give one volume a stable name and reconnect it. Detect a different device with the same label, avoid automatic trust and keep manual mount details optional. |
| 375 | Add | FR-O02 | Later | **iSCSI client.** Attach a protected, authorised remote block volume. Interrupt a write and verify consistency and explicit errors. Refuse unverified targets and unprotected personal storage. |
| 376 | Add | FR-O02 | Later | **Multiple storage paths.** Exercise two verified paths to the same test volume in 375. Lose one during writes, confirm a single device identity and compare the recovered data after failover. |
| 377 | Add | FR-N02 | Later | **Local DNS service.** Serve test names and bounded cached answers on one selected isolated interface. Check expiry, shutdown and refusal on other interfaces. Keep client lookups separate and retain no query history by default. |
| 378 | Add | FR-N01 | Later | **Local DHCP service.** On an isolated test network, issue distinct leases to two clients. Test renewal, expiry, conflicts and shutdown. Send no offers on other interfaces and discard expired client data. |

## Additions of 23 December 2026

These planned cases extend the comparison above after a review of phone,
tablet, laptop and desktop functions. None is implemented or accepted. The
execution rules, profiles and privacy checks above apply unchanged. No phone or
tablet profile exists yet, so its cases stay in Later and create no blocker for
the current release. Case 344 is Base on devices with a touchscreen under
the [scope amendment of 23 December 2026](../decisions/ADR-RELEASE-SCOPE-20261203.md). References elsewhere to 299 cases mean the
comparison only. Case 149 moved from Later to Base through the
[profile decision of 23 December 2026](PROFILES-AND-USERS.md#profile-kinds).

| Work | Base | Option | Later | Total |
|---|---:|---:|---:|---:|
| Refine | 0 | 2 | 2 | 4 |
| Add | 0 | 7 | 13 | 20 |
| Total | 0 | 9 | 15 | 24 |

### Additional desktop and shared outcomes

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 379 | Add | FR-U02 | Option | **Clipboard history.** Keep recent copied items for one profile, pin one and paste as plain text. Exclude passwords, one-time codes and protected content. Clear unpinned items on lock. Deliver one item to one app per action. |
| 380 | Add | FR-O07 | Option | **Tolerant search.** Find an app, setting and file despite one typing error or a missing accent in each supported language. Rank exact matches first and show the kind and source of every result. |
| 381 | Add | FR-S02 | Option | **Fingerprint sign-in.** Share the separately approved authentication design with 239. Cover separate readers and sensors under the display. Test repeated failure, removal of enrolment and fallback to the PIN or password. Never expose fingerprint data to apps. |
| 382 | [Refine][accessibility-matrix] | FR-U05 | Option | **Dwell selection.** Activate a control by holding the pointer still for a chosen time. Show progress, allow cancellation and offer other click types. Combine with 069. Require a separate deliberate confirmation for consent and destructive actions. |
| 383 | Add | FR-O06 | Option | **Compressed archives.** List an archive before unpacking and extract selected items in an isolated process. Refuse paths outside the destination, links that escape it and output beyond stated limits. Leave no partial result after cancellation. |
| 384 | Add | FR-H01 | Option | **Touchpad with a mouse.** Optionally disable the touchpad while a mouse is connected. Restore it immediately on disconnect, sleep recovery or a failed mouse. Leave the option off initially. |
| 385 | Add | FR-H02 | Option | **External display brightness.** Adjust a supported external display and restore the value on reconnect. Identify unsupported displays and never leave a display unreadable. |
| 386 | Add | FR-K03 | Later | **Shared camera use.** Let two approved apps use one camera at the same time. Ask per app, name both in the trusted indicator and stop one without interrupting the other. |
| 387 | [Refine][local-privacy-contract] | FR-K03 | Option | **Contact picker.** Give an app only the contact and fields chosen in a trusted picker. Deny listing, counting and later access. Reuse the field selection from [co02](SUITE-TASKS.md#contacts). |
| 388 | Add | FR-A02 | Option | **Voice typing.** Dictate into an ordinary text field with a local model while still typing. Show text during speech, support punctuation and corrections, and name unsupported languages. Exclude secret fields and keep no audio. Share results with w29 in [Writer](SUITE-TASKS.md#writer). |

<a id="network-games-and-remote-control"></a>
### Network, games and remote control

The [scope amendment of 23 December 2026](../decisions/ADR-RELEASE-SCOPE-20261203.md#amendment-20261223-functions)
adds these cases. Base here means required for the first complete PC version.
The [amendment of 1 January 2027](../decisions/ADR-RELEASE-SCOPE-20261203.md#amendment-20270101-games)
sets the order for games. Case 405 moved to Later by decision of the project
owner. The order, the steps and the checks are the implementation reading of
these decisions. The first installable image does not wait for these cases. Each step
is useful by itself and can ship without the next one. The table of additions above counts
the review of functions and does not include cases 403 to 408.

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 403 | Add | FR-O02 | Later | **Network folders.** Open a chosen share on an existing file server from Files. Say before connecting that the server owner can read what is stored there. Interrupt a write, lose the server, change its identity and revoke the grant. Never report an unconfirmed write as saved. |
| 404 | Add | FR-N01 | Base | **Private connection.** Import or enter one VPN configuration, show which traffic it will carry and connect. Refuse an invalid configuration and a wrong peer key. Drop the tunnel, change network and wake from sleep. Assigned traffic stops until the tunnel returns or the user ends it. Check names and IPv6 for leaks at an independent observation point. |
| 405 | Add | FR-A07 | Later | **Play from another PC.** Not a step towards native games. Pair one own PC, show its game with sound and send controller, keyboard and pointer input to it. Refuse an unknown or imitated PC. Measure the delay from input to picture against a limit fixed in advance. Lose the connection, the controller and the focus. No input reaches the other PC after that. |
| 406 | Add | FR-H02 | Base | **Graphics driver.** Run one named graphics device through its own driver process. Show accelerated drawing by a native test app, then reset the device, send invalid commands and end the driver. The desktop returns through the basic display path without loss of unsaved work. |
| 407 | Add | FR-K02 | Base | **Closed game environment.** Install and run one named title that was made for another system, in an environment without access to personal files, other apps or the local network. Grant one save folder, one controller and one destination, then revoke each. Remove the environment and keep only the saves that the user chose. |
| 408 | Add | FR-S02 | Base | **Remote control of an own PC.** Turn it on for one own device after full sign-in. Show at all times on the controlled PC that it is in use and by which device. Stop it there with one action. Test an unknown device, a repeated attempt, a locked session, another profile and a lost connection. |

| Step | Needs first | Remains open before implementation |
|---|---|---|
| 403 | Installation, sign-in, FR-N04 | A decision on the [privacy contract](../LOCAL-PRIVACY-CONTRACT.md), which allows personal data off the device only as client-side ciphertext; allowed sign-in methods; and whether servers without encryption are refused |
| 404 | Installation, sign-in, FR-N04, key storage (B01, B02) | Protocol and library; WireGuard is the candidate named in the scope decision |
| 405 | FR-N04, sound output and controllers (H02, H03), video decoding (FR-A07) | Streaming protocol, and who supplies the program on the other PC |
| 406 | Driver isolation, DMA protection, interrupt remapping, a device fault that does not stop another device, and one chosen physical device (H03) | Exact device, firmware terms and the [investigation order](../driver-knowledge/GPU.md#proposed-gpu-investigation-order) |
| 407 | Threads, scalable memory and package loading (shared with the browser); an enforced process boundary with its own isolation review; 406 only for a title that needs a graphics device; FR-A11 | Own decision and isolation review for the environment, and the first title (COMP01) |
| 408 | Accepted FR-S02 sign-in, FR-N04, UC03 window sharing extended to the full screen for this case only | Connection route, second factor and an independent security review |

Security limits:

- **403.** Parse server replies in a separate process that reaches one server
  and holds no personal documents. Require signed messages, refuse guest access
  and obsolete protocol versions, and never lower the protection silently. Keep
  passwords in the key service. A share is an exchange place, not personal
  storage: no automatic synchronisation or unencrypted backup goes there.
- **404.** The tunnel grants no app network access that FR-N04 refused. Keys
  stay in the key service. No provider is selected or suggested in advance. State
  that the VPN operator can see traffic, and do not claim anonymity or
  protection against quantum computers without evidence.
- **405.** Input goes to the other PC only while its window has focus. The
  secure attention key always stays local. Decode the picture in a process
  without file access. The other PC receives no files, clipboard or microphone.
- **406.** The kernel grants the driver only its own device, memory and
  interrupts. Clear graphics memory between apps. An app never submits
  commands without validation.
- **407.** The environment does not replace the kernel of Baryon OS and does
  not weaken its isolation. Each graphics, sound, input, network and file
  grant is separate. The user obtains a store client from its own maker and
  accepts those terms. The project does not bundle, imitate or modify one
  without consent.
- **408.** Off by default, and unavailable for guest and child profiles. No open
  administration port or automatic router change. The lock screen, secrets and
  administrator approval are neither shown nor operated remotely. Local input
  has priority. Keep a local record of start, device and end.

Not possible or not promised: titles whose anti-cheat needs its own kernel
driver, titles whose maker refuses other systems, and copy protection that does
not work in the environment. Show this before installation. Every reused
component needs a provenance and licence check. Code under a strong copyleft
licence must not be linked into proprietary components; use as a separate
component needs its own licence review.

<a id="received-files-and-withdrawn-apps"></a>
### Received files and withdrawn apps

These cases cover harmful files. Isolation is the main protection: it limits
what a harmful file can reach. A list recognises only what is already known.
Case 409 refines the bounded reading that FR-A03 and FR-A04 already require.
Placing it in Base is the coordinator's reading of the wish of the project
owner for a complete and secure PC, not a separate owner decision. Case 410
follows step H2 of the [Haven decision](../decisions/ADR-HAVEN-STORE-20261222.md)
and is therefore Later. Refusing a new package from a withdrawn source is
already part of HV-01 and stays in the current release. Case 410 adds only the
signed list that distributes withdrawals. Installation and sign-in come first. The first
installable image does not wait for any of these cases. The table of additions
above does not include cases 409 to 413.

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 409 | [Refine][full-test-release] | FR-A04 | Base | **Open apart.** Open one received image or PDF in a new reader process that can read only that file and returns only pictures or text. Open a manipulated file and check that the reader refuses it or ends cleanly. Separately, run a test reader with the same rights that itself tries the network, another file, the clipboard, keyboard input, stored keys and storage. Exceed the memory and time limits. Every attempt is refused, other files and running apps are unchanged and no reader process remains. Share the image run with FR-A03. |
| 410 | Add | FR-A11 | Later | **Withdrawn apps.** Receive a signed list of withdrawn apps and app sources. Fetch it in full, without an identifier or the names of installed apps. Refuse a new installation or update and state the reason. An installed app stays launchable under [ADR-056][decisions]. Show a warning before it starts and keep the documents of the user. Reject a wrong signature, an older list and an entry for a component of the signed system. |
| 411 | Add | FR-A05 | Option | **Recognition list updates.** Fetch the complete signed list without an identifier or a question about a file. Compare the request contents of two devices with different files, before encryption. They are identical and hold no stable identifier. Reject a wrong signature, an older version and an oversized list. Show the date of a list that is out of date. |
| 412 | [Refine][full-test-release] | FR-A05 | Option | **Compare on arrival.** Extend 158 with a list on the device. Test a listed file, the same file with one byte changed, an encrypted archive and an unlisted file. Never call a file safe, never delete it and send nothing. |
| 413 | Add | FR-A05 | Later | **Pattern rules.** Run reviewed rules in a process without network access or other files. Measure misses and false alarms on a fixed test set before use. Reject a rule without a recorded licence. A rule that is too slow or fails ends only its own process. |

| Case | Needs first | Remains open before implementation |
|---|---|---|
| 409 | Installation, sign-in, process isolation (FR-K02) and a bounded reader for each file type (FR-A03, FR-A04) | Memory and time limits per file type, and how Files starts and ends the reader |
| 410 | Installation, sign-in, FR-A11, FR-N04, Haven step H2 and a list signature check | Who signs the list, which is a new trust boundary for the project owner to decide. Refusing to start an installed app would change ADR-056 and needs its own owner decision |
| 411 | FR-N04 and a list signature check | Signing authority and rhythm, which is a new trust boundary for the project owner to decide; the source of the entries with its licence; and how the age of a list is known without a trusted clock |
| 412 | 158, 411 and a download route that saves to Files | Behaviour for child profiles and for archives that a reader unpacks under 383 |
| 413 | 412 and a separate trial with harmless test files | Rule engine, its memory use and the licence of each rule |

The list signature check can reuse the reviewed verification code of the
[signed updates](B03-SIGNED-UPDATES.md). It needs its own key and its own stored
lowest accepted version. The keys and version floor of system updates do not
apply to a list.

Security limits:

- **409.** Start one reader per file and discard it afterwards. A fault in the
  kernel can still break the isolation. A file that the user opens in an
  ordinary app for editing leaves this protection and can reach what that app
  may reach. Show that difference before the choice.
- **410 and 411.** A list can only warn or refuse a new installation or update.
  It never runs code, deletes a file, grants a right or affects a component of
  the signed system. The server still sees a network address and a time. State
  this in the explanation.
- **412.** Separate the process that fetches a list from the process that sees
  files. The comparing process has no network access and cannot change a file.
  Without a match, keep the unknown status of 158 and show the date of the list
  in the details. A match warns and leaves the file in place, so a false alarm
  costs no data.
- **Test files.** Use harmless files whose fingerprints are in a test list.
  Never store harmful files in this repository.

### Phone and tablet

| Case | Work | Integration | Profile | Required outcome and check |
|---|---|---|---|---|
| 389 | Add | FR-H03 | Later | **Cellular calls and messages.** Make, receive, hold and end a call and exchange text messages with a SIM or eSIM. Present an incoming call at the top of a screen in use without closing the current activity. Distinguish waiting, sent and delivered. Use 119 for data and keep modem access away from apps. |
| 390 | Add | FR-H03 | Later | **Emergency calls.** Reach emergency services from the lock screen without a PIN and, where the network permits, without a SIM. Keep calling available if the shell fails. Use a simulated network only and never contact a live service in a test. |
| 391 | Add | FR-S03 | Later | **Public warnings.** Receive official cell broadcast warnings through a system service. Present the highest level during quiet periods with sound, vibration and speech, and keep a local list. Establish per country which levels a user may switch off. |
| 392 | Add | FR-A06 | Later | **Call recording and transcription.** Offer a button during a call to record it or transcribe it with a local model. Allow automatic transcription of every call as a setting that starts off. On stopping, let the user choose where to save or discard the file. Show a persistent indicator and exclude emergency calls. Establish notice and consent rules per country before release. |
| 393 | Add | FR-H02 | Later | **Screen shapes.** Keep text and controls clear of camera openings, rounded corners and folds in each orientation. Extend content to the edges and place the prompt at an under-display fingerprint sensor using 381. |
| 394 | Add | FR-S02 | Later | **Theft protection.** As an opt-in, require a delay and a second check before a PIN, recovery key, locating or erasure setting changes. Use a biometric check only if one is enrolled and offer an equivalent alternative. Trusted places are a separate local choice without location history. Keep network controls closed on the lock screen. Lock after a detected snatch using local sensors only. Preserve an accessible recovery route. Extend 150. |
| 395 | Add | FR-S02 | Later | **Locked apps.** Lock or hide one app separately. Remove its content from notifications, search, recent apps and previews, and restore all of them on unlock. State which traces remain visible. |
| 396 | Add | FR-B04 | Later | **One-time codes.** Offer a received code only to the app or website it was sent for. Hide it on the lock screen and in notifications, deny other apps access and drop it after use or expiry. |
| 397 | [Refine][full-test-release] | FR-O06 | Later | **Move from another phone.** Use TASK-MIGRATION-UNDO to import photos, contacts and calendars from ordinary export files. List what did not arrive before the source is erased, keep the source unchanged and explain when a carrier must move an eSIM. |
| 398 | [Refine][full-test-release] | FR-O06 | Later | **Complete device backup.** Back up a phone or tablet to a chosen drive or paired NAS under 042 to 044 and FR-P02, encrypted before it leaves the device. Prove recovery on a second device and report exclusions. |
| 399 | Add | FR-H03 | Later | **Rich messages.** Exchange photos and group messages through a supported carrier standard. Show whether a conversation is encrypted and announce a fallback before sending. Never downgrade silently. |
| 400 | Add | FR-P04 | Later | **Safety check-in.** Extend 294 with an expected arrival for one chosen contact. Alert that contact only after a missed confirmation, stop location sharing automatically and explain a failed delivery. |
| 401 | Add | FR-A11 | Later | **Essential service apps.** Record which banking, government and messaging services work through a browser with passkeys and which do not. Show the result before installation. Any compatibility layer for apps of another system needs its own decision and isolation review. |
| 402 | Add | FR-B04 | Later | **Contactless payment and digital identity.** Extend 221. Treat payment and official digital identity as separate decisions with secure hardware, certification and explicit confirmation. No payment starts from proximity alone. |

[accessibility-matrix]: ../design/accessibility/ACCESSIBILITY-MATRIX.md
[privacy-browser-research]: ../PRIVACY-BROWSER-RESEARCH.md
[desktop-shell]: ../implementation/DESKTOP-SHELL.md
[decisions]: ../DECISIONS.md
[full-test-release]: ../FULL-TEST-RELEASE.md
[rubric-v3-proposal]: ../handoffs/G/RUBRIC-V3-PROPOSAL.md
[device-families]: ../driver-knowledge/DEVICE-FAMILIES.md
[j70-legal-acceptance-mapping]: ../legal/j70-legal-acceptance-mapping.md
[driver-architecture]: ../drivers/DRIVER-ARCHITECTURE.md
[local-privacy-contract]: ../LOCAL-PRIVACY-CONTRACT.md
[adr-release-scope-20261203]: ../decisions/ADR-RELEASE-SCOPE-20261203.md
[profiles-and-users]: ../implementation/PROFILES-AND-USERS.md
[quiet-session-spec]: ../implementation/QUIET-SESSION-SPEC.md
[roadmap]: ../ROADMAP.md
[capability-matrix]: ../design/suite/CAPABILITY-MATRIX.md
[hardware-targets]: ../drivers/HARDWARE-TARGETS.md
[product-and-sovereignty]: ../PRODUCT-AND-SOVEREIGNTY.md
[files-and-projects-naming]: ../design/FILES-AND-PROJECTS-NAMING.md
[cursor-system]: ../design/CURSOR-SYSTEM.md
[session-and-desktop]: ../implementation/SESSION-AND-DESKTOP.md
[native-input]: ../implementation/NATIVE-INPUT.md
[interaction-principles]: ../product/interaction-principles.md
