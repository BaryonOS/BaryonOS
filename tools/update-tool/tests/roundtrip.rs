//! The tool's keygen/sign/verify/pack round trip, run as a subprocess so the
//! command line itself is under test. Uses a scratch directory, never the
//! repository's TEST keys, except for the explicitly labelled pinned-policy test.
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};
use update_core::{
    Header, HEADER_COPY_SECTOR, HEADER_SECTORS, MANIFEST_LEN, SECTOR, SLOT_A_IMAGE,
    SLOT_A_MANIFEST, STORE_SECTORS,
};

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_update-tool"))
        .args(args)
        .output()
        .expect("spawn update-tool")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nieuw-os-update-tool-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn keygen_seeds_are_private_even_with_permissive_umask() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("private-seeds");
    // Set umask in the child only; changing it in this multithreaded test
    // process would race unrelated tests. Arguments are not shell-expanded.
    let out = Command::new("sh")
        .args(["-c", "umask 000; exec \"$@\"", "keygen-test"])
        .arg(env!("CARGO_BIN_EXE_update-tool"))
        .args([
            "keygen",
            "--dir",
            dir.to_str().unwrap(),
            "--label",
            "TEST-private",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    for algorithm in ["ed25519", "mldsa65"] {
        let metadata = fs::metadata(dir.join(format!("TEST-private-{algorithm}.seed"))).unwrap();
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn keygen_rejects_live_and_dangling_output_symlinks() {
    use std::os::unix::fs::symlink;
    for suffix in [
        "ed25519.seed",
        "mldsa65.seed",
        "ed25519.pub",
        "mldsa65.pub",
        "anchors.json",
    ] {
        for live in [false, true] {
            let dir = scratch("symlink");
            let target = dir.join("target");
            if live {
                fs::write(&target, b"existing sentinel").unwrap();
            }
            let link = dir.join(format!("TEST-link-{suffix}"));
            symlink(&target, &link).unwrap();
            let out = tool(&[
                "keygen",
                "--dir",
                dir.to_str().unwrap(),
                "--label",
                "TEST-link",
            ]);
            assert!(!out.status.success(), "{suffix}, live={live}");
            assert_eq!(fs::read_link(&link).unwrap(), target);
            if live {
                assert_eq!(fs::read(&target).unwrap(), b"existing sentinel");
            } else {
                assert!(!target.exists(), "dangling target was created: {suffix}");
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }
}

#[test]
fn keygen_sign_verify_pack_round_trip() {
    let dir = scratch("roundtrip");
    let keys = dir.join("keys");
    let out = tool(&[
        "keygen",
        "--dir",
        keys.to_str().unwrap(),
        "--label",
        "TEST-scratch",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Refuses to overwrite an existing label.
    let again = tool(&[
        "keygen",
        "--dir",
        keys.to_str().unwrap(),
        "--label",
        "TEST-scratch",
    ]);
    assert!(!again.status.success());
    assert_eq!(
        fs::read(keys.join("TEST-scratch-ed25519.pub"))
            .unwrap()
            .len(),
        32
    );
    assert_eq!(
        fs::read(keys.join("TEST-scratch-mldsa65.pub"))
            .unwrap()
            .len(),
        1952
    );

    let image = dir.join("image.bin");
    fs::write(
        &image,
        (0..5000u32).map(|i| (i % 253) as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    let manifest = dir.join("manifest.bin");
    let common = ["--keys", keys.to_str().unwrap(), "--label", "TEST-scratch"];
    let out = tool(&[
        "sign",
        common[0],
        common[1],
        common[2],
        common[3],
        "--image",
        image.to_str().unwrap(),
        "--version",
        "7",
        "--min-version",
        "3",
        "--out",
        manifest.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read(&manifest).unwrap().len(), MANIFEST_LEN);
    let out = tool(&[
        "verify",
        common[0],
        common[1],
        common[2],
        common[3],
        "--manifest",
        manifest.to_str().unwrap(),
        "--image",
        image.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout)
        .contains("OK version=7 min_version=3 image_length=5000"));
    let out = tool(&["verify-pinned", "--manifest", manifest.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("REJECTED:UNKNOWN_KEY"));

    // A recovery manifest verifies only under the recovery role.
    let recovery = dir.join("recovery.bin");
    let mut sign = vec!["sign"];
    sign.extend(common);
    sign.extend(["--image", image.to_str().unwrap(), "--version", "7"]);
    sign.extend(["--role", "recovery", "--out", recovery.to_str().unwrap()]);
    assert!(tool(&sign).status.success());
    for (role, accepted) in [("recovery", true), ("release", false)] {
        let mut verify = vec!["verify"];
        verify.extend(common);
        verify.extend(["--manifest", recovery.to_str().unwrap(), "--role", role]);
        assert_eq!(tool(&verify).status.success(), accepted, "{role}");
    }

    // One flipped byte in the ML-DSA signature region is a SIGNATURE rejection;
    // one flipped image byte is a DIGEST rejection; a foreign key is UNKNOWN_KEY.
    let mut tampered = fs::read(&manifest).unwrap();
    tampered[200] ^= 1;
    let bad = dir.join("tampered.bin");
    fs::write(&bad, &tampered).unwrap();
    let out = tool(&[
        "verify",
        common[0],
        common[1],
        common[2],
        common[3],
        "--manifest",
        bad.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("REJECTED:SIGNATURE"));
    let mut wrong_image = fs::read(&image).unwrap();
    wrong_image[10] ^= 0x80;
    let wrong = dir.join("wrong.bin");
    fs::write(&wrong, &wrong_image).unwrap();
    let out = tool(&[
        "verify",
        common[0],
        common[1],
        common[2],
        common[3],
        "--manifest",
        manifest.to_str().unwrap(),
        "--image",
        wrong.to_str().unwrap(),
    ]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("REJECTED:DIGEST"));
    let other = dir.join("other");
    assert!(tool(&[
        "keygen",
        "--dir",
        other.to_str().unwrap(),
        "--label",
        "TEST-other"
    ])
    .status
    .success());
    let out = tool(&[
        "verify",
        "--keys",
        other.to_str().unwrap(),
        "--label",
        "TEST-other",
        "--manifest",
        manifest.to_str().unwrap(),
    ]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("REJECTED:UNKNOWN_KEY"));

    // Pack places header, manifest and image at the fixed table positions.
    let store = dir.join("store.img");
    let out = tool(&[
        "pack",
        "--out",
        store.to_str().unwrap(),
        "--active",
        "A",
        "--generation",
        "4",
        "--slot-a-manifest",
        manifest.to_str().unwrap(),
        "--slot-a-image",
        image.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = fs::read(&store).unwrap();
    assert_eq!(bytes.len(), STORE_SECTORS as usize * SECTOR);
    assert_eq!(
        bytes[..HEADER_SECTORS as usize * SECTOR],
        bytes[HEADER_COPY_SECTOR as usize * SECTOR..]
    );
    let header = Header::decode(bytes[..SECTOR].try_into().unwrap()).unwrap();
    assert_eq!(
        header,
        Header {
            active: 0,
            generation: 4
        }
    );
    let at = SLOT_A_MANIFEST as usize * SECTOR;
    assert_eq!(
        &bytes[at..at + MANIFEST_LEN],
        fs::read(&manifest).unwrap().as_slice()
    );
    let at = SLOT_A_IMAGE as usize * SECTOR;
    assert_eq!(&bytes[at..at + 5000], fs::read(&image).unwrap().as_slice());
    let out = tool(&["header", "--active", "B", "--generation", "9"]);
    let expected: String = Header {
        active: 1,
        generation: 9,
    }
    .encode()
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
    // A wrong-sized image for the manifest is refused by pack.
    let out = tool(&[
        "pack",
        "--out",
        store.to_str().unwrap(),
        "--active",
        "B",
        "--slot-b-manifest",
        manifest.to_str().unwrap(),
        "--slot-b-image",
        wrong.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pinned_policy_cli_distinguishes_valid_signatures_from_authority() {
    let dir = scratch("pinned-policy");
    let keys = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../update-keys");
    let image = dir.join("image.bin");
    let manifest = dir.join("manifest.bin");
    fs::write(&image, b"synthetic pinned-policy fixture").unwrap();
    for (label, version, rejection) in [
        ("TEST", "1", None),
        ("TEST-next", "2", None),
        ("TEST-next", "1", Some("KEY_NOT_YET_VALID")),
        ("TEST-revoked", "2", Some("KEY_REVOKED")),
        ("TEST-expired", "1", None),
        ("TEST-expired", "2", Some("KEY_EXPIRED")),
    ] {
        let out = tool(&[
            "sign",
            "--keys",
            keys.to_str().unwrap(),
            "--label",
            label,
            "--image",
            image.to_str().unwrap(),
            "--version",
            version,
            "--out",
            manifest.to_str().unwrap(),
        ]);
        assert!(out.status.success(), "{out:?}");
        let raw = tool(&[
            "verify",
            "--keys",
            keys.to_str().unwrap(),
            "--label",
            label,
            "--manifest",
            manifest.to_str().unwrap(),
            "--image",
            image.to_str().unwrap(),
        ]);
        assert!(raw.status.success(), "{raw:?}");
        let pinned = tool(&[
            "verify-pinned",
            "--manifest",
            manifest.to_str().unwrap(),
            "--image",
            image.to_str().unwrap(),
        ]);
        if let Some(reason) = rejection {
            assert!(!pinned.status.success());
            assert!(String::from_utf8_lossy(&pinned.stderr).contains(&format!("REJECTED:{reason}")));
        } else {
            assert!(pinned.status.success(), "{pinned:?}");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn policy_test_envelope_carries_the_revocation_under_the_test_root() {
    use update_core::{policy_envelope::verify_policy, test_policy};
    let dir = scratch("policy");
    let keys = concat!(env!("CARGO_MANIFEST_DIR"), "/../update-keys");
    let out = dir.join("policy-v2.bin");
    let run = tool(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST:revoked,TEST-next",
        "--version",
        "2",
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let bytes = fs::read(&out).unwrap();
    let policy = verify_policy(&bytes, &test_policy::POLICY_ROOT).unwrap();
    assert_eq!(policy.version(), 2);
    let old = test_policy::SIGNERS[0].anchors;
    let next = test_policy::SIGNERS[1].anchors;
    let old_entry = policy
        .signer_for(&old.ed25519_key_id(), &old.mldsa_key_id())
        .unwrap();
    assert!(old_entry.revoked);
    let next_entry = policy
        .signer_for(&next.ed25519_key_id(), &next.mldsa_key_id())
        .unwrap();
    assert!(!next_entry.revoked);
    // A label without seeds is refused, not silently skipped.
    let missing = tool(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST,NO-SUCH-LABEL",
        "--version",
        "1",
        "--out",
        dir.join("x.bin").to_str().unwrap(),
    ]);
    assert!(!missing.status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn policy_lineage_and_bindings_round_trip_under_the_test_root() {
    use update_core::policy_envelope::{validate_successor, verify_policy, PolicyReject};
    use update_core::{test_policy, Reject};
    let dir = scratch("lineage");
    let keys = concat!(env!("CARGO_MANIFEST_DIR"), "/../update-keys");
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let ok = |args: &[&str]| {
        let run = tool(args);
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
    };
    ok(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST",
        "--version",
        "1",
        "--out",
        &path("v1.bin"),
    ]);
    ok(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST:revoked,TEST-next",
        "--version",
        "2",
        "--predecessor",
        &path("v1.bin"),
        "--out",
        &path("v2.bin"),
    ]);
    let image = vec![0x5a; 4096];
    fs::write(dir.join("k.elf"), &image).unwrap();
    ok(&[
        "sign",
        "--keys",
        keys,
        "--label",
        "TEST-next",
        "--image",
        &path("k.elf"),
        "--version",
        "1",
        "--out",
        &path("m.bin"),
    ]);
    ok(&[
        "binding-test",
        "--keys",
        keys,
        "--label",
        "TEST-next",
        "--policy",
        &path("v2.bin"),
        "--manifest",
        &path("m.bin"),
        "--out",
        &path("bind-v2.bin"),
    ]);
    ok(&[
        "binding-test",
        "--keys",
        keys,
        "--label",
        "TEST-next",
        "--policy",
        &path("v1.bin"),
        "--manifest",
        &path("m.bin"),
        "--out",
        &path("bind-v1.bin"),
    ]);
    let (v1, v2) = (
        fs::read(dir.join("v1.bin")).unwrap(),
        fs::read(dir.join("v2.bin")).unwrap(),
    );
    let v1 = verify_policy(&v1, &test_policy::POLICY_ROOT).unwrap();
    let v2 = verify_policy(&v2, &test_policy::POLICY_ROOT).unwrap();
    // The tool's v1 is exactly the pinned bootstrap policy of the B04 loader.
    assert_eq!(v1.digest(), test_policy::BOOTSTRAP_POLICY_DIGEST);
    assert_eq!(v2.predecessor_digest(), v1.digest());
    validate_successor(&v1, &v2).unwrap();
    let manifest: [u8; MANIFEST_LEN] = fs::read(dir.join("m.bin")).unwrap().try_into().unwrap();
    let bound = fs::read(dir.join("bind-v2.bin")).unwrap();
    assert_eq!(
        v2.verify_bound_image(&bound, &manifest, &image, 1)
            .unwrap()
            .version,
        1
    );
    // A binding to the predecessor policy does not bind the image to v2.
    let stale = fs::read(dir.join("bind-v1.bin")).unwrap();
    assert_eq!(
        v2.verify_bound_image(&stale, &manifest, &image, 1),
        Err(PolicyReject::Binding)
    );
    // Under v1 the TEST-next pair is unknown, even with its own binding.
    assert_eq!(
        v1.verify_bound_image(&stale, &manifest, &image, 1),
        Err(PolicyReject::Core(Reject::UnknownKey))
    );
    // A root-signed v3 that names v2 but lists v2's revoked TEST pair as
    // active again is a broken lineage: tombstones are permanent.
    ok(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST,TEST-next",
        "--version",
        "3",
        "--predecessor",
        &path("v2.bin"),
        "--out",
        &path("v3.bin"),
    ]);
    let v3 = fs::read(dir.join("v3.bin")).unwrap();
    let v3 = verify_policy(&v3, &test_policy::POLICY_ROOT).unwrap();
    assert_eq!(v3.predecessor_digest(), v2.digest());
    assert_eq!(validate_successor(&v2, &v3), Err(PolicyReject::Revocation));
    // A predecessor that is not an authenticated policy is refused.
    let bad = tool(&[
        "policy-test",
        "--keys",
        keys,
        "--signers",
        "TEST",
        "--version",
        "2",
        "--predecessor",
        &path("m.bin"),
        "--out",
        &path("x.bin"),
    ]);
    assert!(!bad.status.success());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn enroll_writes_a_record_the_signer_table_accepts() {
    use update_core::{policy::TrustPolicy, test_policy};
    let out = scratch("enroll").join("ENROLL");
    let out = out.to_str().unwrap();
    let keys = concat!(env!("CARGO_MANIFEST_DIR"), "/../update-keys");
    let name = format!("000b{}", "5a".repeat(32));
    let run = |name: &str, serial: &str| {
        let numbers = ["--serial", serial, "--min-floor", "2", "--out", out];
        let who = ["enroll", "--keys", keys, "--label", "TEST"];
        tool(&[&who[..], &["--ek-name", name], &numbers].concat())
    };
    for (name, serial) in [
        (&name[2..], "1"),                    // too short
        (&name.replace("000b", "000c"), "1"), // not SHA-256
        (&name.replace("5a", "+a"), "1"),
        (&name, "0"),
        (&name, "4294967296"),
    ] {
        assert!(!run(name, serial).status.success(), "{name} {serial}");
        assert!(!PathBuf::from(out).exists());
    }
    assert!(run(&name, "1").status.success());
    let policy = TrustPolicy::new(&test_policy::SIGNERS).unwrap();
    let record = policy.verify_enrollment(&fs::read(out).unwrap()).unwrap();
    assert_eq!((record.serial, record.min_floor), (1, 2));
    assert_eq!(record.ek_name[..3], [0x00, 0x0b, 0x5a]);
}
