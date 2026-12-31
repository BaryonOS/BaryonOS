# ctap-core

The messages between Baryon OS and a security key, without any secret or cryptography: CTAPHID packets
(`hid`), the CBOR form of the protocol (`cbor`) and the few CTAP2 commands that sign-in needs (`message`).
Source: [CTAP 2.3](https://fidoalliance.org/specs/fido-v2.3-ps-20260226/), sections 6, 8 and 11.2. Issue #2406.

Everything that comes from the key is hostile input. The decoder:

- accepts a message of at most 2,048 bytes, although the protocol allows 7,609;
- refuses lengths without an end, tags, floating point, more than four levels, longer number forms than
  needed, and map keys that are repeated or out of order;
- ignores map keys that it does not know, as section 8 of the standard requires;
- does not allocate, and has no `unsafe` code.

Time limits belong to the process that talks to the key: a key that only sends "still busy" never ends a
message here. PIN, tokens and the secret of the key pass only in encrypted form; this crate never sees them.

Nothing uses this crate yet. It is not part of an image.
