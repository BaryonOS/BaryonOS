# Recovery key and recovery environment: user-facing specification

Status: **proposal**, 10 December 2026. Owner of the user-facing meaning:
Specialist U. Implementation: B (auth and recovery service), S (storage set
writes), K (trusted surface and capture exclusion), H (TPM codec).
Source contract: ADR-O2-RECOVERY-20261210 (#1060), item 5 "Recovery key and
recovery environment" and its U conditions.
Evidence level: design only, except the part that "Built so far" at the end of
section 8 names. Nothing here has been tried with participants. It is accepted per screen only when the host tests
and the native run listed in section 8 pass on the implementation.

For the English wording of the Dutch examples, see the
[English screen text](#english-screen-text) by screen and outcome.

## 1. Terms

| Concept (ADR) | Dutch UI | English UI | Notes |
|---|---|---|---|
| `RK` | Herstelcode | Recovery code | Never "sleutel" or "wachtwoord" in the UI (NAMING-AND-IA.md §4) |
| Public recovery-key ID | Code-ID | Code ID | 64-bit value, shown as 13 Crockford base32 characters (the first carries the top 4 bits, so it is at most `F`) in groups of 4, 4 and 5 after the prefix `ID`: `ID-XXXX-XXXX-XXXXX` |
| Trusted recovery environment | Herstel | Recovery | System level only |
| User secret | Wachtwoord (or pincode) | Password (or PIN) | As at sign-in |
| Recovery card | Herstelkaart | Recovery card | The paper the user writes on |
| TPM | Beveiligingschip | Security chip | "TPM" only under "Meer details" |

"Herstellen" is not used in this flow; versions are "teruggezet"
(NAMING-AND-IA.md §4).

## 2. Binding conditions (from the ADR, accepted by U)

1. The code appears only on a **trusted compositor surface**. That surface has
   no copy action, gives nothing to the clipboard and is excluded from capture
   (FR-A09) and from the switcher preview. It is wiped after the commit.
   **Precondition:** until FR-A09 capture exclusion exists natively, no build
   may show a real code. TEST builds show a fixed TEST code with the visible
   label TEST. That code is public (like `tools/update-keys/TEST-*`) and is
   compiled only into TEST profiles; every record made with it carries a TEST
   marker, and a non-TEST recovery environment refuses such a record. Showing
   a real code in production therefore depends on K's native FR-A09 evidence.
2. The user writes the code on a herstelkaart. **This step cannot be skipped.**
   v1 has no print, file export or USB save, which also removes the printer
   spool and file exfiltration paths. Step 5 of PROFILES-AND-USERS.md is
   aligned in the same change; print and file export return only with a
   separate design and security decision (O-R2).
3. Commit happens only after **complete re-entry**. A mismatch commits nothing.
4. Re-entry accepts eight group fields **or** one field that ignores
   separators, with Crockford normalisation (section 4.3). During installation
   a mismatch names the group; this comparison is local to the screen that
   showed the code and is no oracle.
5. Screen-reader output of the code exists **on demand only**, through the
   assist broker, and is never logged.
6. Only the **local console** in Herstel accepts the code. There is no remote
   or network entry. Every failed attempt **waits two seconds**, visibly.
7. Recovery never restores NAS sessions or pairing. NAS re-pairing is shown as
   the next step and is never automatic.
8. Rollback refusal is reported in plain language.

## 3. Rules for every screen in this flow

- **No content leaks.** Screens show no file names, user content, key
  material, PCR values, counters or signatures. "Meer details" may show the
  technical reason (for example "TPM gewijzigd") and the code-ID, never the
  code itself.
- **Tone.** Neutral information for normal steps. The error colour is used
  only for refusals (wrong code, rollback, Secure Boot off). No exclamation
  marks, no blame, no apology (NAMING-AND-IA.md §4).
- **Keyboard first.** Every screen works with Tab, Shift+Tab, Enter and Esc.
  Esc never discards a shown code silently: it asks "De herstelcode is nog niet
  bevestigd. Toch stoppen?". Installation cannot finish without a code.
- **Visible waiting.** Every delay shows a progress state with the remaining
  time in whole seconds ("Even wachten: 2 seconden") and is announced once.
- **No timers that hide the code.** The code stays visible until the user
  continues; there is no countdown.
- **Language.** English is the default. Every other language comes from the
  same table by the localisation process. The Dutch texts below are examples.

## 4. Installation: creating the herstelcode (FR-S01 step 4)

### 4.1 Screen I1: "Je herstelcode"

Shown after the password step, before the storage choice.

- Title: **"Je herstelcode"**
- Body: "Met deze code kom je weer bij je gegevens als je wachtwoord niet meer
  werkt of als de beveiligingschip van dit apparaat verandert. Niemand anders
  heeft deze code, ook Baryon OS niet. Schrijf hem op een herstelkaart en
  bewaar die op een veilige plek, niet bij het apparaat."
- The code: 8 groups of 4 characters in two rows of four groups, monospace,
  at least 1.5× body size. Groups are separated by a visible gap and a hyphen
  that is not part of the code. Each group carries its number (1–8) in small
  text above it.
- Below the code: "Code-ID: ID-XXXX-XXXX-XXXXX".
- Actions: **"Ik heb de code opgeschreven"** (primary) and "Code laten
  voorlezen" (secondary, section 7.2). There is no copy, print or save action.
- The switcher shows the window title only; no preview, no capture.

### 4.2 Screen I2: "Controleer je herstelcode"

- Title: **"Controleer je herstelcode"**
- Body: "Typ de code over van je herstelkaart. Zo weet je zeker dat hij goed
  is opgeschreven."
- The code from I1 is no longer visible. "Terug naar de code" returns to I1
  with the same code, not a new one.
- Stopping before the commit (Esc and "Toch stoppen", or a power-off) wipes
  the code and commits nothing. A new run shows a new code.
- Input: eight group fields that advance after four valid characters, or
  "Alles in één veld" (a toggle) for one field that ignores spaces and hyphens.
- On "Bevestigen":
  - Match: continue to I3.
  - Mismatch: "Groep 3 en 6 komen niet overeen met de code. Kijk je
    herstelkaart na." The named groups get an error outline and focus moves to
    the first of them. Nothing is committed. No delay applies here, because
    this comparison is no oracle (condition 4).

### 4.3 Normalisation (all entry fields)

Lower case becomes upper case; `I` and `L` become `1`; `O` becomes `0`;
spaces and hyphens are ignored. `U` is not in the alphabet and is refused at
typing time with "De letter U komt niet voor in een herstelcode."; any other
character outside Crockford base32 is refused with "Dit teken komt niet voor
in een herstelcode." I1 is never a paste source. During installation, pasting
into I2 is allowed (the user may use a password manager on the same device).
Herstel has no clipboard and accepts the code only from the local console
(condition 6), so there is no paste in R1 or in the Herstel run of I1–I3.

### 4.4 Screen I3: "Herstelcode ingesteld"

- After the commit: "Je herstelcode is ingesteld. Bewaar je herstelkaart. Je
  hebt hem nodig als je wachtwoord niet meer werkt of als de
  beveiligingschip verandert."
- The code-ID is repeated so the user can write it on the card as well.
- The code is wiped from the surface before this screen is drawn.

## 5. Normal start: when unlock fails

The sign-in screen never accepts the herstelcode; it is accepted only in
Herstel (condition 6).

- **Wrong password:** unchanged FR-S02 behaviour (increasing delay).
- **"Wachtwoord vergeten?"** (PROFILES-AND-USERS.md, sign-in screen): "Met je
  herstelcode stel je in Herstel een nieuw wachtwoord in. Het apparaat start
  daarvoor opnieuw op." Actions: "Herstel starten" and "Annuleren".
- **Lockout of the security chip:** "Te veel pogingen. Je kunt het over
  {minuten} minuten opnieuw proberen, of Herstel starten met je
  herstelcode." Action: "Herstel starten" (restarts into Herstel).
- **Boot state no longer approved** (for example after a firmware change):
  "Dit apparaat is anders opgestart dan de vorige keer. Je gegevens blijven op
  slot. Start Herstel en voer je herstelcode in om dit apparaat opnieuw goed
  te keuren." Action: "Herstel starten".
- **Secure Boot off:** "Secure Boot staat uit. Zolang Secure Boot uit staat,
  opent Baryon OS je gegevens niet, ook niet met de herstelcode. Zet Secure
  Boot aan in de firmware-instellingen en start opnieuw op." Actions:
  "Opnieuw opstarten" and "Uitschakelen" only. The ADR has no approval path
  for Secure Boot off (item 3.3), so the screen must not suggest one.

## 6. Herstel (recovery environment)

### 6.1 Screen R0: start

- A banner across the top reads **"Herstel"**; TEST profiles add **"TEST"**
  in the same banner.
- If the recovery image does not verify, or Secure Boot is not enforcing, the
  **Baryon loader** draws the refusal, never the unverified image: "Herstel
  kan niet veilig starten op dit apparaat. Er is niets gewijzigd." with
  "Opnieuw opstarten" and "Uitschakelen". No code entry.
  Built: a loader without TEST anchors starts nothing at all while Secure Boot
  is off, so no release and no installation medium either, and shows the
  Secure Boot text of section 5 with code L12. It has no buttons: the person
  turns the computer off. TEST loaders leave the rule out.
- With more than one account on the device, R0 first asks "Voor welk account
  wil je Herstel gebruiken?" and lists the same account names the sign-in
  screen shows. Each account has its own herstelcode and code-ID, because the
  recovery record is bound to the account. With one account this step is
  skipped.
- Then: "Voer je herstelcode in. Je vindt hem op je herstelkaart." and
  "Gebruik de herstelkaart met code-ID ID-XXXX-XXXX-XXXXX." The code-ID
  lets the user pick the right card without revealing the code.

### 6.2 Screen R1: code entry

Same fields and normalisation as I2.

| Outcome | Text | Delay |
|---|---|---|
| Typing error (check value fails) | "Deze code bevat een typefout. Controleer elke groep met je herstelkaart." | 2 s, visible |
| Valid code for another device or account | "Deze herstelcode hoort niet bij dit apparaat. Controleer of het code-ID op je kaart overeenkomt." | 2 s, visible |
| Correct | continue to R2 | none |

No group is named here: Herstel has no shown code to compare with, and the
check value covers the whole code. The number of attempts is not shown and
there is no lockout beyond the fixed two seconds (ADR). During the delay the
fields are disabled, "Even wachten: 2 seconden" is shown, and "Even wachten"
is announced once.

### 6.3 Screen R2: what happened

Exactly one state, decided by B's recovery service:

| State (ADR) | Title | Body | Actions |
|---|---|---|---|
| Same TPM, approved boot state unchanged (for example a forgotten password) | "Nieuw wachtwoord instellen" | "Je herstelcode klopt. Stel een nieuw wachtwoord in voor dit account." | "Nieuw wachtwoord instellen", "Herstelcode vervangen", "Meer details" |
| Same TPM, boot state changed | "Dit apparaat opnieuw goedkeuren" | "De opstartsoftware van dit apparaat is veranderd, bijvoorbeeld door een firmware-update. Als je deze wijziging verwacht, keur je het apparaat opnieuw goed." | "Opnieuw goedkeuren", "Nieuw wachtwoord instellen", "Herstelcode vervangen", "Meer details" |
| TPM changed (replacement or cleared) | "Beveiligingschip gewijzigd" | "De beveiligingschip van dit apparaat is vervangen of gewist. Met je herstelcode stel je je gegevens op deze chip opnieuw in." | "Opnieuw instellen", "Meer details" |
| Rollback, or records older than the TPM state with no live approval | "Oudere gegevens gevonden" | "De beveiligingsgegevens op dit apparaat zijn ouder dan de laatst bekende stand. Dat gebeurt als een oudere kopie van de schijf is teruggezet. Baryon OS opent deze gegevens niet." | "Hoe zet ik de nieuwste schijf terug?" and "Wat betekent opnieuw installeren?" (both explanation only), "Meer details" |
| Unfinished operation (resume or abandon rule) | "Een eerdere wijziging wordt afgehandeld" | "Een wijziging die eerder werd onderbroken, wordt eerst afgehandeld." | progress, then the matching state |
| Lockout of the security chip active | notice added to the state above | "Je nieuwe wachtwoord werkt pas als de wachttijd van de beveiligingschip voorbij is: nog {minuten} minuten." | — |

"Opnieuw goedkeuren" is shown **only when B's recovery service reports that
the full approval check (ADR item 3, with a current high-water mark) passes
for the current state**. A correct herstelcode alone never shows it. Every
refusal of that check has one plain-language text set, with the technical
reason only under "Meer details":

| Refusal reason (ADR) | Text |
|---|---|
| Secure Boot off | the Secure Boot text of section 5 |
| Version below the floor | "Deze opstartsoftware is ouder dan toegestaan. Installeer een nieuwere versie." |
| Shrunken `dbx`, TSS below the high-water mark, no current mark, authority certificate outside the permitted digest | "Deze opstartstand kan niet worden goedgekeurd. Je gegevens blijven op slot. Er is niets gewijzigd." |

After a refusal, "Nieuw wachtwoord instellen" and "Herstelcode vervangen" are
offered only if the service allows them in that state.

No R2 state offers reinstalling as an action. Reinstalling makes the data on
this device unreadable; offering it as an action in Herstel needs a separate
decision, a confirmation that says exactly that, and it may never have the
default focus.

### 6.4 Screen R3: replacing or revoking the herstelcode

- "Herstelcode vervangen" shows: "Je krijgt een nieuwe herstelcode. Vervangen
  is geen intrekken: een oudere kopie van je schijf of een back-up blijft met
  de oude code leesbaar. Denk je dat iemand je oude code kent, kies dan
  'Herstelcode intrekken'." Actions: "Vervangen", "Herstelcode intrekken",
  "Annuleren".
- "Herstelcode intrekken" shows: "Na het intrekken werkt de oude code niet
  meer op dit apparaat. Een oudere kopie van je schijf of een back-up blijft
  met de oude code leesbaar. Zolang zo'n kopie bestaat, beschermt intrekken je
  gegevens niet volledig: vernietig die kopieën." Actions: "Intrekken",
  "Annuleren". (Re-export keeps the existing keys, so data written later under
  them stays readable with the old code and an old copy; revoking protects
  only keys created afterwards.)
- Both continue through I1–I3 (new code, writing it down, full re-entry,
  commit) with the code-ID of the new code.
- No text in this flow claims that revoking makes old copies or backups safe.
  The ADR bounds revocation: the old recovery record is offline-checkable,
  and O2-STAGED and the storage scrub (S-ADR #1056 item 6) are still open.
- A mismatch at re-entry writes nothing.

### 6.5 Screen R4: done, and the NAS step

- "Je gegevens zijn weer bereikbaar. Start opnieuw op om verder te gaan."
- When the TPM changed, an extra panel **"Volgende stap: je NAS opnieuw
  koppelen"** says: "Na het vervangen van de beveiligingschip heeft dit
  apparaat een nieuwe identiteit. Je NAS beslist of dit apparaat weer verbinding
  mag maken. Open na het opstarten Instellingen › NAS om dit apparaat opnieuw
  te koppelen." This is text only; nothing connects or pairs automatically
  (condition 7).

## 7. Accessibility

### 7.1 General

- Every screen has one heading, one primary action and the focus order
  heading, body, code or fields, actions.
- Group fields have the accessible names "Groep 1 van 8" to "Groep 8 van 8";
  the single field is "Herstelcode, 32 tekens".
- Error outlines are not colour-only: the field description adds "fout" and an
  icon is shown.
- High contrast and 200% scale keep all eight groups visible without
  horizontal scrolling (two rows of four groups).

### 7.2 Reading the code aloud (on demand)

- Only after "Code laten voorlezen" on I1. The assist broker reads one group
  at a time, character by character, group number first ("Groep 1: A, 7, K,
  2"). "Nul" and "een" are always digits, because O, I and L do not occur.
- "Volgende groep" and "Vorige groep" move through the groups; nothing is read
  automatically on screen entry.
- The broker keeps no history and writes nothing to the journal. The SEM1
  nodes of the code carry no text value, so a generic screen reader or a
  capture of the accessibility tree receives no characters.

## 8. Acceptance tests (owner B, U reviews)

Host tests:
1. An I2 mismatch names exactly the differing groups and commits nothing.
2. Normalisation accepts and normalises `o`, `i`, `l`, spaces and hyphens;
   `U` and other characters are refused with the stated texts.
3. In R1 a wrong check value and a valid code for another account both wait
   two seconds, show their own text and never name a group.
4. No screen string or announcement contains the code, except the trusted
   surface of I1 and the on-demand broker output.
5. After a full I1–I3 and R1–R4 run, the journal and the SEM1 tree contain no
   code characters.
6. Every R2 state, including the unchanged-boot-state password reset, and
   every refusal reason of the approval check maps to exactly one text set. "Opnieuw goedkeuren" appears only when the service
   reports that the check passes, and never for Secure Boot off, a version
   below the floor, a shrunken `dbx`, a TSS below the high-water mark, no
   current mark or an authority outside the permitted digest.
7. No R3 string claims that old copies or backups stop opening after a
   replacement or a revocation, or that data saved after a revocation opens
   only with the new code.
8. No non-TEST build contains or can reach the fixed TEST code, and a
   non-TEST recovery environment refuses a record with the TEST marker.

Native runs (QEMU with swtpm, TEST profile):
9. Installation with a mismatch and then a match; the switcher preview and a
   capture of I1 show no code (needs FR-A09).
10. Recovery after a simulated PCR 7 change; after a TPM clear (R2 "Beveiligingschip
   gewijzigd" and the NAS step); after restoring an older disk image (the
   rollback state, with no re-approval offered).

Not covered: physical hardware, participant trials (U06), and the export of
rolled-back records with the herstelcode, which the ADR leaves as a separate U
and S item.

### Built so far (issue #1832)

Built for one case, a forgotten password on the same computer: R1, the first row of R2 as one page
for the new password, and R4 without its NAS panel. These differ from the specification above:

- The page says "recovery key", as first use does, and not "recovery code".
- There is no banner, no code ID and no choice of an account. A computer has one account now.
- A typing error is found on the page itself, so it costs no wait. A wrong key makes the next try wait
  at least 2 seconds and longer after more wrong keys, as a wrong password does. The page counts down.
- A wrong key is never explained as a key of another computer: the service gives the same answer
  when there is no account.
- When the disk does not answer while the new password is stored, the page says how long it has
  waited. A lock does nothing then.

Section 5 is built for "Forgot your password?" alone, below the sign-in form: an explanation with
Start Recovery and Cancel, then a restart. The page says that the computer asked for Recovery and does not
promise that it opens. For a person without a recovery key it says that only the current password opens the
account:
there is no other way in. When the disk does not take the request, the same page says so. The way there after a
lockout of the security chip or a changed start is not built. The native runs are the cases `recovery`
and `forgotten` of `tools/run_sign_in_update.py`.

## 9. Open items

- **O-R1 (U and S):** reading rolled-back records with the herstelcode for an
  export. Not decided; R2 offers no such action until it is.
- **O-R2 (U, B, G):** printing or exporting the herstelcode to a file
  (removed from v1 by condition 2).
- **O-R3 (U):** a task trial with at least five participants on I1–I3 and R1
  before acceptance (U06): can people copy 32 characters correctly in one
  attempt, and do they understand "vervangen is geen intrekken"?

## English screen text

These translations accompany the proposed screens in sections 3–7. The
conditions in those sections still determine which messages and actions
appear. `{minuten}` stands for the remaining time in minutes.

### Installation and shared controls

| Screen or event | English text | Actions or labels |
|---|---|---|
| I1 · Your recovery code | This code lets you regain access to your data if your password stops working or this device’s security chip changes. No one else has this code, including Baryon OS. Write it on a recovery card and keep the card somewhere safe, away from the device. | Code ID: `ID-XXXX-XXXX-XXXXX` · I’ve written down the code · Read the code aloud |
| I2 · Check your recovery code | Enter the code from your recovery card to check that you wrote it down correctly. | Back to the code · Use one field · Confirm |
| Exit before confirmation | You haven’t confirmed your recovery code yet. Stop anyway? | Stop anyway |
| I2 · Example mismatch | Groups 3 and 6 don’t match the code. Check your recovery card. | |
| Invalid input | The letter U is never used in a recovery code. | |
| Other invalid character | This character is never used in a recovery code. | |
| I3 · Recovery code set | Your recovery code is set. Keep your recovery card. You’ll need it if your password stops working or the security chip changes. | Code ID: `ID-XXXX-XXXX-XXXXX` |
| Technical detail example | TPM changed | More details |

### Sign-in and entry into Recovery

| Screen or event | English text | Actions or labels |
|---|---|---|
| Forgot your password? | Use your recovery code in Recovery to set a new password. The device will restart. | Start Recovery · Cancel |
| Security chip locked | Too many attempts. Try again in {minuten} minutes or start Recovery with your recovery code. | Start Recovery |
| Boot state changed | This device started differently this time. Your data remains locked. Start Recovery and enter your recovery code to approve this device again. | Start Recovery |
| Secure Boot off, including R2 | Secure Boot is off or can’t be checked. Until it is on, Baryon OS won’t unlock your data, even with a recovery key. Turn on Secure Boot in the firmware settings and restart. | Restart · Shut down |
| R0 · Banner | Recovery | TEST on test profiles |
| R0 · Loader refusal | Recovery can’t start safely on this device. Nothing has changed. | Restart · Shut down |
| R0 · Multiple accounts | Which account do you want to use Recovery for? | |
| R0 · Card selection | Enter your recovery code. You’ll find it on your recovery card. Use the card with code ID `ID-XXXX-XXXX-XXXXX`. | |
| R1 · Typing error | This code contains a typing error. Check each group against your recovery card. | |
| R1 · Wrong device or account | This recovery code doesn’t belong to this device. Check that the code ID on your card matches. | |
| R1 · Delay | Please wait 2 seconds. | Announce “Please wait” once. |

### Recovery decisions and completion

| Screen or event | English text | Actions or labels |
|---|---|---|
| R2 · Set a new password | Your recovery code is correct. Set a new password for this account. | Set a new password · Replace recovery code · More details |
| R2 · Approve this device again | This device’s startup software has changed, for example after a firmware update. If you expected this change, approve the device again. | Approve again (only after the full check in §6.3 passes) · Set a new password · Replace recovery code · More details |
| R2 · Security chip changed | This device’s security chip has been replaced or cleared. Use your recovery code to set up your data again on this chip. | Set up again · More details |
| R2 · Older data found | This device’s security records are older than the last known state. This can happen when an older disk copy is restored. Baryon OS won’t unlock this data. | Explanations only — How do I restore the latest disk copy? · What does reinstalling mean? · More details |
| R2 · Resolving an earlier change | A change was interrupted earlier. Recovery will resolve it first. | |
| R2 · Lockout notice | Your new password won’t work until the security chip’s waiting period ends. You have {minuten} minutes left. | |
| R2 · Version below the floor | This startup software is older than allowed. Install a newer version. | |
| R2 · Other approval refusal under §6.3 | This startup state can’t be approved. Your data remains locked. Nothing has changed. | |
| R3 · Replace recovery code | You’ll get a new recovery code. Replacing the code does not revoke it. The old code can still unlock an older disk copy or backup. If you think someone knows your old code, choose “Revoke recovery code”. | Replace · Revoke recovery code · Cancel |
| R3 · Revoke recovery code | After revocation, the old code will no longer work on this device. It can still unlock an older disk copy or backup. Revocation can’t fully protect your data while those copies exist. Destroy those copies. | Revoke · Cancel |
| R4 · Done | You can access your data again. Restart to continue. | |
| R4 · Next step — pair your NAS again | After the security chip is replaced, this device has a new identity. Your NAS decides whether this device can reconnect. After startup, open Settings › NAS to pair this device again. | Information only |

### Accessible names and speech

- Name the fields “Group 1 of 8” through “Group 8 of 8”, or “Recovery code,
  32 characters” for one field. Append “error” to an invalid field’s description.
- “Read the code aloud” starts with the group number, for example “Group 1,
  A, 7, K, 2”. “Zero” and “one” always denote digits. The controls are
  “Next group” and “Previous group”.
