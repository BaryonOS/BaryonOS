//! Signed TPM enrollment record `ENROLL` (REL-05 section 10.5, U13): it names
//! the endorsement key (EK) of the one TPM this device trusts. The signature
//! shows that a record is authentic, not that it is current: the
//! accepted-serial store (U13c) does not exist yet, so a caller must not claim
//! replay protection (C28).
use crate::policy::TrustPolicy;
use crate::{verify_hybrid, Reject, ED25519_SIGNATURE, MLDSA65_SIGNATURE};

/// No other signed format starts with these bytes, so a signature over a
/// manifest or a policy never verifies as an enrollment.
pub const ENROLL_MAGIC: [u8; 8] = *b"BOSENR01";
/// Format 1 named a P-256 key. It is refused: no release ever wrote one.
const FORMAT: u32 = 2;
/// `nameAlg` SHA-384 followed by the digest of the EK public area.
pub const EK_NAME_LEN: usize = 50;
const SIGNED: usize = 92;
/// Exact file length.
pub const ENROLL_LEN: usize = SIGNED + ED25519_SIGNATURE + MLDSA65_SIGNATURE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enrollment {
    /// Strictly greater than every serial the issuer used before.
    pub serial: u32,
    /// Release floor of the device at enrollment.
    pub min_floor: u64,
    pub ek_name: [u8; EK_NAME_LEN],
    pub ed25519_key_id: [u8; 8],
    pub mldsa_key_id: [u8; 8],
}

impl Enrollment {
    fn signed_bytes(&self) -> [u8; SIGNED] {
        let mut b = [0u8; SIGNED];
        b[..8].copy_from_slice(&ENROLL_MAGIC);
        b[8..12].copy_from_slice(&FORMAT.to_le_bytes());
        b[12..16].copy_from_slice(&self.serial.to_le_bytes());
        b[16..24].copy_from_slice(&self.min_floor.to_le_bytes());
        b[24..74].copy_from_slice(&self.ek_name);
        // 74..76 reserved, zero.
        b[76..84].copy_from_slice(&self.ed25519_key_id);
        b[84..].copy_from_slice(&self.mldsa_key_id);
        b
    }

    fn decode(b: &[u8; ENROLL_LEN]) -> Result<Self, Reject> {
        let record = Self {
            serial: u32::from_le_bytes(b[12..16].try_into().unwrap()),
            min_floor: u64::from_le_bytes(b[16..24].try_into().unwrap()),
            ek_name: b[24..74].try_into().unwrap(),
            ed25519_key_id: b[76..84].try_into().unwrap(),
            mldsa_key_id: b[84..SIGNED].try_into().unwrap(),
        };
        // Re-encoding covers the magic, the format and the reserved bytes.
        if record.signed_bytes()[..] != b[..SIGNED]
            || record.serial == 0
            || record.min_floor == 0
            || record.ek_name[..2] != [0x00, 0x0c]
        {
            return Err(Reject::Format);
        }
        Ok(record)
    }
}

impl TrustPolicy<'_> {
    /// Verify an `ENROLL` file against the signer table in force. The signer
    /// window applies to the record's own floor, so a record outlives a normal
    /// key rotation; revoking the key ends it.
    pub fn verify_enrollment(&self, file: &[u8]) -> Result<Enrollment, Reject> {
        let file: &[u8; ENROLL_LEN] = file.try_into().map_err(|_| Reject::Format)?;
        let record = Enrollment::decode(file)?;
        let signer = self.signer(&record.ed25519_key_id, &record.mldsa_key_id)?;
        verify_hybrid(&file[..SIGNED], &file[SIGNED..], &signer.anchors)?;
        signer.covers(record.min_floor)?;
        Ok(record)
    }
}

impl crate::SigningKeys {
    /// Sign an enrollment (host tool and tests); the key IDs become this key's.
    pub fn sign_enrollment(&self, mut record: Enrollment) -> Result<[u8; ENROLL_LEN], Reject> {
        let anchors = self.anchors();
        record.ed25519_key_id = anchors.ed25519_key_id();
        record.mldsa_key_id = anchors.mldsa_key_id();
        let message = record.signed_bytes();
        let mut out = [0u8; ENROLL_LEN];
        out[..SIGNED].copy_from_slice(&message);
        self.sign_hybrid(&message, &mut out[SIGNED..])?;
        Enrollment::decode(&out)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::Signer;
    use crate::SigningKeys;

    fn keys(seed: u8) -> SigningKeys {
        SigningKeys::from_seeds(&[seed; 32], &[seed + 1; 32])
    }
    fn signer(keys: &SigningKeys) -> Signer {
        Signer {
            anchors: keys.anchors(),
            first_version: 1,
            last_version: 9,
            revoked: false,
        }
    }
    fn record() -> Enrollment {
        let mut ek_name = [0x5a; EK_NAME_LEN];
        ek_name[..2].copy_from_slice(&[0x00, 0x0c]);
        Enrollment {
            serial: 7,
            min_floor: 3,
            ek_name,
            ed25519_key_id: [0; 8],
            mldsa_key_id: [0; 8],
        }
    }
    fn verify(signer: Signer, file: &[u8]) -> Result<Enrollment, Reject> {
        TrustPolicy::new(&[signer]).unwrap().verify_enrollment(file)
    }

    #[test]
    fn a_signed_record_verifies_and_every_changed_byte_is_refused() {
        let keys = keys(1);
        let file = keys.sign_enrollment(record()).unwrap();
        assert_eq!(&file[..8], b"BOSENR01");
        let got = verify(signer(&keys), &file).unwrap();
        assert_eq!(
            (got.serial, got.min_floor, got.ek_name),
            (7, 3, record().ek_name)
        );
        // All signed bytes, then the first and last byte of both signatures.
        let ends = [
            SIGNED,
            SIGNED + ED25519_SIGNATURE - 1,
            SIGNED + ED25519_SIGNATURE,
            ENROLL_LEN - 1,
        ];
        for at in (0..SIGNED).chain(ends) {
            let mut bad = file;
            bad[at] ^= 1;
            assert!(verify(signer(&keys), &bad).is_err(), "byte {at}");
        }
        for length in [0, SIGNED, ENROLL_LEN - 1] {
            assert_eq!(verify(signer(&keys), &file[..length]), Err(Reject::Format));
        }
    }

    #[test]
    fn the_signer_table_decides_who_may_enroll() {
        let (good, other) = (keys(1), keys(9));
        let file = good.sign_enrollment(record()).unwrap();
        let table = signer(&good);
        assert_eq!(verify(signer(&other), &file), Err(Reject::UnknownKey));
        let revoked = Signer {
            revoked: true,
            ..table
        };
        assert_eq!(verify(revoked, &file), Err(Reject::KeyRevoked));
        for (first_version, last_version, want) in [
            (4, 9, Err(Reject::KeyNotYetValid)),
            (1, 2, Err(Reject::KeyExpired)),
            (3, 3, Ok(())),
        ] {
            let window = Signer {
                first_version,
                last_version,
                ..table
            };
            assert_eq!(verify(window, &file).map(drop), want);
        }
    }

    #[test]
    fn values_no_issuer_may_write_are_refused_at_signing() {
        let mut other_hash = record();
        other_hash.ek_name[1] = 0x0b;
        for bad in [
            Enrollment {
                serial: 0,
                ..record()
            },
            Enrollment {
                min_floor: 0,
                ..record()
            },
            other_hash,
        ] {
            assert_eq!(keys(1).sign_enrollment(bad), Err(Reject::Format));
        }
    }

    /// A record of format 1, rightly signed: 34 bytes of Name, 76 signed bytes.
    #[test]
    fn a_record_of_another_format_is_refused() {
        let keys = keys(1);
        let new = keys.sign_enrollment(record()).unwrap();
        for (format, name) in [(1u32, 34), (2, 34), (1, 50), (3, 50)] {
            let mut message = new[..24].to_vec();
            message[8..12].copy_from_slice(&format.to_le_bytes());
            message.extend_from_slice(&[0, if name == 50 { 0x0c } else { 0x0b }]);
            message.resize(24 + name + 2, 0x5a);
            message[24 + name..].fill(0);
            message.extend_from_slice(&new[76..SIGNED]);
            let mut file = message.clone();
            file.resize(message.len() + ENROLL_LEN - SIGNED, 0);
            keys.sign_hybrid(&message, &mut file[message.len()..])
                .unwrap();
            assert_eq!(verify(signer(&keys), &file), Err(Reject::Format));
        }
    }

    #[test]
    fn a_manifest_signature_does_not_enroll() {
        let keys = keys(1);
        let manifest = crate::manifest_for(b"image", 3, 1, &keys.anchors()).unwrap();
        let signed = keys.sign(&manifest).unwrap();
        let mut file = keys.sign_enrollment(record()).unwrap();
        file[SIGNED..]
            .copy_from_slice(&signed[crate::SIGNED_LEN..crate::SIGNED_LEN + ENROLL_LEN - SIGNED]);
        assert_eq!(verify(signer(&keys), &file), Err(Reject::Signature));
    }
}
