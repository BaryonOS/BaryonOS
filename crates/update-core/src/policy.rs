//! Pinned signing authority, not a manifest-supplied trust store. Validity is
//! measured in release versions, never unauthenticated wall-clock time.
use crate::{Manifest, Reject, TrustAnchors, MANIFEST_LEN};

pub const MAX_SIGNERS: usize = 8;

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
