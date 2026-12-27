//! Public QEMU fixture anchors. These are never a release trust policy.
use crate::{policy::Signer, policy::TrustPolicy, Manifest, Reject, TrustAnchors, MANIFEST_LEN};

pub const SIGNERS: [Signer; 4] = [
    Signer {
        anchors: TrustAnchors {
            ed25519: *include_bytes!("../../../tools/update-keys/TEST-ed25519.pub"),
            mldsa65: *include_bytes!("../../../tools/update-keys/TEST-mldsa65.pub"),
        },
        first_version: 1,
        last_version: u64::MAX,
        revoked: false,
    },
    Signer {
        anchors: TrustAnchors {
            ed25519: *include_bytes!("../../../tools/update-keys/TEST-next-ed25519.pub"),
            mldsa65: *include_bytes!("../../../tools/update-keys/TEST-next-mldsa65.pub"),
        },
        first_version: 2,
        last_version: u64::MAX,
        revoked: false,
    },
    Signer {
        anchors: TrustAnchors {
            ed25519: *include_bytes!("../../../tools/update-keys/TEST-revoked-ed25519.pub"),
            mldsa65: *include_bytes!("../../../tools/update-keys/TEST-revoked-mldsa65.pub"),
        },
        first_version: 1,
        last_version: u64::MAX,
        revoked: true,
    },
    Signer {
        anchors: TrustAnchors {
            ed25519: *include_bytes!("../../../tools/update-keys/TEST-expired-ed25519.pub"),
            mldsa65: *include_bytes!("../../../tools/update-keys/TEST-expired-mldsa65.pub"),
        },
        first_version: 1,
        last_version: 1,
        revoked: false,
    },
];

pub fn verify_manifest(bytes: &[u8; MANIFEST_LEN]) -> Result<Manifest, Reject> {
    TrustPolicy::new(&SIGNERS)?.verify_manifest(bytes)
}

/// The same TEST signers for an `ENROLL` record.
pub fn verify_enrollment(file: &[u8]) -> Result<crate::enroll::Enrollment, Reject> {
    TrustPolicy::new(&SIGNERS)?.verify_enrollment(file)
}

/// The same TEST signers for a manifest of the recovery role.
pub fn verify_recovery(bytes: &[u8; MANIFEST_LEN]) -> Result<Manifest, Reject> {
    TrustPolicy::new(&SIGNERS)?.verify_role(bytes, crate::TARGET_RECOVERY)
}

/// The same TEST signers for a manifest of the installer role.
pub fn verify_installer(bytes: &[u8; MANIFEST_LEN]) -> Result<Manifest, Reject> {
    TrustPolicy::new(&SIGNERS)?.verify_role(bytes, crate::TARGET_INSTALLER)
}

/// The same TEST signers for a digest of the installation copy.
pub fn verify_medium(bytes: &[u8; MANIFEST_LEN]) -> Result<Manifest, Reject> {
    TrustPolicy::new(&SIGNERS)?.verify_role(bytes, crate::TARGET_MEDIUM)
}

/// B04 TEST root for signed policy envelopes: the public synthetic root of the
/// policy fixtures (`examples/policy_probe_fixtures.rs`). Never a release root.
#[cfg(feature = "experimental-policy-test")]
pub const POLICY_ROOT: TrustAnchors = TrustAnchors {
    ed25519: *include_bytes!("policy_envelope/probe-fixtures/root-ed25519.bin"),
    mldsa65: *include_bytes!("policy_envelope/probe-fixtures/root-mldsa65.bin"),
};

/// B04 TEST: body digest of the one pinned initial policy (version 1, zero
/// predecessor, minimum image 1, signer table {TEST [1, MAX]}). With no stored
/// policy anchor the loader accepts only this policy; a zero predecessor alone
/// grants no enrolment right.
#[cfg(feature = "experimental-policy-test")]
pub const BOOTSTRAP_POLICY_DIGEST: [u8; 32] = [
    0x0f, 0xcc, 0xa5, 0x6c, 0x00, 0x0c, 0x88, 0x7f, 0x53, 0x18, 0xb7, 0xfb, 0x49, 0x19, 0xfe, 0xc4,
    0xd7, 0xcb, 0xbc, 0x7d, 0x72, 0xa9, 0xfa, 0x5e, 0xb3, 0xde, 0xd0, 0xa2, 0x31, 0x4e, 0x77, 0xd3,
];

#[cfg(all(test, feature = "experimental-policy-test"))]
mod tests {
    #[test]
    fn policy_root_is_the_fixture_root() {
        assert_eq!(
            crate::policy_envelope::fixtures::test_root().anchors(),
            super::POLICY_ROOT
        );
    }

    #[test]
    fn bootstrap_digest_is_the_pinned_v1_fixture() {
        use crate::policy_envelope::{fixtures, verify_policy, MAX_POLICY_ENVELOPE_LEN};
        let root = fixtures::test_root();
        let mut bytes = [0u8; MAX_POLICY_ENVELOPE_LEN];
        let length =
            fixtures::encode_policy(1, 1, &[0; 32], &super::SIGNERS[..1], &root, &mut bytes)
                .unwrap();
        let policy = verify_policy(&bytes[..length], &super::POLICY_ROOT).unwrap();
        assert_eq!(policy.predecessor_digest(), [0; 32]);
        assert_eq!(policy.digest(), super::BOOTSTRAP_POLICY_DIGEST);
    }

    /// The loader trusts exactly `POLICY_ROOT`: an envelope signed by the fixture
    /// root verifies against it, and the same table under another root does not.
    #[test]
    fn policy_root_accepts_only_fixture_root_envelopes() {
        use crate::policy_envelope::{fixtures, verify_policy, MAX_POLICY_ENVELOPE_LEN};
        let signers = [super::SIGNERS[0]];
        let mut bytes = [0u8; MAX_POLICY_ENVELOPE_LEN];
        let length =
            fixtures::encode_policy(3, 1, &[0; 32], &signers, &fixtures::test_root(), &mut bytes)
                .unwrap();
        let policy = verify_policy(&bytes[..length], &super::POLICY_ROOT).unwrap();
        assert_eq!((policy.version(), policy.signer_count()), (3, 1));
        let other = crate::SigningKeys::from_seeds(&[0x11; 32], &[0x12; 32]);
        let length = fixtures::encode_policy(3, 1, &[0; 32], &signers, &other, &mut bytes).unwrap();
        assert!(verify_policy(&bytes[..length], &super::POLICY_ROOT).is_err());
    }
}
