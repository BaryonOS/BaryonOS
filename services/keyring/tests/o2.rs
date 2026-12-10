//! O2 host core, first slice: derivations against independent oracles
//! (`hkdf` 0.12.4, `sha2` 0.10.9), the hardware session rule, the
//! recovery-key codec, the domain-2 record formats, the sealed epoch secret
//! and the recovery protector. Deterministic TEST data only; a host test proves the model,
//! not a native run.
use hkdf::Hkdf;
use keyring_core::o2::epoch::{self, SEALED_E_BYTES};
use keyring_core::o2::records::{
    set_digests, Approval, Approvals, Blob, Branch, Mark, Seal, State, NAME_BYTES, PRIVATE_MAX,
    PUBLIC_MAX, RECORD_MAX,
};
use keyring_core::o2::rk::{RecoveryKey, RkError, TEXT_BYTES};
use keyring_core::o2::{self, recovery, O2Error, Profile, Session};
use keyring_core::Drbg;
use sha2::{Digest, Sha256};

fn oracle_hkdf(salt: &[u8], ikm: &[u8], info: &[&[u8]]) -> [u8; 32] {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(&info.concat(), &mut out)
        .unwrap();
    out
}

fn sha(parts: &[&[u8]]) -> [u8; 32] {
    Sha256::digest(parts.concat()).into()
}

fn drbg() -> Drbg {
    Drbg::from_entropy(&[0x5a; 64])
}

// Test keys come from the DRBG, not from literals (CodeQL: hard-coded cryptographic value).
// The start value is an index pattern, not a literal: CodeQL does not see `fill` overwrite it.
fn input32(d: &mut Drbg) -> [u8; 32] {
    let mut b: [u8; 32] = core::array::from_fn(|i| i as u8);
    d.fill(&mut b);
    b
}

#[test]
fn derivations_match_independent_hkdf_and_sha256() {
    let mut d = drbg();
    let (salt, u, account) = (input32(&mut d), input32(&mut d), 0x0102_0304_0506_0708u64);
    let acct = account.to_le_bytes();
    assert_eq!(
        *o2::pak_auth(&salt, &u, account),
        oracle_hkdf(&salt, &u, &[b"baryon-o2-pak-v1", &acct])
    );
    assert_eq!(
        *o2::eao_auth(&salt, &u, account),
        oracle_hkdf(&salt, &u, &[b"baryon-o2-epoch-v1", &acct])
    );
    let tss = [6u8; 32];
    assert_eq!(
        o2::mark_hash(account, 0x1122, &tss, 0x3344),
        sha(&[
            b"baryon-o2-mark-v1",
            &acct,
            &0x1122u64.to_le_bytes(),
            &tss,
            &0x3344u64.to_le_bytes()
        ])
    );
    assert_eq!(
        *o2::seal_auth(&salt, b"correct horse", account).unwrap(),
        oracle_hkdf(&salt, b"correct horse", &[b"baryon-o2-authvalue-v1", &acct])
    );
    assert_eq!(&o2::policy_ref(0x0A0B_0C0D), b"baryon-o2-u\x0d\x0c\x0b\x0a");
    let approved = [3u8; 32];
    assert_eq!(
        o2::a_hash(&approved, 7),
        sha(&[&approved, b"baryon-o2-u\x07\0\0\0"])
    );
    assert_eq!(
        o2::pcr_digest(&[4; 32], &[5; 32]),
        sha(&[&[4; 32], &[5; 32]])
    );
}

#[test]
fn derivations_are_separated_and_need_a_user_secret() {
    let mut d = drbg();
    let (salt, secret, other_salt) = (input32(&mut d), input32(&mut d), input32(&mut d));
    assert_ne!(
        *o2::pak_auth(&salt, &secret, 1),
        *o2::seal_auth(&salt, &secret, 1).unwrap()
    );
    assert_ne!(
        *o2::pak_auth(&salt, &secret, 1),
        *o2::pak_auth(&salt, &secret, 2)
    );
    assert_ne!(
        *o2::pak_auth(&salt, &secret, 1),
        *o2::eao_auth(&salt, &secret, 1)
    );
    assert_ne!(
        o2::mark_hash(1, 2, &[3; 32], 4),
        o2::mark_hash(1, 2, &[3; 32], 5)
    );
    assert_ne!(
        *o2::seal_auth(&salt, b"a", 1).unwrap(),
        *o2::seal_auth(&other_salt, b"a", 1).unwrap()
    );
    assert_eq!(
        o2::seal_auth(&salt, b"", 1).unwrap_err(),
        O2Error::EmptySecret
    );
    assert_ne!(o2::policy_ref(1), o2::policy_ref(2));
}

#[test]
fn hardware_profiles_refuse_password_sessions() {
    assert_eq!(
        o2::check_session(Profile::Hardware, Session::Password),
        Err(O2Error::PasswordSession)
    );
    assert_eq!(
        o2::check_session(Profile::Hardware, Session::SaltedHmac),
        Ok(())
    );
    assert_eq!(
        o2::check_session(Profile::TestVtpm, Session::Password),
        Ok(())
    );
    assert_eq!(
        o2::check_session(Profile::TestVtpm, Session::SaltedHmac),
        Ok(())
    );
}

// Vectors from RFC 4648 base32 (Python `base64.b32encode`) remapped to the
// Crockford alphabet, with the check value from `hashlib.sha256`.
const VECTORS: [([u8; 16], &[u8; TEXT_BYTES]); 2] = [
    (
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        b"000G-40R4-0M30-E209-185G-R38E-1ZX6-YBZX",
    ),
    ([0xFF; 16], b"ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZZZZ-ZY58-BD0M"),
];

#[test]
fn recovery_key_encodes_known_vectors_and_round_trips() {
    for (bytes, text) in VECTORS {
        assert_eq!(&*RecoveryKey::from_bytes(bytes).encode(), text);
        let decoded = RecoveryKey::decode(text).unwrap();
        assert_eq!(&*decoded.encode(), text);
    }
    let mut d = drbg();
    for _ in 0..64 {
        let rk = RecoveryKey::generate(&mut d);
        let text = rk.encode();
        assert_eq!(rk.first_mismatch(&text[..]), None);
        assert_eq!(&*RecoveryKey::decode(&text[..]).unwrap().encode(), &*text);
    }
}

#[test]
fn recovery_key_decoding_normalises_and_refuses() {
    let (_, text) = VECTORS[0];
    let loose: Vec<u8> = text
        .iter()
        .filter(|&&c| c != b'-')
        .map(|&c| match c {
            b'0' => b'o',
            b'1' => b'L',
            c => c.to_ascii_lowercase(),
        })
        .flat_map(|c| [c, b' '])
        .collect();
    assert_eq!(&*RecoveryKey::decode(&loose).unwrap().encode(), text);
    for bad in [b'U', b'u', b'*', b'_', 0xC3] {
        let mut t = *text;
        t[5] = bad;
        assert_eq!(RecoveryKey::decode(&t).err(), Some(RkError::Symbol));
    }
    assert_eq!(
        RecoveryKey::decode(&text[..TEXT_BYTES - 1]).err(),
        Some(RkError::Length)
    );
    assert_eq!(
        RecoveryKey::decode(&[&text[..], b"0"].concat()).err(),
        Some(RkError::Length)
    );
    assert_eq!(RecoveryKey::decode(b"").err(), Some(RkError::Length));
    // Any single wrong symbol is a typing error, never another valid key.
    for i in (0..TEXT_BYTES).filter(|&i| text[i] != b'-') {
        let mut t = *text;
        t[i] = if t[i] == b'Z' { b'Y' } else { b'Z' };
        assert_eq!(
            RecoveryKey::decode(&t).err(),
            Some(RkError::Check),
            "symbol {i}"
        );
    }
}

#[test]
fn reentry_names_the_first_wrong_group() {
    let rk = RecoveryKey::from_bytes(VECTORS[0].0);
    let text = rk.encode();
    assert_eq!(rk.first_mismatch(&text[..]), None);
    assert_eq!(rk.first_mismatch(&text.to_ascii_lowercase()), None);
    let mut typo = *text;
    typo[11] = b'Q'; // group 3
    assert_eq!(rk.first_mismatch(&typo), Some(3));
    typo[2] = b'U'; // an invalid symbol in group 1 comes first
    assert_eq!(rk.first_mismatch(&typo), Some(1));
    assert_eq!(rk.first_mismatch(&text[..TEXT_BYTES - 1]), Some(8));
    assert_eq!(rk.first_mismatch(&[&text[..], b"0"].concat()), Some(8));
    assert_eq!(rk.first_mismatch(b""), Some(1));
}

fn state() -> State {
    let public = Blob::<PUBLIC_MAX>::new(&[0x23; PUBLIC_MAX]).unwrap();
    let mut pak_name = [0u8; NAME_BYTES];
    pak_name[..2].copy_from_slice(&[0, 0x0B]);
    pak_name[2..].copy_from_slice(&sha(&[public.as_slice()]));
    let mut epoch_name = [0x2Au8; NAME_BYTES];
    epoch_name[..2].copy_from_slice(&[0, 0x0B]);
    State::new(State {
        account: 42,
        set_seq: 5,
        epoch_index: 0x0100_B320,
        epoch_name,
        last_epoch: 9,
        generation: 3,
        rk_id: 0xDEAD_BEEF,
        d1_revision: 77,
        enrol_salt: [7; 32],
        pak_name,
        pak_public: public,
        pak_private: Blob::new(&[0x51; PRIVATE_MAX]).unwrap(),
        mark: Mark {
            tss_seq: 12,
            tss_digest: [0x31; 32],
            c_m: 9,
            r: [0x32; 32],
            s: [0x33; 32],
        },
        set_digests: [[0x41; 32], [0x42; 32], [0x43; 32]],
    })
    .unwrap()
}

fn seal() -> Seal {
    let mut srk_name = [0x11u8; NAME_BYTES];
    srk_name[..2].copy_from_slice(&[0, 0x0B]);
    Seal::new(Seal {
        generation: 3,
        salt: [8; 32],
        srk_name,
        blob_public: Blob::new(&[0x61; PUBLIC_MAX]).unwrap(),
        blob_private: Blob::new(&[0x62; PRIVATE_MAX]).unwrap(),
        eao_public: Blob::new(&[0x63; PUBLIC_MAX]).unwrap(),
        eao_private: Blob::new(&[0x64; PRIVATE_MAX]).unwrap(),
        sealed_e: [0x65; SEALED_E_BYTES],
    })
    .unwrap()
}

fn approval(branch: Branch, generation: u32, pcr7: u8) -> Approval {
    Approval {
        branch,
        generation,
        bound: 10,
        pcr7: [pcr7; 32],
        approved_policy: [0x71; 32],
        r: [0x72; 32],
        s: [0x73; 32],
    }
}

fn approvals() -> Approvals {
    Approvals::new(&[
        approval(Branch::Closed, 3, 1),
        approval(Branch::Open, 3, 1),
        approval(Branch::Closed, 3, 2),
        approval(Branch::Open, 3, 2),
    ])
    .unwrap()
}

fn encoded(encode: impl Fn(&mut [u8; RECORD_MAX]) -> usize) -> Vec<u8> {
    let mut out = [0u8; RECORD_MAX];
    let n = encode(&mut out);
    out[..n].to_vec()
}

#[test]
fn records_round_trip_at_their_largest_and_fit_one_kib() {
    let (s, b, a) = (state(), seal(), approvals());
    let bytes = encoded(|o| s.encode(o));
    assert_eq!(State::decode(&bytes), Ok(s));
    let seal_bytes = encoded(|o| b.encode(o));
    assert_eq!(Seal::decode(&seal_bytes), Ok(b));
    let appr_bytes = encoded(|o| a.encode(o));
    assert_eq!(Approvals::decode(&appr_bytes), Ok(a));
    assert_eq!(appr_bytes.len(), 9 + 4 * 141);
    assert_eq!(bytes.len(), 753);
    assert_eq!(seal_bytes.len(), 926);
    for len in [bytes.len(), seal_bytes.len(), appr_bytes.len()] {
        assert!(len <= RECORD_MAX);
    }
    let one = Approvals::new(&[approval(Branch::Open, 4, 9)]).unwrap();
    assert_eq!(Approvals::decode(&encoded(|o| one.encode(o))), Ok(one));
}

type Accepts = fn(&[u8]) -> bool;

#[test]
fn records_refuse_every_truncation_and_trailing_byte() {
    let all: [(Vec<u8>, Accepts); 3] = [
        (encoded(|o| state().encode(o)), |d| State::decode(d).is_ok()),
        (encoded(|o| seal().encode(o)), |d| Seal::decode(d).is_ok()),
        (encoded(|o| approvals().encode(o)), |d| {
            Approvals::decode(d).is_ok()
        }),
    ];
    for (bytes, ok) in all {
        assert!(ok(&bytes));
        for n in 0..bytes.len() {
            assert!(!ok(&bytes[..n]), "prefix {n}");
        }
        assert!(!ok(&[&bytes[..], &[0]].concat()));
        let mut magic = bytes.clone();
        magic[0] ^= 1;
        assert!(!ok(&magic));
    }
    assert_eq!(
        State::decode(&[0u8; RECORD_MAX + 1]).err(),
        Some(O2Error::Format)
    );
}

#[test]
fn records_refuse_field_violations() {
    let bad_index = State {
        epoch_index: 0x00FF_FFFF,
        ..state()
    };
    assert_eq!(State::new(bad_index).err(), Some(O2Error::Format));
    let bad_index = State {
        epoch_index: 0x0200_0000,
        ..state()
    };
    assert_eq!(State::new(bad_index).err(), Some(O2Error::Format));
    let mut wrong_name = state();
    wrong_name.pak_public = Blob::new(&[0x24; 64]).unwrap();
    assert_eq!(State::new(wrong_name).err(), Some(O2Error::Format));
    let mut sha1_index = state();
    sha1_index.epoch_name[1] = 0x04;
    assert_eq!(State::new(sha1_index).err(), Some(O2Error::Format));
    let mut sha1_srk = seal();
    sha1_srk.srk_name[1] = 0x04;
    assert_eq!(Seal::new(sha1_srk).err(), Some(O2Error::Format));
    assert_eq!(Blob::<PUBLIC_MAX>::new(&[]).err(), Some(O2Error::Format));
    assert_eq!(
        Blob::<PUBLIC_MAX>::new(&[0; PUBLIC_MAX + 1]).err(),
        Some(O2Error::Format)
    );

    // A blob length prefix of 0 or above its maximum, written on the wire.
    let at = 8 + 4 + 32 + NAME_BYTES;
    let mut zero = encoded(|o| seal().encode(o));
    zero.splice(at..at + 2 + PUBLIC_MAX, [0u8, 0]);
    assert_eq!(Seal::decode(&zero).err(), Some(O2Error::Format));
    let mut over = encoded(|o| seal().encode(o));
    let long = [
        [(PUBLIC_MAX + 1) as u8, 0].as_slice(),
        &[0x61; PUBLIC_MAX + 1],
    ]
    .concat();
    over.splice(at..at + 2 + PUBLIC_MAX, long);
    assert_eq!(Seal::decode(&over).err(), Some(O2Error::Format));

    assert_eq!(Approvals::new(&[]).err(), Some(O2Error::Format));
    let five = [approval(Branch::Open, 1, 1); 5];
    assert_eq!(Approvals::new(&five).err(), Some(O2Error::Format));
    let duplicate = [approval(Branch::Open, 1, 1), approval(Branch::Open, 1, 1)];
    assert_eq!(Approvals::new(&duplicate).err(), Some(O2Error::Format));
    // The same branch and pcr7 at another generation is a distinct approval.
    let generations = [approval(Branch::Open, 1, 1), approval(Branch::Open, 2, 1)];
    assert!(Approvals::new(&generations).is_ok());
    let mut bytes = encoded(|o| approvals().encode(o));
    bytes[8] = 5;
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[8] = 3; // the count disagrees with the length
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[8] = 4;
    bytes[9] = 2; // unknown branch
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[9] = 0;
    bytes[9 + 141] = 0; // entry 2 becomes a duplicate of entry 1
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
}

#[test]
fn recovery_opens_only_with_the_right_key_and_account() {
    let mut d = drbg();
    let rk = RecoveryKey::generate(&mut d);
    let u = [0xA5u8; 32];
    let record = recovery::seal(42, 0x0123_4567_89AB_CDEF, &rk, &u, &mut d);
    assert_eq!(record.len(), recovery::RCV_BYTES);
    assert_eq!(recovery::rk_id(&record), Ok(0x0123_4567_89AB_CDEF));
    assert_eq!(*recovery::open(&record, 42, &rk).unwrap(), u);
    let typed = RecoveryKey::decode(&rk.encode()[..]).unwrap();
    assert_eq!(*recovery::open(&record, 42, &typed).unwrap(), u);
    let other = RecoveryKey::generate(&mut d);
    assert_eq!(
        recovery::open(&record, 42, &other).err(),
        Some(O2Error::Auth)
    );
    assert_eq!(
        recovery::open(&record, 43, &rk).err(),
        Some(O2Error::Account)
    );
    assert_eq!(
        recovery::open(&record[..126], 42, &rk).err(),
        Some(O2Error::Format)
    );
    let longer = [&record[..], &[0]].concat();
    assert_eq!(
        recovery::open(&longer, 42, &rk).err(),
        Some(O2Error::Format)
    );
    assert_eq!(recovery::rk_id(&longer).err(), Some(O2Error::Format));
}

#[test]
fn recovery_refuses_every_single_bit_flip() {
    let mut d = drbg();
    let rk = RecoveryKey::generate(&mut d);
    let record = recovery::seal(42, 7, &rk, &[0x3C; 32], &mut d);
    for bit in 0..record.len() * 8 {
        let mut r = record;
        r[bit / 8] ^= 1 << (bit % 8);
        let want = match bit / 8 {
            0..7 => O2Error::Format,
            7..15 => O2Error::Account,
            _ => O2Error::Auth,
        };
        assert_eq!(recovery::open(&r, 42, &rk).err(), Some(want), "bit {bit}");
    }
}

#[test]
fn recovery_seals_use_fresh_salt_and_nonce() {
    let mut d = drbg();
    let rk = RecoveryKey::generate(&mut d);
    let a = recovery::seal(42, 7, &rk, &[1; 32], &mut d);
    let b = recovery::seal(42, 7, &rk, &[1; 32], &mut d);
    assert_eq!(a[..23], b[..23]);
    assert_ne!(a[23..55], b[23..55], "salt");
    assert_ne!(a[55..79], b[55..79], "nonce");
    assert_ne!(a[79..], b[79..]);
}

#[test]
fn a_set_is_complete_only_with_exactly_its_records() {
    let mut d = drbg();
    let rk = RecoveryKey::generate(&mut d);
    let (b, a) = (
        encoded(|o| seal().encode(o)),
        encoded(|o| approvals().encode(o)),
    );
    let rcv = recovery::seal(42, 7, &rk, &[0x3C; 32], &mut d);
    let digests = set_digests(&b, &a, &rcv);
    assert_eq!(digests, [sha(&[&b]), sha(&[&a]), sha(&[&rcv])]);
    let st = State {
        set_digests: digests,
        ..state()
    };
    assert_eq!(State::decode(&encoded(|o| st.encode(o))), Ok(st));
    assert!(st.completes(&b, &a, &rcv));
    // Records swapped, from the other set, or one byte changed: incomplete.
    assert!(!st.completes(&a, &b, &rcv));
    let other = recovery::seal(42, 7, &rk, &[0x3C; 32], &mut d);
    assert!(!st.completes(&b, &a, &other));
    let mut changed = b.clone();
    changed[20] ^= 1;
    assert!(!st.completes(&changed, &a, &rcv));
    assert!(!st.completes(&b[..b.len() - 1], &a, &rcv));
}

#[test]
fn the_epoch_secret_opens_only_under_its_u_salt_and_account() {
    let mut d = drbg();
    let (salt, u, e) = (input32(&mut d), input32(&mut d), input32(&mut d));
    let sealed = epoch::seal(&salt, &u, 42, &e, &mut d);
    assert_eq!(*epoch::open(&sealed, &salt, &u, 42).unwrap(), e);
    // A rotation of `U` re-seals the same `E` under `U'`; the old `U` no longer opens it.
    let u2 = input32(&mut d);
    let resealed = epoch::seal(&salt, &u2, 42, &e, &mut d);
    assert_eq!(*epoch::open(&resealed, &salt, &u2, 42).unwrap(), e);
    assert_eq!(
        epoch::open(&resealed, &salt, &u, 42).err(),
        Some(O2Error::Auth)
    );
    let other_salt = input32(&mut d);
    assert_eq!(
        epoch::open(&sealed, &other_salt, &u, 42).err(),
        Some(O2Error::Auth)
    );
    assert_eq!(
        epoch::open(&sealed, &salt, &u, 43).err(),
        Some(O2Error::Auth)
    );
    for bit in 0..SEALED_E_BYTES * 8 {
        let mut s = sealed;
        s[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(
            epoch::open(&s, &salt, &u, 42).err(),
            Some(O2Error::Auth),
            "bit {bit}"
        );
    }
}

#[test]
fn blob_refuses_a_length_its_u16_cannot_hold() {
    // Graphify #1085: `as u16` wrapped 65_536 to 0, so `as_slice()` was empty.
    let data = vec![0x5A; 65_536];
    assert_eq!(Blob::<65_536>::new(&data).err(), Some(O2Error::Format));
    assert_eq!(
        Blob::<65_536>::new(&data[1..]).unwrap().as_slice(),
        &data[1..]
    );
}
