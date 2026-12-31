//! Pinned signing authority, not a manifest-supplied trust store. Validity is
//! measured in release versions, never unauthenticated wall-clock time.
use crate::{
    key_id, Manifest, Reject, TrustAnchors, ED25519_PUBLIC, ED25519_SIGNATURE, MANIFEST_LEN,
    MLDSA65_PUBLIC, MLDSA65_SIGNATURE,
};
use sha2::{Digest, Sha256};

pub const MAX_SIGNERS: usize = 8;
/// One key in a signed policy: both public keys, first and last version, revoked.
pub const SIGNER_ENTRY_LEN: usize = 2008;
pub const HYBRID_SIGNATURE_LEN: usize = ED25519_SIGNATURE + MLDSA65_SIGNATURE;
const PUBLIC_PAIR_LEN: usize = ED25519_PUBLIC + MLDSA65_PUBLIC;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyReject {
    Format,
    Target,
    Root,
    Role,
    SignerTable,
    Successor,
    Revocation,
    Binding,
    Core(Reject),
}

impl From<Reject> for PolicyReject {
    fn from(value: Reject) -> Self {
        Self::Core(value)
    }
}

/// Root identity commits to both complete public keys and the root-role domain.
pub fn root_identifier(root: &TrustAnchors) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"B03ROOT1");
    digest.update(root.ed25519);
    digest.update(root.mldsa65);
    digest.finalize().into()
}

/// The keys of a signed policy, `SIGNER_ENTRY_LEN` bytes each. Product and TEST share it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Table<'a>(pub &'a [u8]);

impl Table<'_> {
    pub fn count(&self) -> usize {
        self.0.len() / SIGNER_ENTRY_LEN
    }

    fn entry(&self, index: usize) -> &[u8] {
        &self.0[SIGNER_ENTRY_LEN * index..][..SIGNER_ENTRY_LEN]
    }

    pub fn signer(&self, index: usize) -> Option<Signer> {
        if index >= self.count() {
            return None;
        }
        let entry = self.entry(index);
        Some(Signer {
            anchors: TrustAnchors {
                ed25519: entry[..ED25519_PUBLIC].try_into().unwrap(),
                mldsa65: entry[ED25519_PUBLIC..PUBLIC_PAIR_LEN].try_into().unwrap(),
            },
            first_version: u64_at(entry, PUBLIC_PAIR_LEN),
            last_version: u64_at(entry, PUBLIC_PAIR_LEN + 8),
            revoked: entry[PUBLIC_PAIR_LEN + 16] == 1,
        })
    }

    /// The signer that both key IDs name, revoked or not.
    pub fn named(&self, ed25519: &[u8; 8], mldsa: &[u8; 8]) -> Result<Signer, Reject> {
        (0..self.count())
            .find(|index| {
                let entry = self.entry(*index);
                key_id(&entry[..ED25519_PUBLIC]) == *ed25519
                    && key_id(&entry[ED25519_PUBLIC..PUBLIC_PAIR_LEN]) == *mldsa
            })
            .and_then(|index| self.signer(index))
            .ok_or(Reject::UnknownKey)
    }

    /// Every key that is revoked here is also in `next`, and still revoked.
    pub fn revocations_kept(&self, next: &Table<'_>) -> bool {
        (0..self.count()).map(|index| self.entry(index)).all(|old| {
            old[PUBLIC_PAIR_LEN + 16] != 1
                || (0..next.count()).map(|index| next.entry(index)).any(|new| {
                    new[..PUBLIC_PAIR_LEN] == old[..PUBLIC_PAIR_LEN]
                        && new[PUBLIC_PAIR_LEN + 16] == 1
                })
        })
    }

    /// One canonical, sorted table without a root key, a doubtful key ID or a half-revoked pair.
    pub fn check(&self, root: &TrustAnchors) -> Result<(), PolicyReject> {
        for index in 0..self.count() {
            let signer = self.entry(index);
            if u64_at(signer, PUBLIC_PAIR_LEN) == 0
                || u64_at(signer, PUBLIC_PAIR_LEN + 8) < u64_at(signer, PUBLIC_PAIR_LEN)
                || signer[PUBLIC_PAIR_LEN + 16] > 1
                || signer[PUBLIC_PAIR_LEN + 17..].iter().any(|byte| *byte != 0)
            {
                return Err(PolicyReject::SignerTable);
            }
            if signer[..ED25519_PUBLIC] == root.ed25519
                || signer[ED25519_PUBLIC..PUBLIC_PAIR_LEN] == root.mldsa65
            {
                return Err(PolicyReject::Role);
            }
            if index > 0 && self.entry(index - 1)[..PUBLIC_PAIR_LEN] >= signer[..PUBLIC_PAIR_LEN] {
                return Err(PolicyReject::SignerTable);
            }
            let ed_id = key_id(&signer[..ED25519_PUBLIC]);
            let pq_id = key_id(&signer[ED25519_PUBLIC..PUBLIC_PAIR_LEN]);
            for previous in 0..index {
                let earlier = self.entry(previous);
                if key_id(&earlier[..ED25519_PUBLIC]) == ed_id
                    && key_id(&earlier[ED25519_PUBLIC..PUBLIC_PAIR_LEN]) == pq_id
                {
                    return Err(PolicyReject::SignerTable);
                }
                if signer[PUBLIC_PAIR_LEN + 16] != earlier[PUBLIC_PAIR_LEN + 16]
                    && (signer[..ED25519_PUBLIC] == earlier[..ED25519_PUBLIC]
                        || signer[ED25519_PUBLIC..PUBLIC_PAIR_LEN]
                            == earlier[ED25519_PUBLIC..PUBLIC_PAIR_LEN])
                {
                    return Err(PolicyReject::Revocation);
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

/// Host-only signing of public synthetic TEST fixtures; no production release tool.
#[cfg(all(
    feature = "test-signing-anchors",
    not(any(target_os = "none", target_os = "uefi"))
))]
pub(crate) mod fixtures {
    use super::*;
    use crate::SigningKeys;
    use ed25519_dalek::Signer as _;

    pub fn encode_signers(signers: &[Signer], table: &mut [u8]) {
        for (signer, encoded) in signers
            .iter()
            .zip(table.as_chunks_mut::<SIGNER_ENTRY_LEN>().0)
        {
            encoded[..ED25519_PUBLIC].copy_from_slice(&signer.anchors.ed25519);
            encoded[ED25519_PUBLIC..PUBLIC_PAIR_LEN].copy_from_slice(&signer.anchors.mldsa65);
            encoded[PUBLIC_PAIR_LEN..PUBLIC_PAIR_LEN + 8]
                .copy_from_slice(&signer.first_version.to_le_bytes());
            encoded[PUBLIC_PAIR_LEN + 8..PUBLIC_PAIR_LEN + 16]
                .copy_from_slice(&signer.last_version.to_le_bytes());
            encoded[PUBLIC_PAIR_LEN + 16] = u8::from(signer.revoked);
        }
    }

    pub fn sign_message(
        message: &[u8],
        keys: &SigningKeys,
        signatures: &mut [u8],
    ) -> Result<(), PolicyReject> {
        signatures[..ED25519_SIGNATURE].copy_from_slice(&keys.ed25519.sign(message).to_bytes());
        let pq = keys
            .mldsa65
            .expanded_key()
            .sign_deterministic(message, b"")
            .map_err(|_| Reject::Signature)?;
        signatures[ED25519_SIGNATURE..].copy_from_slice(&pq.encode());
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signer {
    pub anchors: TrustAnchors,
    pub first_version: u64,
    pub last_version: u64,
    pub revoked: bool,
}

pub struct TrustPolicy<'a> {
    signers: &'a [Signer],
}

impl<'a> TrustPolicy<'a> {
    /// Validate the complete pinned table, including unrelated entries, before
    /// accepting any signer. Duplicate ID pairs are ambiguous and fail closed.
    pub fn new(signers: &'a [Signer]) -> Result<Self, Reject> {
        if signers.is_empty() || signers.len() > MAX_SIGNERS {
            return Err(Reject::KeyPolicy);
        }
        for (index, signer) in signers.iter().enumerate() {
            if signer.first_version == 0 || signer.last_version < signer.first_version {
                return Err(Reject::KeyPolicy);
            }
            for previous in &signers[..index] {
                if previous.anchors.ed25519_key_id() == signer.anchors.ed25519_key_id()
                    && previous.anchors.mldsa_key_id() == signer.anchors.mldsa_key_id()
                {
                    return Err(Reject::KeyPolicy);
                }
            }
        }
        Ok(Self { signers })
    }

    pub fn verify_manifest(&self, bytes: &[u8; MANIFEST_LEN]) -> Result<Manifest, Reject> {
        self.verify_role(bytes, crate::TARGET_KERNEL)
    }

    /// `verify_manifest` for the signed role `target`; same signer lifecycle.
    pub fn verify_role(&self, bytes: &[u8; MANIFEST_LEN], target: u32) -> Result<Manifest, Reject> {
        let manifest = Manifest::decode_role(bytes, target)?;
        let signer = self.signer(&manifest.ed25519_key_id, &manifest.mldsa_key_id)?;
        // Authenticate the release version before using it as a policy input.
        let manifest = crate::verify_role(bytes, &signer.anchors, target)?;
        signer.covers(manifest.version)?;
        Ok(manifest)
    }

    /// The signer both key IDs name, unless it is revoked.
    pub(crate) fn signer(&self, ed25519: &[u8; 8], mldsa: &[u8; 8]) -> Result<&Signer, Reject> {
        let signer = self
            .signers
            .iter()
            .find(|signer| {
                *ed25519 == signer.anchors.ed25519_key_id()
                    && *mldsa == signer.anchors.mldsa_key_id()
            })
            .ok_or(Reject::UnknownKey)?;
        if signer.revoked {
            return Err(Reject::KeyRevoked);
        }
        Ok(signer)
    }
}

impl Signer {
    /// Is the authenticated release version `version` in this key's window?
    pub(crate) fn covers(&self, version: u64) -> Result<(), Reject> {
        if version < self.first_version {
            return Err(Reject::KeyNotYetValid);
        }
        if version > self.last_version {
            return Err(Reject::KeyExpired);
        }
        Ok(())
    }
}
