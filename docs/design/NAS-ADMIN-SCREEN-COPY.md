# NAS administration screen (P04 box 2): copy table

Status: **U copy for P's native stage and U's native screen**, 3 December 2026
(specialist U). Evidence level: design text only. Nothing here is built, and no
participants were tested; under ADR-USER-RESEARCH-END-20261203 human judgement belongs
to the final OS study.

## 1. Decisions this table follows

- **P-1, no wire change** (#667 issuecomment-7384983036). The screen model is the
  `UsageAt` row: namespace, status, epoch, quota, used and reserved.
- **Identity (a)** (U, issuecomment-7384993637): no guest identity in box 2.
- **Holder (b), with RB1–RB5** (B, issuecomment-7385837111). The screen holds only a
  read-only ingress (`Usage`, `UsageAt`). `SetQuota`, `Revoke` and `Evict` run only
  through the A03 trusted dialog (box 6). Until box 6 exists, the box 2 screen offers
  **no actions**.
- **LP-21** (docs/LOCAL-PRIVACY-CONTRACT.md): the screen shows only quota, usage,
  identity and status. It never shows a guest document list or content.
- Vocabulary from NAMING-AND-IA §6–7: sentence case, "je", no internal terms, full
  sentence templates instead of joined fragments, and local number and time formats
  (CLDR).

Interface text is Dutch, as in the product; the English form is the second string
table. `{…}` marks a placeholder, filled with a locally formatted value.

## 2. Place and frame

| ID | NL | EN | Where / when |
|---|---|---|---|
| A2-01 | Ruimte en quota | Space and quotas | Screen title; Instellingen › Opslag en NAS › Ruimte aanbieden › Ruimte en quota |
| A2-02 | Je ziet alleen hoeveel ruimte gasten gebruiken en wat hun status is, nooit hun bestanden of inhoud. | You only see how much space guests use and their status, never their files or content. | Always shown under the title (LP-21 promise) |
| A2-03 | Gasten worden nog niet bij naam getoond. | Guests are not yet shown by name. | Always shown in box 2 (identity limit) |
| A2-04 | Limieten wijzigen, gasten blokkeren en kopieën verwijderen kan nog niet vanuit dit scherm. | Changing limits, blocking guests and removing copies is not yet possible from this screen. | Always shown in box 2. Remove when box 6 adds the actions (section 7) |
| A2-05 | Je biedt nog geen ruimte aan gasten aan. | You're not offering space to any guests yet. | Every slot returned `NotFound` |

## 3. Rows

Columns: **Ruimte · Status · Gebruikt · Limiet** (EN: Space · Status · Used · Limit).

| ID | NL | EN | Source and rule |
|---|---|---|---|
| A2-10 | Gastruimte {n} | Guest space {n} | `n` = slot index + 1. The label is stable for a slot, so a removed slot leaves a gap instead of renumbering the others |
| A2-11 | {used} van {limit} | {used} of {limit} | `used`, `quota`; byte sizes in local units ("1,2 GB", "1.2 GB") |
| A2-12 | {reserved} wordt nog geüpload | {reserved} still uploading | Only when `reserved` > 0. `reserved` counts uploads that are staged but not yet committed |
| A2-13 | Limiet bereikt | Limit reached | `used + reserved >= quota` |

Never shown, in the picture or in the accessible tree: the namespace id, the epoch,
a PID or any other principal. These are internal values. Showing the 32-byte namespace
id would turn it into a guest identifier, which identity (a) excludes.

**Status** (`data[0]`):

| ID | Status | NL label | NL detail | EN label | EN detail |
|---|---|---|---|---|---|
| A2-20 | Offered | Aangeboden | Nog niet in gebruik genomen. | Offered | Not used yet. |
| A2-21 | Active | In gebruik | — | In use | — |
| A2-22 | Revoked | Geblokkeerd | De gast heeft geen toegang meer. | Blocked | The guest no longer has access. |
| A2-23 | Evicted | Kopieën verwijderd | De kopieën van de gast zijn van deze NAS verwijderd. | Copies removed | The guest's copies were removed from this NAS. |

"Geblokkeerd" and "Kopieën verwijderd" follow the administrator verbs in NAMING-AND-IA
§7 ("Gast blokkeren", "Kopieën van gast verwijderen"). An unknown status value makes
the read fail (A2-43), never a guessed label.

**Accessible name per row** (complete templates, chosen by case; no joined fragments):

| ID | NL | EN |
|---|---|---|
| A2-30 | Gastruimte {n}, {status}. {used} van {limit} gebruikt. | Guest space {n}, {status}. {used} of {limit} used. |
| A2-31 | Gastruimte {n}, {status}. {used} van {limit} gebruikt, {reserved} wordt nog geüpload. | Guest space {n}, {status}. {used} of {limit} used, {reserved} still uploading. |
| A2-32 | Gastruimte {n}, {status}. Limiet bereikt: {used} van {limit} gebruikt. | Guest space {n}, {status}. Limit reached: {used} of {limit} used. |

When the rows are stale (after A2-43), each accessible name is preceded by
"Stand van {tijd}." / "As of {time}.".

## 4. Refresh

The screen reads `UsageAt` when it opens, when it gets focus, after every action
(box 6) and when the user chooses Vernieuwen. It never refreshes on a timer, and there
is no event channel in box 2.

| ID | NL | EN | When |
|---|---|---|---|
| A2-40 | Vernieuwen | Refresh | Button; also F5 |
| A2-41 | Wordt bijgewerkt… | Updating… | While a read is running |
| A2-42 | Bijgewerkt om {tijd} | Updated at {time} | After a complete read of all slots |

A partial read is a failed read. The screen replaces its rows only when every slot has
answered. Otherwise it keeps the last complete set and shows A2-43 or A2-44.

Screen readers hear A2-42 (polite) only after a manual Vernieuwen. Automatic reads on
open or focus do not announce. A failure (A2-43 to A2-46) always announces.

## 5. Read failures

| ID | Result | NL | EN |
|---|---|---|---|
| A2-43 | `Unknown`, or no reply within P's timeout | Niet bijgewerkt. Je ziet de stand van {tijd}. Probeer Vernieuwen. | Not updated. You're seeing the state at {time}. Try Refresh. |
| A2-44 | Same, with no earlier complete read | De ruimte kon niet worden opgehaald. Probeer Vernieuwen. | Space couldn't be loaded. Try Refresh. |
| A2-45 | `Denied` | Je kunt deze opslag niet beheren. | You can't manage this storage. |
| A2-46 | `ReopenRequired` | Deze opslag is gewijzigd terwijl het scherm openstond. Open het opnieuw om de actuele stand te zien. | This storage changed while the screen was open. Reopen it to see the current state. |

`NotFound` means an empty slot: no row and no message. `Invalid` at index 4 or higher
ends the enumeration and is not an error. With `Denied` or `ReopenRequired` the screen
shows no rows, because an earlier set might belong to a session that is no longer
valid. A process outside the administrator session gets no reply (RB2), so it sees
A2-44, which discloses nothing.

## 6. Rules the native screen must keep

1. Every visible string and accessible name comes from one table per language with
   these IDs. Where a second copy is unavoidable, a test checks that it matches.
2. The picture and the SEM1 tree never contain the namespace id, the epoch or a
   principal.
3. No row changes on screen until a complete re-read confirms the state.
4. A failure never leaves stale rows looking current: A2-43 is visible, and the
   accessible names carry "Stand van {tijd}".
5. Text never depends on colour alone. Status is always a word.
6. Layouts allow 35 % text expansion and never truncate the title, A2-02 or a status.
7. The screen discards its last complete set at LOCK, on a session switch and when
   the administrator session ends (B on #831, n1). After UNLOCK it starts empty
   with A2-41 and shows rows only after a new complete read.

## 7. After box 6 (not part of box 2)

Box 6 adds the actions. Each one opens the A03 trusted dialog. The dialog, not this
screen, holds the administrator SEND, and decisions carry the #812 C2 provenance
token. These labels are reserved, so box 2 does not use them for anything else:

| ID | NL | EN |
|---|---|---|
| A2-50 | Limiet wijzigen… | Change limit… |
| A2-51 | Gast blokkeren… | Block guest… |
| A2-52 | Kopieën van gast verwijderen… | Remove guest's copies… |

Action results (from issuecomment-7384993637, now in both languages):

| ID | Result | NL | EN |
|---|---|---|---|
| A2-60 | `Quota` | De nieuwe limiet is lager dan wat er al is opgeslagen. | The new limit is below what is already stored. |
| A2-61 | `Invalid` | Die limiet is niet geldig. | That limit isn't valid. |
| A2-62 | `Unknown` | Niet bevestigd. Bekijk de actuele stand voordat je het opnieuw probeert. | Not confirmed. Check the current state before trying again. |

`Denied` and `ReopenRequired` reuse A2-45 and A2-46. After any refusal or unconfirmed
result, the row stays unchanged until a re-read confirms the state. The dialog titles
and consequence lines are written with box 6, together with A, B and K.
