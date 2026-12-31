# ADR-B03-TPM-IDENTITY-20261222 — Proof that a TPM is the enrolled one

**Status:** accepted within ADR-B03-PRODUCT-TPM-20261217 and REL-05 section 10.5
(step S3b); independent review in the pull request that adds this file. The
product loader of the TEST profile uses the proof (item 7). The kernel and the
default loader do not.

**Context:**

- The project owner decided on 25 November 2026 (C665) that the TPM is bound
  cryptographically to the device. REL-05 left two choices open: the endorsement
  key (EK) template (U13a) and the cryptographic library for a salted session
  (U13b).
- The product loader treats every TPM as not enrolled, because nothing can
  prove its identity. Installing recovery images and raising the version floor
  depend on that proof.
- `drivers/tpm-crb` has no cryptographic dependency, and the kernel and other
  consumers use it. That must stay so.

**Decision:**

1. **EK template (U13a).** Template L-2 of the TCG EK Credential Profile: ECC
   NIST P-256, name algorithm SHA-256, AES-128-CFB, with the standard
   `PolicySecret(TPM_RH_ENDORSEMENT)` policy and an empty endorsement
   authorization. The loader computes the EK Name from the public area and does
   not use the Name that the TPM reports. No EK certificate is read: the signed
   record names the key.
2. **Library (U13b).** `p256` 0.14.0 for the key agreement. HMAC-SHA-256 comes
   from the reviewed copy of `hmac` 0.13.0 in `services/keyring/vendor/`, which
   wipes its key block, and SHA-256 from `sha2` 0.11.3, which the loader already
   uses. KDFa and KDFe are the constructions of the TPM 2.0 Library
   Specification, Part 1. The dependency review is in `docs/DEPENDENCIES.md`.
3. **Placement.** The new crate `crates/tpm-session` holds the protocol and all
   cryptography. `drivers/tpm-crb` gains only encodings. It has no function that
   decodes an authenticated response without the verdict of the caller on its
   HMAC.
4. **What is proven.** The first command in the salted session reads PCR 13. The
   identity therefore does not depend on any NV index, and a TPM that was
   cleared while it kept its EK is still recognised as the same TPM.
5. **Entropy.** The proof is worth as much as the ephemeral secret. The caller
   passes 64 bytes from `EFI_RNG_PROTOCOL`. Without that source the identity is
   not verified; there is no fallback, and `TPM2_GetRandom` is excluded because
   the TPM is the party under test.
6. **Record format.** `ENROLL` is 3449 bytes, little-endian:

   | Offset | Size | Field |
   |---:|---:|---|
   | 0 | 8 | magic `NOSENR01` |
   | 8 | 4 | format, 1 |
   | 12 | 4 | serial, not 0 |
   | 16 | 8 | minimum release floor at enrollment, not 0 |
   | 24 | 34 | EK Name, name algorithm SHA-256 |
   | 58 | 2 | zero |
   | 60 | 8 | Ed25519 key ID |
   | 68 | 8 | ML-DSA-65 key ID |
   | 76 | 64 | Ed25519 signature over bytes 0 to 75 |
   | 140 | 3309 | ML-DSA-65 signature over the same bytes |

   Both signatures are required. The signer table that decides on releases also
   decides on this record: a revoked key is refused, and the version window of
   the key applies to the minimum floor in the record.

7. **Loader.** `product-boot-test` reads `\ENROLL` from the ESP root before it
   asks the TPM anything else than PCR 13, and gives `trial::product_step` one
   of these observations:

   | Observation | Class |
   |---|---|
   | no record | `UNENROLLED`; without a TPM `ABSENT` |
   | record present, no TPM | `ABSENT:ENROLLED` |
   | record unreadable or not signed | `MISMATCH`, with `BOOT:ENROLL:REJECTED:<reason>` |
   | the TPM does not prove that it holds the recorded EK | `MISMATCH` |
   | no `EFI_RNG_PROTOCOL`, or it fails | `FAULT`: the TPM is present but not usable, so only the slot at the UEFI floor boots and no trial starts |
   | proven, PCR 13 not zero | `FAULT:PCR_DIRTY` |
   | proven, an update index missing, refused or with another public area | `ANCHOR_LOST` |
   | proven, all update indices as specified | the decision of REL-05 section 7 |

   The update indices are read in the proven session, so their contents carry
   the HMAC of the enrolled TPM. After the `CLOSED` extend the loader runs the
   proof again and hands over only if PCR 13 then has the `CLOSED` value;
   otherwise it stops with `BOOT:FAIL:TPM_EXTEND`. The writes of a
   plan follow ADR-B03-RECOVERY-SLOTS-20261222 item 8.

**Consequences:**

- A replaced TPM, a TPM that only copies the enrolled public key, a changed
  response and a replayed response are refused.
- A response that says an NV index does not exist is an error, and a TPM error
  carries no HMAC. A caller must treat it as missing state and never as
  permission.
- The signature shows that a record is authentic, not that it is current. The
  accepted-serial store (U13c) does not exist, so replay of an older record
  (case C28) stays open.
- An attacker who controls the bus while the machine runs can still refuse
  service. An attacker who can extract the EK is outside this design.
- The proof shows that the holder of the enrolled key answered, not that this
  TPM sits in this machine. A replacement device that relays the session to the
  original TPM elsewhere passes. The salted session cannot prevent that.
- `PCR_Extend` happens outside the session. Only an authenticated PCR read after
  the last extend shows that the extend arrived, so a caller that relies on the
  phase must read the PCR again.

**Verification:** `crates/tpm-session/examples/swtpm.rs` runs the protocol on a
disposable swtpm; `crates/tpm-session/tests/transcript.rs` replays that exchange
and changes its bytes. `tools/run_product_boot.py` boots seven enrolled cases in
QEMU with a disposable swtpm: proven, trial held, cleared, replaced by a TPM with
the same index contents, forged record, no entropy and no TPM. In every case the
store, the UEFI floor and the update indices are the same before and after. They
cover the identity part of C23 and C24. The writes of C23, the higher and lower
floors of C25 and C26, and C27 to C30 are not executed.

**Rejected:**

- *RSA-2048 EK:* needs RSA-OAEP, a larger dependency, and gives no benefit here.
- *Comparing public areas, NV indices or device properties:* a copy passes.
- *Identity from an HMAC-authenticated NV read only:* a cleared TPM would look
  like a replaced one.
- *The cryptography as an optional feature of `drivers/tpm-crb`:* feature
  unification could bring it into the kernel.

**Amendment of 31 December 2026: the endorsement key is on P-384.** Source:
[ADR-ECC-TRANSITION-20261231](ADR-ECC-TRANSITION-20261231.md), item 5, and #2351. Where
the text above says otherwise, this amendment applies.

- **Item 1, template.** H-3 of the TCG EK Credential Profile 2.5 (B.4.6): ECC NIST P-384,
  name algorithm SHA-384, AES-256-CFB, the policy PolicyB (B.6.5) and an empty unique
  field. `tools/tpm_seed.py` computes that policy from the rules in B.6, apart from the
  Rust code, and a TPM gives both the same Name. The Name has 50 bytes and is a type of its own;
  Names of other objects and of NV indices keep SHA-256 and 34 bytes.
- **Item 2, library.** `p384` 0.14.0 replaces `p256` 0.14.0, from the same project. A public
  key off the curve is refused before any calculation with it.
- **Session.** The salt follows the name algorithm of the key: KDFe with SHA-384, 48
  bytes. The session itself keeps SHA-256, for its HMAC, KDFa and nonces. These are
  symmetric uses of SHA-256, which the statement on elliptic curves does not concern, and
  every other object and policy of this design uses that hash.
- **Item 5, entropy.** 80 bytes: 48 for the ephemeral secret and 32 for the first nonce.
- **Item 6, `ENROLL` format 2.** 3465 bytes. The magic in the code is `BOSENR01`.

  | Offset | Size | Field |
  |---:|---:|---|
  | 0 | 8 | magic `BOSENR01` |
  | 8 | 4 | format, 2 |
  | 12 | 4 | serial, not 0 |
  | 16 | 8 | minimum release floor at enrollment, not 0 |
  | 24 | 50 | EK Name, name algorithm SHA-384 |
  | 74 | 2 | zero |
  | 76 | 8 | Ed25519 key ID |
  | 84 | 8 | ML-DSA-65 key ID |
  | 92 | 64 | Ed25519 signature over bytes 0 to 91 |
  | 156 | 3309 | ML-DSA-65 signature over the same bytes |

- **`REGISTERED`.** The firmware variable of a registration holds the same Name. It is
  `BOSREG02`, 104 bytes. Neither earlier format was ever in a release.
- **Another format is refused.** An old or a newer `ENROLL` is a rejected record, so the
  identity is `MISMATCH`. An old or a newer `REGISTERED` is a record that cannot be read, so the
  start stops with reason 1. Neither is taken for a computer without a registration, and
  neither is converted. The loader does not say which of the two it is.
- **A TPM without P-384 is refused.** There is no fallback to P-256 or RSA. The installation
  medium tries the key before it writes anything to the TPM, the firmware or a disk. If the
  TPM refuses the fixed template itself, the installer shows support code C7: the security
  chip is too old. A TPM that fails in another way keeps code C4, and one that is absent
  keeps C1. At a later start such a TPM is another TPM than the registered one.
  This was tried once against a software TPM that was built without the curve; the
  packaged software TPM of the hosted checks cannot leave it out.
- **Limit.** The refusal carries no HMAC. Whoever controls the connection to a separate TPM
  chip can cause it, and gains only that the installation stops.

**Second amendment of 31 December 2026: two more kinds of key for an older TPM.** Source: the
owner's requirement that Baryon OS also runs on older hardware with the strongest protection
that it can give, and the decision note #2399. Where the text above says otherwise, this
amendment applies.

- **Which key.** A computer gets one endorsement key at its registration, and never another
  one after that. P-384 comes first. Only when the TPM refuses that template itself, the
  installer and the first start try the next: P-384 with SHA-256, and after that RSA-2048,
  template L-1 of the same profile (B.3.3) with name algorithm SHA-256 and AES-128-CFB.
- **P-384 with SHA-256** is for a TPM with that curve and without SHA-384. The profile has no
  template for it. It is L-2 (B.3.4) with P-384 in the place of P-256 and an empty unique field, as in H-3.
  The salt comes from KDFe with SHA-256 and has 32 bytes. The key is made at each start, as
  that with SHA-384. Every session uses SHA-256 with each kind of key, so this kind has the
  same strength against someone who breaks the curve. The loader therefore asks nothing more when
  someone on the connection causes the refusal of SHA-384.
- **No choice for an attacker.** The refusal has no HMAC, so someone on the connection can cause
  it. The loader therefore asks for the curve P-384 again inside the session that proved the
  RSA key. When the TPM has it, the registration stops with C7. A later start does not ask:
  new firmware with P-384 does not lock anybody out. The recorded Name alone says which kind of
  key it is; a later start never tries the other kind.
  A TPM with that curve is never given the RSA key: when it refuses both templates with P-384, the
  registration stops with C7 too. The text of C7 names both reasons: no usable
  kind of key, or answers that do not agree.
- **The key stays in the TPM.** The TPM needs seconds to minutes for an RSA key, so the loader
  keeps it: at `0x81010001`, or at `0x8101b320` when something else is there. It removes and
  replaces nothing of somebody else; when both places are taken the installation stops with C4.
  The stored key is a copy. When it is gone the loader makes it again and compares the Name.
  `TPM2_Clear` removes the stored copy, but the key that the TPM makes afterwards is the same: only the
  seed of the storage keys is new. Before the loader makes an RSA key, at any start, the screen
  says that this can take minutes and that the computer must stay on.
  The kernel only reads those two places. The loader and AUTH compare the Name each time. The key can
  stay behind after an installation that was refused; it holds no secret and gives no right.
- **Keys that can be broken.** Firmware of one maker made RSA keys that can be factored
  (CVE-2017-15361). The loader recognises them by the published fingerprint and refuses them
  before it stores anything, with the new reason 13 and support code C9. The advice is new firmware
  *before* the installation, because that changes the key.
- **Session.** RSAES-OAEP with SHA-256 and the label `SECRET`, with a salt of 32 bytes. Everything
  else is the same. Only the public key is used, so RUSTSEC-2023-0071, which concerns private
  keys, does not apply. The calculation uses `crypto-bigint`, which `p384` brings already; the
  `rsa` crate needs an allocator, which the loader and AUTH do not have. The exponent is
  fixed at 65537, and the time does not depend on the secret.
- **Item 5, entropy.** 96 bytes: 64 for the ephemeral secret of either kind, 32 for the nonce.
- **`REGISTERED`.** An RSA key has its own record `BOSREG03`: 34 bytes of Name and 16 zeros in
  the same place. P-384 with SHA-256 has `BOSREG04`: 34 bytes of Name, a byte 1 and 15 zeros. That
  byte tells the two apart where only the Name is handed on. `BOSREG02` stays the record of P-384
  with SHA-384. Each refuses the Name of the others. `ENROLL` format 2 stays for that last one only.
  A trial installation has the same three kinds as `BOSRGT01` (P-384 with SHA-384), `BOSRGT02` (RSA-2048)
  and `BOSRGT03` (P-384 with SHA-256).
- **What it protects.** RSA-2048 has about 112 bits of strength, P-384 about 192. Someone who recorded
  the connection to a separate chip, has the disk, and breaks that key can guess the password
  without the limit of the TPM. The page for a new password therefore advises a long one on
  such a computer. NIST accepts both keys through 2028 and disallows both from 2033. A
  quantum computer breaks both.
- **Limits.** A firmware driver that gives a command less time than the TPM needs for the key
  makes the installation stop with C4. The text above says where the
  tests ran; no physical TPM made either key here.
  A key of RSA-2048 needs a place in the TPM at every start. Someone who may use the owner
  hierarchy can remove it, and then fill both places or set an owner password. The loader
  cannot put the key back then, and the computer starts in recovery. That person can also
  delete the update indices, which has the same effect for both kinds; no secret is disclosed.

**Rollback:** remove the `ENROLL` reader and `prove` from the product loader,
then `crates/tpm-session`, the `enroll` module and command and the
salted-session codecs. Without a record on the ESP the loader behaves as before,
and no NV index changes.
