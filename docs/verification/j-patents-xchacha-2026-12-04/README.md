# Targeted XChaCha20-Poly1305 patent-screen evidence

Search date: `2026-12-04` UTC. Selected source commit:
`7c42143e63d06b5487a0a48542f97f59f6082bb0`. The
[screen](../../legal/j10-patents-xchacha.md) identifies the search terms,
territories, publications, exact claims, observed source behavior, judgement
and smallest follow-up. Patent publications and the RFC are linked there.

Source inspection commands (exit **0**):

```sh
rg -n 'chacha20poly1305|ChaCha20Poly1305|stream_cipher|ChaCha20' services/keyring sdk/examples/keyring sdk/examples/desktop-init kernel/src
rg -n 'passphrase|backup|catalog|repository endpoint' services/keyring/src sdk/examples/keyring/src
rg -n 'fn new|seek|block|counter|apply_keystream' CARGO_SOURCE/chacha20poly1305-0.11.0/src/cipher.rs
sha256sum CARGO_ARCHIVE/chacha20poly1305-0.11.0.crate
```

The first and third `rg` and `sha256sum` each exited **0**. The second `rg`
returned no matching lines (exit **1**, expected), limiting that negative
observation to those two source subtrees. `CARGO_SOURCE` and `CARGO_ARCHIVE`
denote the installed registry source and archive directories; the archived
crate checksum matches `docs/legal/j10-registry-crates.json`. The archive SHA-256
was `9b89e1c441e926b9c82a8d023f6e1b7ae0adcfaa7d621814e4d60789bac751cb`.
The inspected `cipher.rs` derives the MAC key from 32 initial-block bytes and
then calls `seek(64)` before message encryption. The grant-claim and RFC
comparisons were manual source reads, not executable patent tests.

**NOT RUN:** official patent classification/family and national-register
status checks, a complete claims chart, exhaustive worldwide search, exact
binary linked-code mapping, or an external legal opinion. The web-search
index can omit publications; patent status and infringement were not certified.
