# Volume content search (SEARCH = 24)

Status: interface design; U GO with conditions U-982-a to U-982-d (folded in); A builds against it.
No code yet. Matrix rows: FR-A01 and FR-O07 (`docs/FULL-TEST-RELEASE.md`).
Both stay open; this note does not mark either as done.

## 1. Purpose

Users must be able to find documents by their content, not only by name.
On `main`, the native Materiaal list filters names locally
(`Controller::set_search_query`), and `sdk/search-index` indexes names and
collection labels on the client. Nothing searches content. This note
defines one read-only volume operation that does.

## 2. Ownership

- S: the volume service operation, the wire, `VolumeClient::search`, the
  `volume.rs` kernel case, and their host and native negative tests.
- A: everything above the client: the SDK and app-facing contract, moving
  `search-volume` and the search app onto this operation, which apps may
  call search (per-app permission, never a general grant), and the
  `search-volume` native case and runner.
- U: desktop Search and the Materiaal UI that call it.

## 3. Wire (volume v6, additive)

- `SEARCH = 24`. Read-only. Authority is the same as `LIST`: only the
  caller's own domain, through the kernel-bound endpoint. A peer that does
  not serve the operation answers `NoSys`. Because `wire::LAST` depends on
  the `l2-install` feature, the service checks the set of served operations
  explicitly instead of comparing against `LAST`.
- Request:
  - `aux` is the cursor, an object index from 0 to `PER_DOMAIN`.
  - `count` is the collection filter, as in `LIST` (0 = all).
  - The field at offset 48 is the query length, 1..=32 bytes.
  - `DATA` holds the query bytes, which must be valid UTF-8.
  - An empty, oversized or non-UTF-8 query, or non-zero padding, is
    `Invalid`.
- Match: an ASCII case-insensitive substring of the object's name or of its
  current committed content. Case folding is ASCII only: `Één` does not
  match `één`. The UI states the scope as "Zoekt in naam en huidige inhoud"
  (U-982-a). The match is limited to these:
  - History versions, staged or uncommitted data and other domains are
    never searched.
  - Deleted or purged objects are absent.
- Reply: the same `ListEntry` pages as `LIST`.
  - Each page holds at most `LIST_MAX` entries.
  - `aux` is the next cursor.
  - `revision` is the domain generation.
  - The filter is echoed at offset 48.
- Fail closed: a content read or checksum error answers `Io` and is never
  reported as "no match".
- Bounded work: at most the `PER_DOMAIN` objects of one domain, each at most
  `MAX_LENGTH` bytes. Content is read through the same verified path as
  `READ`.
- No index is kept. That means no plaintext side copy (neutral for B02) and
  no index to rebuild or leak. A persistent index is the open part of
  FR-O07; it becomes necessary only when the per-domain limits are raised.

## 4. Client

`VolumeClient::search(domain, filter, query: &[u8], out: &mut [ListEntry; PER_DOMAIN]) -> Result<(usize, u64), Status>`
has the same shape as `list_filtered`. Pages are bound by the domain
generation. On `Stale` the client restarts once from cursor 0 and returns
that answer; a second `Stale` is returned as `Stale` (U-982-b). `Io` stays a
distinct error and is never returned as `Ok` with zero entries (U-982-c).
After `Access` (revocation) the caller drops any earlier hit ids at once
(U-982-d).

UI behaviour (U): the name filter stays instant while typing; Enter or an
explicit "Zoek in inhoud" action calls `search()` and marks content hits in
the same list. Messages: "De lijst is net veranderd. Zoek opnieuw." for
`Stale`, "Zoeken is mislukt" for `Io`, never "Geen resultaten" on an error.

## 5. Protection

Records are plaintext on the volume image. They are protected only by
process and capability isolation in the running OS. Nothing is protected at
rest until B02 (authenticated personal storage) is connected. Search adds
no new copy of content.

## 6. Negative tests

| Case | Expected |
|---|---|
| no match | `Ok`, zero entries |
| same word in another domain's object | invisible |
| updated content | the new text matches, the old text does not |
| deleted or purged object | absent |
| revoked endpoint | `Access` |
| empty, oversized, non-UTF-8 query or non-zero padding | `Invalid` |
| generation changes once between pages | client restarts from 0, answer of the restart |
| generation changes again during the restart | `Stale` |
| injected content read or checksum error | `Io`, not an empty result |
| peer without the operation | `NoSys` |
| after a cold reopen of the stopped disk | same entries |

Native proof: a library-leg phase that saves a document, searches one
content word, opens the hit, and repeats the search after the cold reopen.
The kernel case number and markers are given to A when the case exists.

## 7. Not run

Everything; this is a design note.
