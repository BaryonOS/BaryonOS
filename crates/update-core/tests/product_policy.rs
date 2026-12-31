use update_core::policy::{PolicyReject, Signer, SIGNER_ENTRY_LEN};
use update_core::product_policy::{
    choose, fixtures, newest, verify, Choice, Policy, Rank, Record, Repair, TpmRecord, HEADER_LEN,
    MAX_KEYS, PLACE_LEN, RECORD_LEN,
};
use update_core::{
    manifest_for, sha256, Reject, SigningKeys, TARGET_INSTALLER, TARGET_KERNEL, TARGET_RECOVERY,
};

type Place = Box<[u8; PLACE_LEN]>;

fn root() -> SigningKeys {
    SigningKeys::from_seeds(&[0x51; 32], &[0x52; 32])
}

fn release(seed: u8) -> SigningKeys {
    SigningKeys::from_seeds(&[seed; 32], &[seed + 1; 32])
}

fn signer(seed: u8, first_version: u64, last_version: u64, revoked: bool) -> Signer {
    Signer {
        anchors: release(seed).anchors(),
        first_version,
        last_version,
        revoked,
    }
}

fn place(version: u64, minimum: u64, signers: &[Signer]) -> Place {
    let mut signers = signers.to_vec();
    signers.sort_by_key(|signer| signer.anchors.ed25519);
    let mut place = Box::new([0; PLACE_LEN]);
    let rank = Rank {
        root_number: 1,
        version,
    };
    fixtures::encode(rank, minimum, &signers, &root(), &mut place);
    place
}

fn check(place: &Place) -> Result<Policy<'_>, PolicyReject> {
    verify(place, &root().anchors(), 1)
}

/// The key for 100 to 199 comes first: the table is sorted by public key.
fn usual() -> Place {
    place(
        7,
        3,
        &[signer(0x11, 1, 99, false), signer(0x21, 100, 199, false)],
    )
}

/// The bytes that a disk keeps for good, written out instead of taken from the constants.
#[test]
fn the_bytes_of_the_policy_and_the_record_are_fixed() {
    assert_eq!((HEADER_LEN, PLACE_LEN, RECORD_LEN), (256, 32_768, 64));
    let place = usual();
    let policy = check(&place).unwrap();
    assert_eq!(place[..16], *b"BOSPOL01\x01\0\x02\0\xb0\x10\0\0");
    assert_eq!(place[16..32], *b"BARYON-X86_64-01");
    for (at, value) in [
        (32, 1u64),
        (40, 7),
        (48, 3),
        (256 + 1984, 100),
        (256 + 1992, 199),
    ] {
        assert_eq!(place[at..at + 8], value.to_le_bytes(), "{at}");
    }
    let record = policy.record();
    // Over the body only: not the signatures and not the zeros of the place.
    assert_eq!(record.digest, sha256(&place[..256 + 2 * 2008]));
    let bytes = record.encode();
    assert_eq!(bytes[..8], *b"BOSPLR01");
    assert_eq!(
        bytes[8..24],
        [1, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]
    );
    assert_eq!(bytes[24..56], record.digest);
    assert_eq!(bytes[56..], [0; 8]);
    assert_eq!(Record::decode(&bytes), Some(record));
    assert_eq!(policy.minimum_image_version(), 3);
    assert_eq!(policy.signer(1).map(|signer| signer.first_version), Some(1));
    assert_eq!(policy.signer(2), None);
}

#[test]
fn a_record_with_any_wrong_field_is_no_record() {
    let bytes = check(&usual()).unwrap().record().encode();
    assert_eq!(Record::decode(&bytes[..63]), None);
    assert_eq!(Record::decode(&[0; RECORD_LEN]), None);
    for at in (0..8).chain(56..64) {
        let mut wrong = bytes;
        wrong[at] ^= 1;
        assert_eq!(Record::decode(&wrong), None, "{at}");
    }
    for field in [8..16, 16..24, 24..56] {
        let mut wrong = bytes;
        wrong[field.clone()].fill(0);
        assert_eq!(Record::decode(&wrong), None, "{field:?}");
    }
}

/// Every refusal also with a good signature over the wrong field: the signature alone is not
/// what stops it.
#[test]
fn a_signed_policy_with_a_wrong_field_is_refused() {
    use PolicyReject::{Format, Role, Root, SignerTable, Target};
    let first = HEADER_LEN + 1984;
    let mut cases = vec![
        (0, 1, Format),
        (8, 3, Format),
        (12, 1, Format),
        (15, 1, Format),
        (16, 1, Target),
        (31, 1, Target),
        (32, 3, Root),
        (32, 1, Root),
        (40, 7, Format),
        (48, 3, Format),
        (56, 1, Root),
        (87, 1, Root),
        (first, 100, SignerTable),
        (first + 16, 2, SignerTable),
        (first + 17, 1, SignerTable),
        (first + 23, 1, SignerTable),
    ];
    cases.extend((88..256).map(|at| (at, 1, Format)));
    let good = usual();
    for (at, change, reason) in cases {
        let mut wrong = good.clone();
        wrong[at] ^= change;
        fixtures::sign(HEADER_LEN + 2 * SIGNER_ENTRY_LEN, &root(), &mut wrong);
        assert_eq!(check(&wrong).err(), Some(reason), "byte {at}");
    }
    // A root key never signs an image as well.
    let own = Signer {
        anchors: root().anchors(),
        ..signer(0x11, 1, 9, false)
    };
    assert_eq!(check(&place(7, 3, &[own])).err(), Some(Role));
}

#[test]
fn the_number_of_keys_the_filling_and_both_signatures_count() {
    let good = usual();
    for count in [0u16, 1, 3, 15, u16::MAX] {
        let mut wrong = good.clone();
        wrong[10..12].copy_from_slice(&count.to_le_bytes());
        assert_eq!(check(&wrong).err(), Some(PolicyReject::Format), "{count}");
    }
    let end = HEADER_LEN + 2 * SIGNER_ENTRY_LEN;
    for (at, reason) in [
        (end, Reject::Signature.into()),
        (end + 64, Reject::Signature.into()),
        (end + 64 + 3309 - 1, Reject::Signature.into()),
        (end + 64 + 3309, PolicyReject::Format),
        (PLACE_LEN - 1, PolicyReject::Format),
    ] {
        let mut wrong = good.clone();
        wrong[at] ^= 1;
        assert_eq!(check(&wrong).err(), Some(reason), "byte {at}");
    }
    assert_eq!(
        check(&Box::new([0; PLACE_LEN])).err(),
        Some(PolicyReject::Format)
    );
    let other = SigningKeys::from_seeds(&[0x51; 32], &[0x53; 32]);
    assert_eq!(
        verify(&good, &other.anchors(), 1).err(),
        Some(PolicyReject::Root)
    );
    for number in [0, 2] {
        let refused = verify(&good, &root().anchors(), number).err();
        assert_eq!(refused, Some(PolicyReject::Root), "{number}");
    }
}

#[test]
fn fourteen_keys_fit_and_an_unsorted_table_is_refused() {
    assert_eq!(MAX_KEYS, 14);
    let keys: Vec<_> = (0..14u8)
        .map(|at| signer(0x11 + 2 * at, 1 + u64::from(at), 1 + u64::from(at), at > 5))
        .collect();
    let full = place(7, 3, &keys);
    assert!(check(&full).unwrap().signer(13).is_some());
    let mut sorted = keys;
    sorted.sort_by_key(|signer| signer.anchors.ed25519);
    sorted.swap(0, 1);
    let mut wrong = Box::new([0; PLACE_LEN]);
    let rank = Rank {
        root_number: 1,
        version: 7,
    };
    fixtures::encode(rank, 3, &sorted, &root(), &mut wrong);
    assert_eq!(check(&wrong).err(), Some(PolicyReject::SignerTable));
}

#[test]
fn two_valid_keys_never_share_a_version() {
    for (first, last, revoked, good) in [
        (100, 199, false, true),
        (99, 199, false, false),
        (1, 1, false, false),
        (20, 30, false, false),
        (1, 999, false, false),
        (99, 199, true, true),
        (1, 999, true, true),
    ] {
        // Both orders in the table: the seed decides the place.
        for (one, two) in [(0x11, 0x21), (0x21, 0x11)] {
            let place = place(
                7,
                3,
                &[
                    signer(one, 1, 99, false),
                    signer(two, first, last, revoked),
                    signer(0x31, 200, 299, false),
                ],
            );
            let refused = check(&place).err();
            let wanted = (!good).then_some(PolicyReject::SignerTable);
            assert_eq!(refused, wanted, "{first} {last} {revoked}");
        }
    }
}

#[test]
fn an_image_starts_only_with_an_allowed_key_role_and_version() {
    let place = place(
        7,
        30,
        &[
            signer(0x11, 20, 99, false),
            signer(0x21, 100, 199, false),
            signer(0x31, 1, 999, true),
        ],
    );
    let policy = check(&place).unwrap();
    let start = |seed, version, role, asked, floor| {
        let keys = release(seed);
        let mut manifest = manifest_for(b"image", version, 0, &keys.anchors()).unwrap();
        manifest.target = role;
        let bytes = keys.sign(&manifest).unwrap();
        policy.verify_role(&bytes, asked, floor).map(|m| m.version)
    };
    for role in [TARGET_KERNEL, TARGET_RECOVERY, TARGET_INSTALLER] {
        assert_eq!(start(0x11, 30, role, role, 1), Ok(30));
        assert_eq!(start(0x31, 50, role, role, 1), Err(Reject::KeyRevoked));
        assert_eq!(start(0x11, 29, role, role, 1), Err(Reject::Downgrade));
    }
    assert_eq!(start(0x11, 99, TARGET_KERNEL, TARGET_KERNEL, 99), Ok(99));
    assert_eq!(start(0x21, 100, TARGET_KERNEL, TARGET_KERNEL, 99), Ok(100));
    for (seed, version, floor, reason) in [
        (0x11, 40, 41, Reject::Downgrade),
        (0x11, 19, 1, Reject::KeyNotYetValid),
        (0x11, 100, 1, Reject::KeyExpired),
        (0x21, 99, 1, Reject::KeyNotYetValid),
        (0x41, 50, 1, Reject::UnknownKey),
    ] {
        let result = start(seed, version, TARGET_KERNEL, TARGET_KERNEL, floor);
        assert_eq!(result, Err(reason), "{seed:x} {version}");
    }
    assert!(start(0x11, 50, TARGET_RECOVERY, TARGET_KERNEL, 1).is_err());
    let keys = release(0x11);
    let manifest = manifest_for(b"image", 50, 0, &keys.anchors()).unwrap();
    for at in [84, 148] {
        let mut wrong = keys.sign(&manifest).unwrap();
        wrong[at] ^= 1;
        assert_eq!(
            policy.verify_role(&wrong, TARGET_KERNEL, 1),
            Err(Reject::Signature)
        );
    }
}

#[test]
fn a_newer_policy_keeps_the_minimum_and_every_revocation() {
    let old = signer(0x11, 1, 99, false);
    let stolen = signer(0x31, 200, 299, true);
    let current = place(7, 3, &[old, stolen]);
    let current = check(&current).unwrap();
    let follow = |version, minimum, keys: &[Signer]| {
        let next = place(version, minimum, keys);
        let next = check(&next).unwrap();
        current.may_become(&next)
    };
    // Versions 8 to 11 were missed.
    assert_eq!(follow(12, 3, &[old, stolen]), Ok(()));
    let revoked = Signer {
        revoked: true,
        ..old
    };
    assert_eq!(
        follow(8, 4, &[revoked, stolen, signer(0x21, 100, 199, false)]),
        Ok(())
    );
    for (version, minimum, keys, reason) in [
        (7, 3, vec![old, stolen], PolicyReject::Successor),
        (6, 3, vec![old, stolen], PolicyReject::Successor),
        (8, 2, vec![old, stolen], PolicyReject::Successor),
        (8, 3, vec![old], PolicyReject::Revocation),
        (
            8,
            3,
            vec![old, signer(0x31, 200, 299, false)],
            PolicyReject::Revocation,
        ),
    ] {
        assert_eq!(
            follow(version, minimum, &keys),
            Err(reason),
            "{version} {minimum}"
        );
    }
}

fn record(root_number: u64, version: u64, digest: u8) -> Record {
    Record {
        rank: Rank {
            root_number,
            version,
        },
        digest: [digest; 32],
    }
}

/// Another root comes only with another loader, also when that policy is newer and valid.
#[test]
fn a_policy_of_another_root_never_follows() {
    let key = [signer(0x11, 1, 99, false)];
    let current = place(7, 3, &key);
    let current = check(&current).unwrap();
    let other = SigningKeys::from_seeds(&[0x61; 32], &[0x62; 32]);
    for (root_number, root) in [(2, root()), (1, other)] {
        let mut next = Box::new([0; PLACE_LEN]);
        let rank = Rank {
            root_number,
            version: 8,
        };
        fixtures::encode(rank, 3, &key, &root, &mut next);
        let next = verify(&next, &root.anchors(), root_number).unwrap();
        assert_eq!(current.may_become(&next), Err(PolicyReject::Root));
    }
}

#[test]
fn a_signed_policy_without_a_key_or_a_root_number_is_refused() {
    let empty = place(7, 3, &[]);
    assert_eq!(check(&empty).err(), Some(PolicyReject::Format));
    let mut zero = Box::new([0; PLACE_LEN]);
    let rank = Rank {
        root_number: 0,
        version: 7,
    };
    fixtures::encode(rank, 3, &[signer(0x11, 1, 99, false)], &root(), &mut zero);
    let refused = verify(&zero, &root().anchors(), 0).err();
    assert_eq!(refused, Some(PolicyReject::Root));
}

/// Each row of the table of ADR-B03-PRODUCT-POLICY-20261231, item 3.
#[test]
fn the_records_choose_as_the_table_says() {
    use TpmRecord::{Proven, Unproven};
    let (old, new) = (record(1, 4, 4), record(1, 5, 5));
    let (other, root) = (record(1, 5, 9), record(2, 1, 1));
    let both = [old, new];
    let proven = |record| Proven(Some(record));
    for (variable, tpm, found, choice) in [
        // Equal.
        (
            Some(new),
            proven(new),
            &both[..],
            Choice::Use(new, Repair::Nothing),
        ),
        // One higher.
        (
            Some(old),
            proven(new),
            &both,
            Choice::Use(new, Repair::Variable),
        ),
        (Some(new), proven(old), &both, Choice::Use(new, Repair::Tpm)),
        (
            Some(new),
            proven(root),
            &[new, root],
            Choice::Use(root, Repair::Variable),
        ),
        // A record without its policy, also when the older policy is there.
        (Some(new), proven(new), &[old], Choice::Nothing),
        (Some(old), proven(new), &[old], Choice::Nothing),
        (Some(new), proven(old), &[old], Choice::Nothing),
        (Some(new), proven(new), &[other], Choice::Nothing),
        // The variable is missing.
        (None, proven(old), &both, Choice::Use(old, Repair::Variable)),
        (None, proven(new), &[old], Choice::Nothing),
        // The record of a registered TPM is missing.
        (Some(new), Proven(None), &both, Choice::AnchorLost),
        (None, Proven(None), &both, Choice::AnchorLost),
        // The same place in the order, another digest.
        (
            Some(other),
            proven(new),
            &[old, new, other],
            Choice::Nothing,
        ),
        // The TPM says nothing.
        (
            Some(old),
            Unproven,
            &both,
            Choice::Use(old, Repair::Nothing),
        ),
        (Some(new), Unproven, &[old], Choice::Nothing),
        (None, Unproven, &both, Choice::RecoveryOnly(new)),
        (None, Unproven, &[new, root], Choice::RecoveryOnly(root)),
        (None, Unproven, &[], Choice::Nothing),
        (None, Unproven, &[old, new, other], Choice::Nothing),
    ] {
        assert_eq!(
            choose(variable, tpm, found),
            choice,
            "{variable:?} {tpm:?} {found:?}"
        );
    }
    // Two copies of one policy are no conflict, and a conflict below the newest does not count.
    assert_eq!(newest(&[new, old, new]), Some(new));
    assert_eq!(newest(&[new, other, root]), Some(root));
}
