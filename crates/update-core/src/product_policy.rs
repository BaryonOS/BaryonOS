//! The signed policy of the product: which release keys count, and the lowest version that
//! may start (ADR-B03-PRODUCT-POLICY-20261231). The bytes are those of
//! ADR-KEPT-DISK-FORMAT-20261231, item 2. Nothing here touches a disk, a variable or a TPM:
//! the loader does that, with the answers of this module. No loader uses it yet.
use crate::policy::{
    root_identifier, u64_at, PolicyReject, Signer, Table, HYBRID_SIGNATURE_LEN, SIGNER_ENTRY_LEN,
};
use crate::{sha256, verify_hybrid, Manifest, Reject, TrustAnchors, MANIFEST_LEN, SECTOR};

pub const MAGIC: [u8; 8] = *b"BOSPOL01";
pub const RECORD_MAGIC: [u8; 8] = *b"BOSPLR01";
pub const TARGET: [u8; 16] = *b"BARYON-X86_64-01";
pub const FORMAT: u16 = 1;
pub const HEADER_LEN: usize = 256;
/// Bytes from here to the keys are for rules for each line of versions. A loader that does
/// not know such rules must not ignore them.
const RESERVED: usize = 88;
/// A revoked key keeps its place in every later policy.
pub const MAX_KEYS: usize = 14;
/// A place on the disk: one envelope and then zeros.
pub const PLACE_LEN: usize = 64 * SECTOR;
pub const RECORD_LEN: usize = 64;
const _: () = assert!(HEADER_LEN + MAX_KEYS * SIGNER_ENTRY_LEN + HYBRID_SIGNATURE_LEN <= PLACE_LEN);

/// Which policy is newer: a higher root number first, then a higher version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rank {
    pub root_number: u64,
    pub version: u64,
}

/// The policy in force, as the UEFI variable and the TPM remember it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub rank: Rank,
    pub digest: [u8; 32],
}

impl Record {
    pub fn encode(&self) -> [u8; RECORD_LEN] {
        let mut out = [0; RECORD_LEN];
        out[..8].copy_from_slice(&RECORD_MAGIC);
        out[8..16].copy_from_slice(&self.rank.root_number.to_le_bytes());
        out[16..24].copy_from_slice(&self.rank.version.to_le_bytes());
        out[24..56].copy_from_slice(&self.digest);
        out
    }

    /// `None` for anything that is not exactly one record.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != RECORD_LEN || bytes[..8] != RECORD_MAGIC || bytes[56..] != [0; 8] {
            return None;
        }
        let record = Self {
            rank: Rank {
                root_number: u64_at(bytes, 8),
                version: u64_at(bytes, 16),
            },
            digest: bytes[24..56].try_into().unwrap(),
        };
        (record.rank.root_number != 0 && record.rank.version != 0 && record.digest != [0; 32])
            .then_some(record)
    }
}

/// Exists only after every check of [`verify`], and keeps the bytes borrowed.
#[derive(Clone, Copy, Debug)]
pub struct Policy<'a> {
    body: &'a [u8],
    digest: [u8; 32],
}

/// The policy in `place`, signed by both keys of `root`, which has number `root_number`.
/// The caller still refuses one below the lowest policy version of its loader (item 4).
pub fn verify<'a>(
    place: &'a [u8; PLACE_LEN],
    root: &TrustAnchors,
    root_number: u64,
) -> Result<Policy<'a>, PolicyReject> {
    let count = u16::from_le_bytes([place[10], place[11]]) as usize;
    if place[..8] != MAGIC
        || u16::from_le_bytes([place[8], place[9]]) != FORMAT
        || !(1..=MAX_KEYS).contains(&count)
    {
        return Err(PolicyReject::Format);
    }
    let length = HEADER_LEN + count * SIGNER_ENTRY_LEN;
    let (body, rest) = place.split_at(length);
    let (signatures, zeros) = rest.split_at(HYBRID_SIGNATURE_LEN);
    if u32::from_le_bytes(place[12..16].try_into().unwrap()) as usize != length
        || u64_at(body, 40) == 0
        || u64_at(body, 48) == 0
        || body[RESERVED..HEADER_LEN].iter().any(|byte| *byte != 0)
        || zeros.iter().any(|byte| *byte != 0)
    {
        return Err(PolicyReject::Format);
    }
    if body[16..32] != TARGET {
        return Err(PolicyReject::Target);
    }
    if root_number == 0 || u64_at(body, 32) != root_number || body[56..88] != root_identifier(root)
    {
        return Err(PolicyReject::Root);
    }
    let table = Table(&body[HEADER_LEN..]);
    table.check(root)?;
    if overlap(&table) {
        return Err(PolicyReject::SignerTable);
    }
    verify_hybrid(body, signatures, root)?;
    Ok(Policy {
        body,
        digest: sha256(body),
    })
}

/// Whether one version belongs to two keys that are not revoked.
fn overlap(table: &Table<'_>) -> bool {
    let range = |index| {
        let signer = table.signer(index).filter(|signer| !signer.revoked)?;
        Some((signer.first_version, signer.last_version))
    };
    (1..table.count()).any(|index| {
        range(index).is_some_and(|(first, last)| {
            (0..index)
                .filter_map(range)
                .any(|(other_first, other_last)| first <= other_last && other_first <= last)
        })
    })
}

impl Policy<'_> {
    pub fn record(&self) -> Record {
        Record {
            rank: Rank {
                root_number: u64_at(self.body, 32),
                version: u64_at(self.body, 40),
            },
            digest: self.digest,
        }
    }

    pub fn minimum_image_version(&self) -> u64 {
        u64_at(self.body, 48)
    }

    /// One key of the table, also a revoked one. This allows no image by itself.
    pub fn signer(&self, index: usize) -> Option<Signer> {
        self.table().signer(index)
    }

    fn table(&self) -> Table<'_> {
        Table(&self.body[HEADER_LEN..])
    }

    /// The manifest of an image for the signed role `target`, when this policy lets it start.
    /// `floor` is the highest of the UEFI floor and the minimum compiled into the loader.
    /// The caller still compares the image with the digest in the manifest. For a loader this is
    /// half of the check: its own key signs it too (ADR-LOADER-REPLACEMENT-20261231).
    pub fn verify_role(
        &self,
        bytes: &[u8; MANIFEST_LEN],
        target: u32,
        floor: u64,
    ) -> Result<Manifest, Reject> {
        let named = Manifest::decode_role(bytes, target)?;
        let signer = self
            .table()
            .named(&named.ed25519_key_id, &named.mldsa_key_id)?;
        if signer.revoked {
            return Err(Reject::KeyRevoked);
        }
        // Authenticate the version before it decides anything.
        let manifest = crate::verify_role(bytes, &signer.anchors, target)?;
        signer.covers(manifest.version)?;
        if manifest.version < floor.max(self.minimum_image_version()) {
            return Err(Reject::Downgrade);
        }
        Ok(manifest)
    }

    /// Whether `next` may follow this policy (item 5, step 1). The caller also knows that the TPM
    /// is proven, or absent or faulty: with a replaced or unproven one no policy is accepted.
    /// Its direct predecessor is not asked for: a computer that missed policies takes the newest.
    /// Both have the same root; a new root comes with the replacement of the loader (#2418).
    pub fn may_become(&self, next: &Policy<'_>) -> Result<(), PolicyReject> {
        if self.body[32..40] != next.body[32..40] || self.body[56..88] != next.body[56..88] {
            return Err(PolicyReject::Root);
        }
        if next.record().rank <= self.record().rank
            || next.minimum_image_version() < self.minimum_image_version()
        {
            return Err(PolicyReject::Successor);
        }
        if !self.table().revocations_kept(&next.table()) {
            return Err(PolicyReject::Revocation);
        }
        Ok(())
    }
}

/// What the loader knows of the TPM, and with a proven one the record that it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TpmRecord {
    /// Verified and registered. `None`: the index is gone or holds no record.
    Proven(Option<Record>),
    /// Absent, faulty, replaced or not proven. Its record says nothing. For a start these are
    /// the same; for a new policy they are not, see [`Policy::may_become`].
    Unproven,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repair {
    Nothing,
    Variable,
    /// Only under the checks of ADR-LOADER-REPLACEMENT-20261231, item 8.
    Tpm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The policy with this record is in force; the other record may be brought up to it.
    Use(Record, Repair),
    /// Only a recovery image may start, under this policy, and the loader writes nothing.
    RecoveryOnly(Record),
    /// The TPM of this registration lost its record. Nothing is repaired.
    AnchorLost,
    /// No image starts and no record changes. A medium with the right policy can help.
    Nothing,
}

/// The table of item 3. `found` holds the record of each policy that [`verify`] accepted and
/// that is not below the lowest policy version of this loader. A variable that is no record
/// counts as missing. An unfinished registration does not come here: item 7 is about that.
pub fn choose(variable: Option<Record>, tpm: TpmRecord, found: &[Record]) -> Choice {
    let (record, repair) = match (variable, tpm) {
        (_, TpmRecord::Proven(None)) => return Choice::AnchorLost,
        (None, TpmRecord::Unproven) => {
            return newest(found).map_or(Choice::Nothing, Choice::RecoveryOnly)
        }
        (Some(variable), TpmRecord::Unproven) => (variable, Repair::Nothing),
        (None, TpmRecord::Proven(Some(tpm))) => (tpm, Repair::Variable),
        (Some(variable), TpmRecord::Proven(Some(tpm))) => {
            if variable == tpm {
                (tpm, Repair::Nothing)
            } else if variable.rank < tpm.rank {
                (tpm, Repair::Variable)
            } else if variable.rank > tpm.rank {
                (variable, Repair::Tpm)
            } else {
                return Choice::Nothing;
            }
        }
    };
    if found.contains(&record) {
        Choice::Use(record, repair)
    } else {
        Choice::Nothing
    }
}

/// The newest policy, or none when two different ones claim that place. As in [`choose`],
/// `found` has no policy below the lowest policy version of this loader.
pub fn newest(found: &[Record]) -> Option<Record> {
    let newest = *found.iter().max_by_key(|record| record.rank)?;
    found
        .iter()
        .all(|record| record.rank != newest.rank || *record == newest)
        .then_some(newest)
}

/// Host-only: signs public synthetic TEST policies. No production signing tool.
#[cfg(all(
    feature = "test-signing-anchors",
    not(any(target_os = "none", target_os = "uefi"))
))]
pub mod fixtures {
    use super::*;
    use crate::policy::fixtures::{encode_signers, sign_message};
    use crate::SigningKeys;

    /// Fill `place`. `signers` is sorted by its public keys. Nothing is checked, so that a
    /// test can also sign what [`verify`] must refuse.
    pub fn encode(
        rank: Rank,
        minimum_image_version: u64,
        signers: &[Signer],
        root: &SigningKeys,
        place: &mut [u8; PLACE_LEN],
    ) {
        place.fill(0);
        let length = HEADER_LEN + signers.len() * SIGNER_ENTRY_LEN;
        place[..8].copy_from_slice(&MAGIC);
        place[8..10].copy_from_slice(&FORMAT.to_le_bytes());
        place[10..12].copy_from_slice(&(signers.len() as u16).to_le_bytes());
        place[12..16].copy_from_slice(&(length as u32).to_le_bytes());
        place[16..32].copy_from_slice(&TARGET);
        place[32..40].copy_from_slice(&rank.root_number.to_le_bytes());
        place[40..48].copy_from_slice(&rank.version.to_le_bytes());
        place[48..56].copy_from_slice(&minimum_image_version.to_le_bytes());
        place[56..88].copy_from_slice(&root_identifier(&root.anchors()));
        encode_signers(signers, &mut place[HEADER_LEN..length]);
        sign(length, root, place);
    }

    /// Sign the first `length` bytes of `place` as they are.
    pub fn sign(length: usize, root: &SigningKeys, place: &mut [u8; PLACE_LEN]) {
        let (body, rest) = place.split_at_mut(length);
        sign_message(body, root, &mut rest[..HYBRID_SIGNATURE_LEN]).unwrap();
    }
}
