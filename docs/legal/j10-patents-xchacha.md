# J-10 targeted patent screen: XChaCha20-Poly1305 keyring use

This is one dated, internal patent screen for the selected Windows QEMU test
image, not a freedom-to-operate opinion or an image-wide clearance.

## Scope and search

- **Scenario:** public test-image distribution of source commit
  `7c42143e63d06b5487a0a48542f97f59f6082bb0`, inner package SHA-256
  `ba76b1becb46fefc2698af4930b9e9ff5d24fcb135b69478db181f6e2c6c7dbf`.
  Netherlands is provisional pending owner decision D4. US and EP publications
  were also screened because a public image can be obtained outside NL.
- **Search date:** 2026-12-04 UTC. Queries were `XChaCha20 Poly1305` and
  `ChaCha20 Poly1305` combined with `US`, `EP` and `NL` publication prefixes;
  identified grant claims were read, along with [RFC 8439 §§2.6 and
  2.8](https://www.rfc-editor.org/info/rfc8439/). The [EPO's Espacenet
  coverage note](https://www.epo.org/en/service-support/faq/searching-patents/espacenet-worldwide-patent-search/what-coverage-worldwide)
  warns that worldwide publication data can have gaps. These web queries are
  a targeted screen, not an exhaustive official classification search.
- **Technique (`source`, `run-report`, `j-observed`):**
  `services/keyring/src/lib.rs`, `persistent.rs` and `records.rs` at the
  selected source commit use `XChaCha20Poly1305` for sealing. The build report
  lists `chacha20poly1305` 0.11.0, and the published kernel has related
  symbols according to [J-00](j00-bundle-redistribution.md). The exact
  archived crate is SHA-256
  `9b89e1c441e926b9c82a8d023f6e1b7ae0adcfaa7d621814e4d60789bac751cb`.
  In that archive, `src/lib.rs` aliases `XChaCha20Poly1305` to an extended
  24-byte-nonce variant; `src/cipher.rs` takes 32 bytes from the initial
  ChaCha block as the Poly1305 key, then seeks to the next 64-byte block for
  encryption. Thus the remaining 32 bytes of the initial block are not used
  as message keystream. This matches the relevant step of RFC 8439 §2.6,
  although the project uses the extended-nonce variant. The
  [exact-image symbol screen](j20-linked-symbols.json) finds three
  direct `chacha20poly1305` and four direct `poly1305` namespace symbols in
  the published keyring-service ELF. This is retained-code evidence; complete source-to-
  instruction mapping remains open.

## Relevant publications and claim comparison

| Publication and territory | Relevant grant claims | Source-bound comparison and measure |
| --- | --- | --- |
| [US 12,675,584 B2](https://patents.google.com/patent/US12675584B2/en), US, published 2026-07-07 | Independent claims 1, 11 and 16 require a first part of the message keystream from the initial block that also yields the hash key. | The pinned 0.11.0 cipher seeks to block 1 after deriving the MAC key, leaving the initial block's remainder unused. This distinguishes the inspected path from that claim element. Preserve that implementation; re-screen any proposed optimisation that uses the initial-block remainder. Do not infer the status of other claims or future builds from this comparison. |
| [US 12,309,256 B2](https://patents.google.com/patent/US12309256B2/en), US, published 2025-05-20 | Independent claims 1, 7 and 13 describe generating a pseudorandom hash key using plaintext or ciphertext and constant bits. | The pinned cipher derives the Poly1305 key from the key/nonce-driven initial block before processing message bytes. The described message-dependent derivation is not observed in the inspected source. Preserve that path and recheck when linked binaries and any alternative AEAD implementation are reconciled. |
| [EP 4 305 799 B1](https://patents.google.com/patent/EP4305799B1/en), EP, published 2026-01-28 | Independent claim 1 combines a primary key, customer passphrase, encrypted-key catalog and distinct backup application instances; dependent claim 7 names ChaCha20-Poly1305. | The selected keyring source uses XChaCha for sealing; a targeted search of `services/keyring/src` and `sdk/examples/keyring/src` found no `passphrase`, `backup`, `catalog` or `repository endpoint` path. Algorithm naming alone does not establish claim 1's workflow. Obtain an end-to-end backup/key-management feature map and verify territorial grant status before any supported release. |

The patent links reproduce the published grant documents; their automated
family/status indicators were **not** treated as authoritative. In
particular, the EP publication lists NL among designated states, but this
screen did not confirm whether it remains effective in NL through an official
national register. This territorial question remains open. A textual search
returning no additional NL-numbered result is not proof of no NL rights.

**Internal verdict (`judgement`): not yet determinable** for patent clearance
of this technique in the selected public test-image scenario. The inspected
claim elements above have motivated, source-bound distinctions, but the
search is incomplete and exact retained implementation and territorial
status are not fully established. The smallest next change is evidentiary:
finish linked-code mapping, perform an official US/EP/NL classification and
family/status search, and compare any further live independent claims with
the retained implementation. If a credible overlapping live claim remains,
the project owner decides whether to seek a formal external opinion or change
the implementation after GOLF; J does not alter product code.

This covers only the keyring AEAD technique. Firmware, update authenticity,
storage synchronisation, font rasterisation and other risky techniques still
need their own dated country-specific screens. Commands and evidence limits
are in [verification](../verification/j-patents-xchacha-2026-12-04/README.md).
