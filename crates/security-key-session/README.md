# Security key session

Sign-in's side of the exchange with a security key (issue #2406): it encrypts the PIN and the salts for the key, opens
what the key gives back, and refuses every answer that is wrong. The questions and answers are those of
`services/security-key`, which reads the key and stays outside this trust.

**State:** host tests with a simulated key. No program uses it. It keeps nothing, and it opens no account.

What it refuses, each with a test:

| Point | Refused |
|---|---|
| Name | An answer for another name than that of sign-in |
| Touch | A credential or secret that nobody touched the key for |
| PIN | A credential or secret without the check of the PIN, and an answer that claims it when none was given |
| Point | A public key or an exchange that is not on the curve |
| Signature | Another key, another challenge, or changed data; also a secret that is not the one in the signed data |
| Copy | A credential that can be copied to another device |
| Fitness | No `hmac-secret`, or another protection level than 2 |
| Secrets | At registration: secrets that are zero, or the same for two salts, or the same with and without the PIN |

Rules for the caller:

- Bring fresh random bytes for each exchange, vector and challenge. There is no fallback. A salt is random at
  registration only; later the caller brings the one that it stored.
- A refusal of the key has no signature. `differ` without the second answer rests on the word of the key service, so
  it does not protect against a bad key together with a bad key service.
- Send the PIN to a registered key only after `recognised`.
- Never send a PIN twice by itself: a wrong one costs the owner an attempt.
- A token proves one request; `Token::prove` takes it away.
- The PIN is used as it was typed. The standard asks for Unicode form NFC; the page that reads the PIN must give that.

The standard gives no proof of who answers first, so the key service could take the place of the key in an exchange.
`docs/decisions/ADR-SECURITY-KEY-CALL-20261231.md` says what limits that.

```sh
cargo +1.101.0 test --locked --manifest-path crates/security-key-session/Cargo.toml
```
