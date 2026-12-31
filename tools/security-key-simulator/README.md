# Simulated security key

A FIDO2 security key in software, for tests of issue #2406. **It protects nothing:** every key and
secret comes from a seed that the test gives.

It takes and gives CTAPHID packets of 64 bytes and follows
[CTAP 2.3](https://fidoalliance.org/specs/fido-v2.3-ps-20260226/) for what sign-in uses: `getInfo`, both PIN
protocols, a credential with `hmac-secret` and `credProtect`, recognition without a touch, eight wrong PINs in
total and three until the key is taken out. It waits until the test touches it. `Faults` makes a key that does
not fit or that lies.

It leaves out what sign-in does not use: discoverable credentials, setting a PIN over the protocol, NFC,
fingerprints and the older U2F messages.

```sh
cargo +1.101.0 test --locked --manifest-path tools/security-key-simulator/Cargo.toml
```

`examples/stdio.rs` gives the packets on standard input and output. On 31 December 2026 the client of the Python
package `fido2` 2.3.0 registered, recognised and opened with it, in both PIN protocols, and checked every
signature. That client shares no code with this repository. This was a manual run, not a gate. A simulated key
shows nothing about physical keys.
