# Local search over the volume service (U05-T3 S1)

This `no_std` library drives `sdk/search-index` from replies of
`volume_core::client::Client`. It indexes the names and collection labels of
the caller's own volume domain. The native app also queries document content
directly through the volume client's read-only SEARCH operation (24).
Step S2 adds the native `search-app` binary (`src/main.rs`). Step S3 runs it
as kernel case 37 in one local QEMU boot (`tools/run_search.py`).

It is a standalone workspace with its own `Cargo.lock`, and it is not a member
of `sdk/Cargo.toml`. The checks are the following:

```sh
M=sdk/examples/search-volume/Cargo.toml
cargo +1.100.0 test --locked --manifest-path $M --target-dir "$PWD/target"
cargo +1.100.0 clippy --locked --manifest-path $M --target-dir "$PWD/target" --all-targets -- -D warnings
cargo +1.100.0 fmt --manifest-path $M --all -- --check
python3 -B -m unittest tests/test_search_oracle.py
```

## Contract

The lead decisions B1–B4 define this contract.

- `Client::validate_reply` is the primary check on every reply. A malformed
  reply returns `Protocol`, and nothing is published. `check_entry` repeats
  those checks as defence in depth only. Collections 0 to 4 are valid, where
  0 means no collection.
- Every rebuild runs LIST, then every COLLECTION_STAT, then LIST again. The
  rebuild publishes only when both LIST generations are equal. A clean index
  requires a strictly newer generation than the last applied one. A dirty index
  may rebuild at that same generation because an uncertain mutation reply need
  not have advanced it; an older generation is always refused.
- RENAME and DELETE update the index with the revision that the service
  returned. WRITE, COLLECTION and META force a full rebuild.
- If the service applied a mutation but the index did not follow it, queries
  return `RebuildRequired` until a rebuild succeeds. A mutation reply that
  fails validation (`Protocol`) counts as possibly applied and has the same
  effect. A mutation that the service refused changes nothing in the index.
- A `Unknown` or `Timeout` result revokes the grant. The epoch is the volume
  epoch and is fixed for the boot, so a re-grant returns `Denied`. After a
  revoke, the adapter sends no further request.
- The bounds are `Index<E=8, B=64, T=32, P=8>`. A 32-byte name and a 32-byte
  label can each hold at most 16 tokens. With B = 64, the byte bound is always
  reached before T, so `TokensFull` cannot occur.

## Native app (S3, kernel case 37)

`search-app` runs as both app slots of the `native-volume` broker profile, one
per volume domain. It runs as kernel case 37 (`test-volume-search`, marker
`VOLUME:CASE:SEARCH:PASS`). Case 26 (cold-restart recovery) is deferred (lead
decision m5). The app does the following:

1. Probes the block device with its own endpoint handle and with a forged
   handle. Both must be refused, as in the settings app.
2. Writes an `Itinerary` document in slot 3 of its domain. SEARCH finds
   `LIGHTHOUSE` or `WATERFALL` in the body alone, with one hit at revision 1.
   The app reads that hit, deletes it and checks that the old hit now gives
   `Stale` on READ and the query returns zero results. Searching for the
   other domain's word locally must also succeed with zero hits. The service
   must refuse STAT, LIST and SEARCH targeting the other domain with `Access`.
3. Creates collection 1 `Projects` and three objects named
   `<token> notes|draft|budget`, where the token is `alpha` (domain 0) or
   `beta` (domain 1). Each object holds 16 bytes of volume fixture content.
4. Assigns the notes object to collection 1, renames the collection to
   `Archive` (the old label must give 0 hits), renames the draft to
   `<token> final` and deletes the budget object.
5. Runs these negative checks:
   - a stale-revision RENAME is refused by the service (`Stale`) and leaves the
     index unchanged;
   - the other domain's token gives 0 hits;
   - a 65-byte query gives `TextFull`, an empty query gives `EmptyQuery`, and
     invalid UTF-8 gives `InvalidUtf8`;
   - a foreign object gives `Foreign` without a request;
   - a rebuild without a change gives `StaleGeneration`.

`TokensFull` is unreachable for queries with B = 64. The index-level
`StaleRevision` is host-tested only, because the adapter always applies the
revision that the service returned.

The app reports these startup words:

| Word | Content |
|---|---|
| 400 | Own-token hits, which equals the live documents |
| 448 | Chained digest over the reopened bytes followed by the fixed index query set (`tools/run_search.py` `queries`) |
| 480 | Own-token hits |
| 488 | Other-token hits |
| 496 | Negative-check mask (`0xffff` when complete) |
| 240, 40 | Failing step and status, as in the settings app |

`tools/run_search.py` recomputes words 400–488 from the after-image with
`tests/test_search_oracle.py`. It also requires the following:

- the full marker chain and a raw exit of 33;
- the exact scripted volume state, including each deleted itinerary's retained name, revision and bytes;
- the complete mask;
- at least 75 requests per slot;
- exactly 10 `SERVICE:REJECTED` across both slots. Each slot issues foreign
  STAT, LIST and SEARCH requests and stale READ and RENAME requests.

`src/main.rs` reuses `../volume-docs/src/support.rs` through `#[path]`; that
file is byte-identical to the settings-volume copy. `build.py` and `linker.ld`
(a copy of `sdk/examples/volume-docs/linker.ld`) build the native ELF with the
settings-volume flags; `tools/build.py` runs it for `VOLUME_SEARCH_CASES`:

```sh
python3 -B sdk/examples/search-volume/build.py
```

Measured at opt-level 3 (S2, 23 Nov 2026):

- `.text` is 0xb6c5 (limit 0x10000);
- `.data` is 0x438 and there is no `.bss` (limit 0x1000);
- `.rodata` is 0x10e8 (limit 0x8000).

The static worst-case stack, summed from the `sub rsp` frames along the deepest
direct-call chain in the disassembly, is about 47 KiB of the 64 KiB app stack.
That chain is `run` (32 KiB, which holds the 10.5 KiB `Search`), then
`Search::rebuild`, `Index::rebuild` (11 KiB, a second index), `Entry::hash` and
SHA-256. This is an estimate, not a measured high-water mark.

## Shared vectors

The Rust tests and `tests/test_search_oracle.py` both read `vectors.tsv`. The
oracle reimplements Rust `split_whitespace` and ASCII-only case folding, and
does not run Rust. Agreement between the two is therefore only transitive,
through this file.

## Limits

- The grant is issued in the same untrusted app process, so natively it
  carries no security value. Cross-domain isolation comes from the endpoint
  binding of the volume service.
- The generation is the sum of the object and collection revisions in the
  domain. The adapter never sends PURGE. If a revision could ever decrease,
  rebuilds would return `StaleGeneration` until a reboot.
- SEARCH scans committed data. The local index stores no content tokens.
  This case covers one boot and excludes persistent indexing, native
  revocation and UI interaction.
