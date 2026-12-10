# NAS states for user-facing text

Status: proposal by the NAS owner (P) for U, who owns user-facing meaning and
copy. This file maps each NAS core state and reply to what it means for the
user and gives draft text. It changes no protocol, right or behaviour. The
authoritative semantics remain in [CONTRACT.md](CONTRACT.md) and
`services/nas/native-core`.

Rules for every text below:

- No reply grants, restores or implies a right. Text never suggests that the
  user can restore a withdrawn share.
- Text promises nothing about local copies.
- An id the client has never seen that answers `NotFound` is a generic
  "not found", never "withdrawn".
- `Unknown` means the outcome is not known. Text never says "failed" or
  "saved" for it, and the client never retries automatically.
- Content keys stay with the user; the NAS administrator can manage space and
  block or remove a share but cannot read its content. Text never implies
  otherwise.

## Share (namespace) status

| Core state | Meaning for the user | Draft text (EN) | Draft text (NL) |
|---|---|---|---|
| `Offered` | The NAS administrator invited the user to a share; not accepted yet. | Invitation to a shared space | Uitnodiging voor een gedeelde ruimte |
| `Active` | The share is accepted and usable within its rights. | Connected | Verbonden |
| `Revoked` | The administrator withdrew access. Existing handles stop working. | Access withdrawn by the NAS administrator | Toegang ingetrokken door de NAS-beheerder |
| `Evicted` | The administrator removed the NAS copies of the share. | Removed from this NAS by the NAS administrator | Van deze NAS verwijderd door de NAS-beheerder |
| `NotFound` for a known share (after purge) | The share was withdrawn and purged. | Withdrawn by the NAS administrator | Ingetrokken door de NAS-beheerder |

## Replies to an action

| Reply | Meaning for the user | Draft text (EN) | Draft text (NL) |
|---|---|---|---|
| `Denied` | The user has no authority for this action. | You do not have access to this | Je hebt hier geen toegang toe |
| `Expired` | An invitation or session is past its time limit. | This invitation has expired | Deze uitnodiging is verlopen |
| `Conflict` | The action does not fit the current state (for example accepting twice). | This cannot be done right now | Dit kan nu niet |
| `Stale` | An upload or session was replaced; the old one no longer counts. | This was replaced by a newer version; start again | Dit is vervangen door een nieuwere versie; begin opnieuw |
| `Quota` | The share has reached the space the administrator set. | No space left in this shared space | Geen ruimte meer in deze gedeelde ruimte |
| `Full` | The NAS itself is full. | The NAS is full | De NAS is vol |
| `NotFound` for an unknown id | The item does not exist. | Not found | Niet gevonden |
| `Invalid` | The request was malformed; a client defect, not a user error. | Something went wrong in this app | Er ging iets mis in deze app |
| `Unknown` | The outcome is not known (no reply); never replayed automatically. | Not sure whether this was saved; check before trying again | Niet zeker of dit is opgeslagen; controleer dit voordat je het opnieuw probeert |
| `ReopenRequired` | The NAS needs a restart before it can continue; nothing was written. | The NAS must be restarted by its administrator | De NAS moet door de beheerder opnieuw worden gestart |
| `Corrupt`, `Io` | Stored data failed a check or the disk reported an error. | The NAS reported a storage problem | De NAS meldt een opslagprobleem |
| `Entropy` | The NAS could not obtain secure randomness; the action was not completed. | The NAS could not complete this securely; try again later | De NAS kon dit niet veilig uitvoeren; probeer het later opnieuw |

## Boundaries

This is a host-side text proposal. It is not wired into any native client or
shell and has no native evidence. U decides final copy, tone, locale and
placement; R decides whether it enters a test candidate.
