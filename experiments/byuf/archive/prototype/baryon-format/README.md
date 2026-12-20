# Baryon Universal Format (.byuf) • research v1.0

Private phase 1 crate **baryon-format**. Original experimental byte layout, not an installed file association, release standard or native integration. A separate earlier BWLAB001 measurement uses different framing. Never rename it as a BYUF file. A file name is a hint. Check the internal format and exact length.

## Wire contract

Unsigned integers are little-endian. Every record has an explicit 64-byte layout and alignment in Rust. Integer fields are byte arrays. No pointers or compiler-native enum layout on disk. Records implement checked zerocopy traits. The reader borrows the payload and exposes the typed directory when the input base is suitably aligned. Misaligned input uses bounded header copies. Do not rely on arbitrary memory buffers being aligned.

|Record|Offset from its own start, size and field|
|---|---|
|SuperHeader at 0|0/8 magic 42 59 55 46 0D 0A 1A 0A, 8/2 major 1, 10/2 minor 0, 12/4 profile 0 or 1, 16/8 total bytes, 24/4 schema, 28/4 zero, 32/32 BLAKE3 directory digest|
|ChunkDirectory at 64|0/8 ASCII BYUFDIR1, 8/4 count 1–64, 12/4 stride 64, 16/8 table at 128, 24/8 payload area at 128 + 64 × count, 32/32 zero|
|ChunkEntry at 128 + 64 × i|0/2 type, 2/2 flags, 4/4 ordinal i starting at zero, 8/8 absolute offset, 16/8 nonzero stored size, 24/8 zero, 32/32 BLAKE3 of stored bytes|

Payloads follow table order. Round each start up to a multiple of 64 using the previous end. Intervening bytes are zero. No trailer. Maximum 65,536 bytes including all headers, padding and data for this experiment. Root digest covers the complete header with its digest field zeroed, followed by the directory and all entries including their digests. This is an unkeyed consistency check. It cannot certify an author, authenticate the directory against an active party or grant access.

Profile 0 starts with exactly one required public UTF-8 base. Flags 1 means required. Remaining chunks have flags 0 and are optional for preview. The visibility of this base must be an explicit issue decision. No other cleartext in the same file is private either. Profile 1 has schema 0 and exclusively required opaque type 3 chunks. The base reader returns Locked. It cannot fall back to a public preview. The schema is a descriptive hint, 1 for the text example and 3 for the briefing example. Do not dispatch code, infer consent or issue a grant from a hint. Unknown semantics block editing. Type registration and required flags are separate. A basic reader recognises core IDs and validates their framing. A content editor needs the actual semantics before changing them.

|Hexadecimal IDs|Reader and writer rule|
|---|---|
|0000, unassigned 0001–0FFF|UnknownCoreType. Only listed core IDs are recognised.|
|1000 and 1004–7FFF|Optional inert data only. Preserve unknown bytes exactly on round trip. Reject required entries in this range.|
|1001–1003 and 8000–FFFF|ForbiddenChunkType. The three explicit exceptions reserve code, capability and executable signature IDs. The upper range is closed.|

This pre-release revision narrows earlier experimental optional IDs. Earlier test values 8484 and C001 now fail. Never convert an unknown type automatically. All three original editions are unchanged.

1. Check the prefix (Bounds if shorter than eight bytes), file and directory markers (InvalidMagic), revision (UnsupportedVersion with u16 major and minor), framing and table digest (HeaderChecksumMismatch).
2. Scan records in order, stopping at the first directory error. Check the type, flags, size, offset, non-overlap, canonical alignment, ordinal, reserved fields and exact total extent. No payload or padding is inspected during this scan. Entry diagnostics carry the zero-based entry_index and chunk_type as u16 values. OutOfOrderOrOverlap, MisalignedChunk and ChunkOutOfBounds distinguish layout errors.
3. Check padding, then the public base digest and text if present. Integrity identifies a mismatched payload digest. InvalidEntry reports malformed contents or layout. Mandatory reports a flag or base placement error. A valid closed edition returns Locked on a text request.

A file has no execution semantics. A type reservation does not identify executable bit patterns in arbitrary attachments. No consumer may dispatch a payload as code. No authority follows from a digest or a type.

## Extension vocabulary and maturity

|ID|Name and implemented boundary|
|---|---|
|0001|BasePayload. Raw UTF-8 without controls except tab and LF. Standalone public reading sample. No CBOR or LZ4 dependency.|
|0002|CdcHistory. Opaque proposal sample and History trait. No automatic merging or CDC implementation.|
|0003|ZeroTrustCrypto. Opaque, longer than 28 bytes. The sample uses a 12-byte nonce, ciphertext and 16-byte tag from an installed standard ChaCha20-Poly1305 implementation. A Decryptable provider may fill an explicitly bounded zeroizing scratch buffer. This is not a production envelope or memory erasure guarantee. No hidden alternate contents.|
|0004|HolographicParity. This numeric slot denotes ordinary redundancy. The example uses a four-byte exclusive-or over the four equally sized fields of its table. SelfHealing is the service boundary. Multi-erasure reconstruction was measured in a separate host experiment.|
|0005|SemanticIndex. Four synthetic little-endian i16 values in the sample. AiSearchable is a boundary only. No model or usable search index ships with it. Treat derived information as sensitive.|
|0006|MetabolicHints. An explicit static placement preference, sequential in the example. No access counters, personal observations, telemetry or drive reordering.|
|0007|LivePointer. Exact 32-byte BLAKE3 of a manually selected prior object. No paths, automatic search, implicit access or unattended propagation. Test requires a local decision.|
|0100–0108|Text, Image, Vector, Audio, Video, Dataset, Layout, Timeline and Scene. These are type slots. The example dataset stores four four-digit ASCII values 12, 14, 26, 2. Layout is an inert label. No general codecs or content parsers are claimed.|

No other byte contracts are implied for opaque payloads. Validate each extension with an authorised service before interpreting it. Reader::indexed checks the framing, table, padding, base syntax and directory digest against a complete input slice. Only part() and base() return digest-checked contents. Reader::open verifies all payloads. This is not a range transport. Writer::write preflights inputs and serialises into caller-owned memory. Only the returned prefix may be saved. Do not send an entire backing allocation or share its memory pages blindly. Any derived or display layer stays inert. Consistency does not imply suitability for sharing.

## Reproduction

Use an existing toolchain with the locked dependencies already available, Rust 1.100.0 on Linux x86-64. The library forbids unsafe code in its own sources and uses no allocator. Host tests and the example use std. No private key persists. The locked sample cannot be unlocked after generation. It contains only synthetic data. Generated sealed content differs on each run.

```sh
cargo build --offline --locked --target x86_64-unknown-none --release
cargo test --offline --locked --all-targets
cargo fmt --all -- --check
cargo clippy --offline --locked --all-targets -- -D warnings
cargo run --offline --locked --example sample -- new-editions
```

See TESTS.md for evidence thresholds. Build warning for blake3 1.8.9 on this bare-metal target concerns future compiler support of upstream SIMD feature annotations. Disabling runtime SIMD choices did not remove the warning. Review this target before product use. No copying of dependency sources, production signing, release licence or native execution is implied.
