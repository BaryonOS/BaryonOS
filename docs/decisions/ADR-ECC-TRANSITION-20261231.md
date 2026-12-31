# ADR-ECC-TRANSITION-20261231 — Moving off small elliptic curves

**Status:** proposed; accepted with the independent review of the pull request that adds
this file.

**Context:** On 30 December 2026 ODNI, ONCD, NSA, CISA and NIST published a
[follow-up statement](https://www.nist.gov/news-events/news/2026/12/usg-follow-joint-statement-post-quantum-cryptography).
It calls DSA, deprecated Diffie-Hellman groups and pairing-based cryptography the most
vulnerable, to be mitigated immediately. It also gives priority to replacing cryptography on
prime-field curves other than P-384 and P-521, with P-256 and Ed25519 as examples. NIST
[revised its dates](https://csrc.nist.gov/projects/crypto-transitions/timelines) on the same
day: these curves are deprecated now and disallowed after 31 December 2027, except to check
existing signatures and to read data that is already protected. A small curve may stay as one part of an approved
hybrid key establishment or of a dual signature. The statement gives no technical details of
a weakness. The NIST table does not name X25519; this ADR treats it like the other small
curves.

**Decision:**

1. No security property of Baryon OS may rest on a small elliptic curve alone where the
   hardware offers another way. A small curve may stay beside ML-KEM or ML-DSA when both
   must hold. There is no fallback to the curve alone.
2. A symmetric key inside the TPM is preferred over a larger curve when signer and verifier
   are the same TPM. P-384 is a step for the endorsement key only (item 5): NIST deprecates
   it after 2028.
3. Formats that become permanent with the first installable image change before that image.
4. The uses found on `main` at `51805acf`:

| Use | Algorithm | Rests on a small curve alone | Decision |
|---|---|---|---|
| Release, recovery and enrolment signatures, policy envelopes (`crates/update-core`) | Ed25519 and ML-DSA-65, both required | No | Keep |
| App packages (`crates/app-package-core`) | Ed25519 and ML-DSA-65, both required | No | Keep |
| TLS key exchange (`services/net-tls`, `services/nas`) | X25519MLKEM768 only | No | Keep |
| Approval of system states at sign-in (PAK, ADR-O2-RECOVERY-20261210) | ECDSA P-256 | Yes | HMAC-SHA-256 inside the TPM, with this ADR, before the first installable image |
| Peer certificates (`services/net-tls`, `services/nas`) | Ed25519 | Yes | ML-DSA-65 before pairing or remote storage enters the product. No product image uses this code yet |
| Proof of the enrolled TPM and the salted session (`crates/tpm-session`, ADR-B03-TPM-IDENTITY-20261222) | ECDH P-256 with the endorsement key | Yes | Remains. See item 5 |
| Check of the loader by the firmware (UEFI Secure Boot) | Set by the firmware and its certificates; the test chain has RSA-2048 keys | Not on a curve, but classical | Remains. The dual signatures of a release start after this check and do not cover it |
| Device licence key (ADR-DEVICE-LICENCE-20261216, not built) | ECC P-256 | Yes | Decide again before it is built |
| Signatures on hardware test records (`docs/drivers/hw-allowed-signers`) | SSH keys | Yes | Development evidence, no product trust. Follows the signing tools |

   No own code uses DSA, finite-field Diffie-Hellman or pairing-based cryptography. RSA
   occurs only in the Secure Boot chain.
5. **What remains.** Someone who breaks P-256 and can change or record the connection to a
   separate TPM chip can imitate that TPM or read a session. The account's root secret does
   not cross that connection unmasked (ADR-O2-RECOVERY-20261210, last amendment), so a
   recording leaves the user secret to be guessed. Three steps, in this order:
   1. The mask, before the first installable image. It is in place.
   2. An endorsement key on P-384 (template H-3 of the TCG EK Credential Profile), before
      the first start on a physical PC. The TCG PC Client Platform TPM Profile requires
      P-384 since version 1.04. NIST accepts it through 2028 and disallows it after 2032.
      The `ENROLL` record needs a new format for the longer name. RSA-2048 is in older chips
      too, but needs an RSA-OAEP library; it is a choice only if a chip without P-384 must
      be supported.
   3. An endorsement key on ML-KEM. Version 1.85 of the TPM library adds it and the profile
      for PCs prepares it. No TPM with it has been tested here. Only this step also covers a
      quantum computer.
6. Public HTTPS sites choose their own certificates. A later client for them accepts what
   the public certificate system offers and must not present that as post-quantum
   authentication.

**Consequences:** Sign-in records of earlier test installations are refused. No claim that
the system, sign-in or the TPM connection is quantum-safe follows from this ADR.

**Verification:** tests that a changed or missing half of a dual signature is refused exist
in `crates/update-core` and `crates/app-package-core`. The evidence for the PAK is in
the pull request that adds this file, that for the mask in the pull request that adds the
mask. Both name the runs against a software TPM and the runs in a virtual machine
separately. No physical TPM was used.

**Rollback:** revert the change of the PAK before the first installable image. After it, a
return to P-256 would need a new record version and is not intended.
