# Key service

The process between a security key and sign-in (issue #2406). It is the only one that reads what a key says, and it
keeps no secret: the PIN and the secret of the key pass through it encrypted for the other end. The standard
gives sign-in no proof of who answers first, so this process stays trusted with the exchange of the PIN. It has no
storage, no network, no TPM and no screen.

**State:** the logic runs in host tests, and in a virtual machine as part of a test program
(`sdk/examples/security-key-probe`), always with a simulated key. There is no product program and no use in sign-in.
The kernel side is in `docs/decisions/ADR-SECURITY-KEY-CALL-20261231.md`.

- `ask.rs`: the six questions that sign-in may ask, and the fields of the answers. The name at the key is fixed, so
  this process cannot ask for the login of a website.
- `wire.rs`: KEY1, messages of 256 bytes. Sign-in starts one question and then asks how far it is.
- `service.rs`: one key from the moment that it is found until it leaves. `Port` is what the kernel must offer.

Rules:

- One process for each key. When the key leaves, or sign-in wants the next one, the process ends, so a bad key
  leaves nothing behind for the next one.
- It has no random source. Sign-in gives each process eight random bytes, and before them it takes no key.
  Until then its answers look as if there is no key, so sign-in has to check the answer to `SEED`.
- A question names the number of its key. A PIN for one key never goes to another.
- A silent key is given up after two seconds. A question ends after twenty, with the touch.
- Sign-in trusts no answer. It checks the name, the touch, the PIN, the point on the curve and the signature itself.

```sh
cargo +1.101.0 test --locked --manifest-path services/security-key/Cargo.toml
```
