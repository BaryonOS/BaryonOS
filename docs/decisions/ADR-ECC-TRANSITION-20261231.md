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
| Proof of the enrolled TPM and the salted session (`crates/tpm-session`, ADR-B03-TPM-IDENTITY-20261222) | ECDH P-384 with the endorsement key, before 31 December 2026 P-256; RSA-2048 on a TPM without P-384 | On a curve of the accepted size, or on RSA, alone | P-384 or RSA-2048 now, ML-KEM later. See item 5 |
| Check of the loader by the firmware (UEFI Secure Boot) | Set by the firmware and its certificates; the test chain has RSA-2048 keys | Not on a curve, but classical | Remains. The dual signatures of a release start after this check and do not cover it |
| Exchange with a security key (`crates/security-key-session`, #2406, not in a product) | ECDH and ECDSA P-256, AES-256-CBC, HMAC-SHA-256 | The exchange and the signature, yes | Forced by the standard, which offers nothing else yet. Only inside this exchange, and never the only protection: a sealed share in the TPM stands beside it. Follow the standard when it gets a post-quantum form |
| Device licence key (ADR-DEVICE-LICENCE-20261216, not built) | ECC P-256 | Yes | Decide again before it is built |
| Signatures on hardware test records (`docs/drivers/hw-allowed-signers`) | SSH keys | Yes | Development evidence, no product trust. Follows the signing tools |

   No own code uses DSA, finite-field Diffie-Hellman or pairing-based cryptography. RSA
   occurs in the Secure Boot chain and in the endorsement key of an older TPM.
5. **What remains.** Someone who breaks P-384 and can change or record the connection to a
   separate TPM chip can imitate that TPM or read a session. The account's root secret does
   not cross that connection unmasked (ADR-O2-RECOVERY-20261210, last amendment), so a
   recording leaves the user secret to be guessed. Three steps, in this order:
   1. The mask, before the first installable image. It is in place.
   2. An endorsement key on P-384 (template H-3, [T1]), before the first installable image,
      because the registration of a computer holds its name. It is in place
      (ADR-B03-TPM-IDENTITY-20261222, amendment). The TPM profile for PCs requires P-384
      since version 1.04 ([T2]). NIST accepts it through 2028 and disallows it after 2032.
      A TPM without SHA-384 gets the same curve with SHA-256, and one without P-384 a key of
      RSA-2048 (same ADR, second amendment). NIST gives P-384 and RSA-2048 the same dates.
   3. An endorsement key on ML-KEM. Version 185 of the TPM library defines it ([T3]). The
      profile for PCs of [T2] does not ask for it. No TPM with it has been tested here. Only
      this step also covers a quantum computer.
6. **The floor is TPM 2.0 that passes the checks of the installer.** Every computer gets the
   strongest of these that its TPM has. The registration fixes it, and nothing lowers it later.
   Someone on the connection can make class A into A2 at the registration, which is no weaker
   against a break of the curve, but not either of them into B.

   | Class | Endorsement key | State |
   |---|---|---|
   | A | P-384 with SHA-384 | Supported |
   | A2 | P-384 with SHA-256 | Supported |
   | B | RSA-2048 | Supported, with the advice to choose a long password |
   | None | TPM 1.2 or no TPM, a key that can be broken, unsafe limits on wrong attempts | Refused, with the reason |

   Without a TPM 2.0 nothing limits guesses on a stolen disk, nothing notices that an older
   system was put back, and the second source of random numbers is missing
   (ADR-ENTROPY-SOURCES-20261230). A separate TPM 2.0 module that the board supports counts.
   A date alone never locks anybody out of a computer that is in use.
7. Public HTTPS sites choose their own certificates. A later client for them accepts what
   the public certificate system offers and must not present that as post-quantum
   authentication.

**Consequences:** Sign-in records of earlier test installations are refused. No claim that
the system, sign-in or the TPM connection is quantum-safe follows from this ADR.

**Verification:** tests that a changed or missing half of a dual signature is refused exist
in `crates/update-core` and `crates/app-package-core`. The evidence for the PAK is in
the pull request that adds this file, that for the mask in #2357 and that for the
endorsement key in #2362. Each names the runs against a software TPM and the runs in a
virtual machine separately. No physical TPM was used.

**Sources of the Trusted Computing Group:**

- [T1] *TCG EK Credential Profile for TPM Family 2.0; Level 0*, version 2.5, revision 2,
  26 January 2022, B.4.6 (template H-3) and B.6.5 (its policy). The public review of version
  2.6 has the same template and policy.
  <https://trustedcomputinggroup.org/wp-content/uploads/TCG-EK-Credential-Profile-V-2.5-R2_published.pdf>
- [T2] *TCG PC Client Platform TPM Profile Specification for TPM 2.0*, version 1.06,
  30 April 2025, 4.3, table 4 ("Mandatory as of Platform TPM Profile 1.04").
  <https://trustedcomputinggroup.org/wp-content/uploads/PC-Client-Specific-Platform-TPM-Profile-for-TPM-2p0-Version-1p06_pub.pdf>
- [T3] *Trusted Platform Module 2.0 Library, Part 2: Structures*, version 185,
  12 March 2026, 11.2.6 (ML-KEM).
  <https://cdn.trustedcomputinggroup.org/production/Trusted_Platform_Module_2_0_Library_Part_2_Structures_Version_185_pub_c0a962a931.pdf>

**Rollback:** revert the change of the PAK before the first installable image. After it, a
return to P-256 would need a new record version and is not intended.
