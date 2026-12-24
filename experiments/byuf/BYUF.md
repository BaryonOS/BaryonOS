# Baryon Universal Format 1.1.0-rc.1

## Transfer profile BYUF1.1S

A transfer snapshot is a separate immutable representation of an encrypted PRV1 project. Select a transfer file by length and the authenticated transfer checkpoint. Both formats start with the same project header. Never fall back to another parser on authentication failure. Unknown critical types retain the same fail-closed rules. The reader uses Project::open on the bounded original prefix and its normal per-record authenticated decryption. New snapshots use one recipient key and revision 1. The mutable profile remains available with the same on-disk semantics as before.

### Authenticated header and checkpoint

The caller supplies a uniformly random 32-byte pre-shared key through a trusted channel independent of the file. Do not pass password bytes. Use fresh operating-system entropy for every project ID, master seed and nonce. The profile uses [RustCrypto XChaCha20-Poly1305](https://docs.rs/chacha20poly1305/latest/chacha20poly1305/) for the key envelope and [ChaCha20-Poly1305](https://www.rfc-editor.org/rfc/rfc8439.html) for the other records. The derived keys below use [BLAKE3 derive_key](https://docs.rs/blake3/latest/blake3/fn.derive_key.html) with the indicated literal context strings.

| Field | Exact interpretation |
|---|---|
| Bytes 0..512 | PRV1 header, local parity flag 0, one recipient. Project ID is the random 16-byte value at 16..32. |
| Bytes 32..104 | 72-byte key envelope. 24-byte nonce, 32 encrypted seed bytes, 16-byte authenticator. Key context `BYUF snapshot v1.1 wrap`. Associated data is the project ID. |
| First E bytes | PRV1 prefix, ending with one committed footer at E−512. Standard project keys come from the unwrapped seed. |
| E..8W−512 | Zero padding checked in full verification. |
| 8W−512..8W | Authenticated checkpoint page. ASCII `BYUF1.1S` followed by 12-byte nonce, 48 encrypted bytes, 16-byte authenticator and 428 zero bytes. Key context `BYUF snapshot v1.1 checkpoint`. Associated data is the 8-byte marker. Decrypted data is revision u64, E u64 and BLAKE3-256 of the commit footer. |
| 8W..10W | Two interleaved recovery lanes, each W bytes. |

W = 512 × ceil((E + 512) / 4096). Total file length must be at least 5,120 and divisible by 5,120. Readers determine W from file length before trusting metadata. Check the checkpoint, canonical bounds, header, directory and requested block before returning bytes. Search reads the directory and the index. Full verification additionally checks all records, zero filling and parity. The storage contract requires exclusive access or an immutable view for the whole operation.

Snapshot::open accepts an optional externally trusted root. Without a trusted comparison point, a complete previous copy can be replayed. Keep the latest accepted root separately for freshness. Rotation verifies the source, decrypts and reseals all live records under a fresh seed and a different 32-byte PSK into a new destination. An already distributed previous copy and its old key remain usable. This is a new project identity. Raw ciphertext changes intentionally on rotation. Unrelated edits within the mutable profile preserve optional record bytes exactly.

The transfer envelope can be passed as a payload to the existing host KEY1 service. Its own authenticated context differs from a native KEY1 sealed record. The interoperability test seals and unseals a synthetic 72-byte payload through the pinned service dispatcher, observes a 112-byte output and compares the returned bytes. There is no password KDF, asymmetric handshake, key escrow, remote revocation or persistent production vault in this reference.

### Burst correction

The code is a shortened systematic Reed–Solomon code with ten symbols and eight data symbols, defined here by its parity-check columns. The general code family is explained in [RFC 5510](https://www.rfc-editor.org/rfc/rfc5510.html). The BYUF layout and parity-check representation are specific to this profile. Use GF(256), polynomial 0x11d, generator x = 2. At every byte index j between 0 and W−1, data bytes D_i occupy iW+j for i = 0..7. The parity bytes at offsets 8W+j and 9W+j are respectively the XOR of all D_i and the XOR of x^i times D_i. The encoder streams one 512-byte page from each lane at a time.

A contiguous interval of at most W bytes meets any one column at most once, even when it crosses a lane boundary. Recompute both parities and XOR with the stored symbols. Zero residuals need no correction. A single nonzero residual identifies the corresponding parity symbol. With both nonzero, find exactly one data position i where the second residual equals x^i times the first, then correct by XOR with the first. Reject an unknown position. Always write to a new scratch destination and verify the reconstructed checkpoint, metadata, complete active data and parity before accepting. A failed operation must never replace a source or publish a repair.

This bound assumes unchanged file length, readable sectors and one burst of byte substitutions. Erased bytes must remain present as placeholders. A shorter file, shifted addresses, multiple independent bursts or an unreadable drive are outside the guarantee. The two parity lanes add 25% to padded data. Full-file redundancy is optional and applied when creating a transfer copy. The mutable append path keeps inexpensive partial writes.

### Implementation and evidence

The standalone core uses no_std + alloc. The host command uses the standard library. The C-backed reference compressor only enters the optional comparison executable. The portable and regular configurations share the same source. The scalar build selects software crypto and disables BLAKE3 SIMD dispatch and automatic loop and SLP vectorisation. Linux x86-64 ABI requirements and third-party host libraries preclude a blanket claim of zero vector instructions. A separate Core 2 guest-CPU simulation and a Baryon OS ring-3 run cover the stated test inputs. See [measurements](REPORT.md).

## Mutable PRV1 profile

Original profile retained from 1.0.0-rc.1. Open data layout. Distribution clearance and compatibility with earlier experimental BYUF encodings are outside this result. Readers must select the exact profile by bytes. The entire object is passive data. The OS must never execute extracted bytes simply because a record type is allowed. The profile does not validate the contents of arbitrary embedded media.

## Encoding

All offsets start at byte zero. Outside CBOR use unsigned little-endian integers. P = 512 bytes. Ranges exclude the upper bound. Readers require exclusive ownership or an immutable snapshot. The application supplies a trusted head outside the file, with revision u64, confirmed end u64 and BLAKE3-256 of the current footer. Authenticate the head out of band when transferring. All free padding is zero for writers.

| Offset | Header, exactly P bytes |
|---|---|
|0..8|42 59 55 46 0d 0a 1a 0a|
|8..12|ASCII PRV1|
|12, 13|parity 0 or 1, recipient count 1 to 6|
|14..16|zero|
|16..32|random project ID|
|32..512|one 72-byte envelope per recipient followed by zeros|

The vault creates a fresh random 32-byte project seed. For each pre-provisioned participant the reference uses KEY1 seal_record over that seed, XChaCha20-Poly1305 with 24-byte nonce and 16-byte tag. Context is volume = project ID, domain 0, object 1, revision 1, chunk 0, length 32, ObjectMetadata, schema 0x4259. The host adapter uses the pinned service's record v1 encoding, with the identifiers and context in `host/src/adapter.rs`. Plain input is at most 128 bytes and the 72-byte sealed seed fits. A full KEY1 IPC frame is 256 bytes. The separate 32-byte recipient secret and its sealed recovery blob stay in the trusted vault. This is a shared-secret model. It has no public-key handshake, remote revocation or post-quantum protocol certification.

Derive three 32-byte keys using [BLAKE3 derive_key](https://docs.rs/blake3/latest/blake3/fn.derive_key.html) on the seed. Context strings are exactly `Baryon Universal Format private v1 content`, `Baryon Universal Format private v1 metadata` and `Baryon Universal Format private v1 search index`. A search operation needs metadata and search access only. The in-process broker sees the project seed. Untrusted agents must not receive the vault, root or ability to mint additional privileges. The host harness exercises an API restriction.

## Record, directory and commit

The file begins with the header. Each transaction appends newly written records, a complete new encrypted directory and one P-byte footer. First revision is 1. Initial host order is index, text, table, image. A replacement appends a new version of that part, preserving references to unchanged records. Unchanged records of the same part may stay as well, when every record that follows them in the part is written again behind them. The authenticated directory locates the active index even if later replaced.

Records use [ChaCha20-Poly1305](https://www.rfc-editor.org/rfc/rfc8439.html) with a fresh 12-byte system-random nonce, ciphertext and 16-byte tag. Never repeat a nonce under a key. Deployments need an enforced key-use bound and a reliable entropy source across restart. The stored length includes nonce and tag. Round up to P and append any parity. Hash the whole protected span including padding and parity. BLAKE3 here is an unkeyed digest bound to the trusted head and encrypted directory. Per-data-record associated data is header digest || first 32 bytes of its row. Directory associated data is footer[0..104]. Authenticate before inflation or returning data. Zeroizing buffers cover explicit secrets and temporary plaintext in the core. No guarantee covers all copies, swap or processor state.

Canonical CBOR directory grammar in CDDL follows. Use definite lengths, shortest array encodings and no trailing data.

```cddl
manifest = [1, [1*4096 record]]
record = bstr .size 64
```

| Row bytes | Meaning |
|---|---|
|0..2, 2..4|kind u16, encoding u16 (0 raw, 1 raw DEFLATE)|
|4..8|sequence u32, consecutive starting at 0 per kind|
|8..12, 12..16|plain length at most 65,508 and stored length from 28 to 65,536|
|16..24|birth revision from 1 to current revision|
|24..32|absolute P-aligned record offset|
|32..64|protected span digest|

All rows are checked before any data access. Require nonoverlapping spans in increasing offset order, ending before or at the directory. In revision 1, which every transfer snapshot uses, nothing is superseded: the first span starts at byte 512, each span starts where the previous one ends, and the last ends at the directory. Readers reject unlisted bytes there. Enforce checked arithmetic, row limit and bounded exact-size inflation. A DEFLATE stream must end at the last payload byte. Readers reject trailing payload bytes and nonzero padding in the final sector of a record or directory. Reject unknown core IDs, 0x1001 through 0x1003 and 0x8000 through 0xffff. Codes 0x0100 through 0x0108 represent data parts, including 0x0100 Markdown, 0x0101 image and 0x0105 CBOR table in the fixture. The remaining data codes carry uninterpreted bytes here. 0x1004 through 0x7fff are optional opaque extensions. Keep their original protected bytes on unrelated edits. Code 5 is the separate UTF-8 search index. Search requires exactly one such record containing LF-delimited term, tab, context tuples. The test context names the project parts. It intentionally excludes changeable row values.

Skip compression for images, 0x0103, 0x0104 and parts shorter than 128 bytes. At 1,536 bytes or more, consider DEFLATE only if one of three 512-byte samples has a sum of squared byte counts above 1,850. Keep a compressed block only when smaller. The DEFLATE level is a choice of the writer and no part of the format. This writer uses level 3. Compression can leak length. Avoid grouping secrets with attacker-controlled adaptive input.

| Footer bytes | Meaning |
|---|---|
|0..8|ASCII BYUFCMT1|
|8..40|header digest|
|40..48|revision|
|48..56, 56..88|previous end and previous footer digest, initially 512 and all zeros|
|88..96, 96..100|directory offset and stored length|
|100..104|zeros|
|104..136|protected directory digest|
|136..168|digest of bytes from previous end up to this footer, excluding this footer|
|168..512|zeros|

Publish a new trusted head only after flushing file data and comparing the previous head. The host vault flushes a staged head, renames it atomically, then syncs its directory. A failed operation requires a fresh open and checking which head survived. A shorter object or mismatched footer is rejected. An unconfirmed longer tail can be trimmed only by explicit recovery after verifying the entire anchored prefix. Before trimming, recovery searches that tail for a complete later save, whose directory is authentic and whose own bytes match its footer. If there is one, or a sector cannot be read, it trims nothing: the trusted head may be old. The caller then decides between the two versions. It also trims nothing, and says so with a separate result, when the tail holds a footer of this file but no complete save: an interrupted save whose footer reached the disk first cannot be told apart from a finished save that was damaged later. Only a tail without a footer of this file is trimmed unasked. A writer that appends in place therefore flushes the save before it writes the footer, and flushes again after it. An ordinary power cut then never leaves a footer without its save, as long as the storage honours a flush. If the footer sector itself is lost completely, a finished save looks like such a tail. `resume` opens the trusted version for reading before the prefix is verified, and tells how many bytes follow it. A program that shows the file must say that they are there: they may be a newer version. Saving needs `settle`, which compares every confirmed byte with the trusted head and does the trim. That check can run in pieces with `check_some`. Without a usable trusted head, `last_complete` only proposes a version: its caller shows it to a person, and `accept` runs the full check before it becomes trusted. It refuses while a later part of the file cannot be read, and it asks the caller to name a confirmed version that would be given up and to confirm that a damaged later save is dropped. A rollback cannot be excluded in that case. Never use a stale recipient head to truncate a sender's newer copy. If the file and trusted head are both rolled back, offline freshness is unknowable. Old revisions remain in the file. Repeated edits grow the container and do not erase old content. Full verification checks the digest chain through revision 1 and authenticates all active records. Partial reads defer verification of unrelated data.

## Repair boundary

For each protected record or directory let S be its padded sector count and W = ceil(S/16) × P. With parity on, append W bytes. For every byte position modulo W, the XOR over the whole span including parity must equal zero. This is the single-check-symbol case of a shortened systematic Reed–Solomon erasure code with at most 16 data symbols per column. The final partial stripe rotates the parity to continue the column order. See [RFC 5510](https://www.rfc-editor.org/rfc/rfc5510.html) for the code family. This profile defines its own layout.

A missing location is inferred by trying sector-aligned contiguous windows of width W and accepting only exact digest and authenticated data. Repair works on a fresh copy. Verify the entire result before acceptance. The header, footer and superseded records cannot be reconstructed this way. Multiple errors in one column may be unrepairable. This scheme does not replace backup.

## Limits

Up to 4,096 live records, roughly 256 MiB at full block size. Bounded working memory includes the active directory, buffers and codec workspace. This version offers no guarantee of deterministic latency, universal compression, a particular SIMD speedup or absolute data erasure. The [bare target](https://doc.rust-lang.org/rustc/platform-support/x86_64-unknown-none.html) uses software settings. Native key custody, full device recovery, a durable monotonic anchor, user authorisation boundaries, physical old-CPU testing and distribution review remain external.
