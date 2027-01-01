//! O2 host core, first slice: derivations against independent oracles
//! (`hkdf` 0.12.4, `sha2` 0.10.9), the hardware session rule, the
//! recovery-key codec, the domain-2 record formats, the sealed epoch secret
//! and the recovery protector. Deterministic TEST data only; a host test proves the model,
//! not a native run.
use hkdf::Hkdf;
use keyring_core::o2::epoch::{self, SEALED_E_BYTES};
use keyring_core::o2::records::{
    set_digests, Approval, Approvals, Blob, Branch, Mark, Name, Seal, State, NAME_BYTES, NAME_MAX,
    PRIVATE_MAX, PUBLIC_MAX, RECORD_MAX,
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
        *o2::seal_auth(&salt, &[7; 32], account),
        oracle_hkdf(&salt, &[7; 32], &[b"baryon-o2-authvalue-v1", &acct])
    );
    let mut masked = u;
    o2::mask(&mut masked, &salt, &[7; 32], account);
    let pad = oracle_hkdf(&salt, &[7; 32], &[b"baryon-o2-seal-pad-v1", &acct]);
    assert_eq!(masked, core::array::from_fn(|i| u[i] ^ pad[i]));
    o2::mask(&mut masked, &salt, &[8; 32], account);
    assert_ne!(masked, u);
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
fn derivations_are_separated() {
    let mut d = drbg();
    let (salt, secret, other_salt) = (input32(&mut d), input32(&mut d), input32(&mut d));
    assert_ne!(
        *o2::pak_auth(&salt, &secret, 1),
        *o2::seal_auth(&salt, &secret, 1)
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
        *o2::seal_auth(&salt, &secret, 1),
        *o2::seal_auth(&other_salt, &secret, 1)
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
    // An invalid 33rd symbol is reported as the bad character (Graphify r4876026265).
    assert_eq!(
        RecoveryKey::decode(&[&text[..], b"U"].concat()).err(),
        Some(RkError::Symbol)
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
        name: Name::new(&[b'n'; NAME_MAX]).unwrap(),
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
            mac: [0x32; 32],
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
        mac: [0x72; 32],
    }
}

/// What the loader leaves in PCR 13, and what the kernel makes of a trial start.
#[test]
fn the_branches_name_the_phases_of_the_loader_and_the_kernel() {
    use update_core::trial_tpm::{P_CLOSED, P_OPEN, P_SEALED};
    assert_eq!(Branch::Sealed.pcr13(), P_SEALED);
    assert_eq!(Branch::Closed.pcr13(), P_CLOSED);
    assert_eq!(Branch::Open.pcr13(), P_OPEN);
}

fn approvals() -> Approvals {
    let all = [1, 2].map(|pcr7| Branch::ALL.map(|branch| approval(branch, 3, pcr7)));
    Approvals::new(all.as_flattened()).unwrap()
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
    // `O2SEAL02` held `U` without a mask, `O2SEAL03` one from a password without a slow step,
    // `O2SEAL04` an `E` that was not tied to its epoch index.
    for version in *b"234" {
        let mut older = seal_bytes.clone();
        older[7] = version;
        assert_eq!(Seal::decode(&older), Err(O2Error::Format));
    }
    let appr_bytes = encoded(|o| a.encode(o));
    assert_eq!(Approvals::decode(&appr_bytes), Ok(a));
    assert_eq!(appr_bytes.len(), 9 + 6 * 109);
    assert_eq!(bytes.len(), 754);
    assert_eq!(seal_bytes.len(), 926);
    for len in [bytes.len(), seal_bytes.len(), appr_bytes.len()] {
        assert!(len <= RECORD_MAX);
    }
    let one = Approvals::new(&[approval(Branch::Open, 4, 9)]).unwrap();
    assert_eq!(Approvals::decode(&encoded(|o| one.encode(o))), Ok(one));
}

#[test]
fn a_state_takes_every_epoch_index_of_an_account() {
    for epoch_index in 0x0100_B320..=0x0100_B327 {
        let state = State::new(State {
            epoch_index,
            ..state()
        });
        let bytes = encoded(|o| state.unwrap().encode(o));
        assert_eq!(State::decode(&bytes), state);
    }
}

/// `O2STATE03`: the name directly follows the account number.
#[test]
fn a_state_has_one_encoding_of_its_name_and_the_first_version_is_refused() {
    let decode = |name: &[u8], change: Option<(usize, u8)>| {
        let name = Name::new(name).unwrap();
        let mut bytes = encoded(|o| State { name, ..state() }.encode(o));
        if let Some((at, value)) = change {
            bytes[at] = value;
        }
        State::decode(&bytes).map(|state| state.name.as_bytes().to_vec())
    };
    const LENGTH: usize = 9 + 8;
    let zoe = "Zoë".as_bytes();
    for name in [&b"a"[..], zoe, &[b'n'; NAME_MAX]] {
        assert_eq!(decode(name, None).as_deref(), Ok(name));
    }
    for (name, at, value) in [
        (zoe, LENGTH, 0),
        // Another length for the same bytes, and one that ends inside `ë`.
        (zoe, LENGTH, 5),
        (zoe, LENGTH, 3),
        (zoe, LENGTH, NAME_MAX as u8 + 1),
        (zoe, LENGTH, 0xFF),
        (zoe, LENGTH + 1, 0xFF),
        (zoe, LENGTH + NAME_MAX, 1),
        // The records before: `O2STATE01`, and `O2STATE02` with a P-256 key.
        (zoe, 8, b'1'),
        (zoe, 8, b'2'),
    ] {
        let got = decode(name, Some((at, value)));
        assert_eq!(got, Err(O2Error::Format), "{at} {value}");
    }
    assert_eq!(Name::new(b""), None);
    assert_eq!(Name::new(&[b'n'; NAME_MAX + 1]), None);
    for name in [
        &b"\xFF"[..],
        b"a\0",
        b"\0",
        b"a\n",
        b"\x7Fa",
        "\u{85}".as_bytes(),
    ] {
        assert_eq!(Name::new(name), None, "{name:?}");
    }
    // Every character that ends a line or changes the direction, and no other one near.
    let refused = |c: char| Name::new(format!("a{c}").as_bytes()).is_none();
    let special: Vec<_> = ('\u{a0}'..='\u{ffff}').filter(|c| refused(*c)).collect();
    let expected = ['\u{61c}', '\u{200e}', '\u{200f}']
        .into_iter()
        .chain('\u{2028}'..='\u{202e}')
        .chain('\u{2066}'..='\u{2069}');
    assert_eq!(special, expected.collect::<Vec<_>>());
    // Also in a record: `abc` becomes U+202E, which has as many bytes.
    let mut bytes = encoded(|o| {
        let name = Name::new(b"abc").unwrap();
        State { name, ..state() }.encode(o)
    });
    assert!(State::decode(&bytes).is_ok());
    bytes[LENGTH + 1..][..3].copy_from_slice("\u{202e}".as_bytes());
    assert_eq!(State::decode(&bytes).err(), Some(O2Error::Format));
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
        epoch_index: 0x0100_B31F,
        ..state()
    };
    assert_eq!(State::new(bad_index).err(), Some(O2Error::Format));
    let bad_index = State {
        epoch_index: 0x0100_B328,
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
    let seven = [1, 2, 3, 4, 5, 6, 7].map(|pcr7| approval(Branch::Open, 1, pcr7));
    assert!(Approvals::new(&seven[..6]).is_ok());
    assert_eq!(Approvals::new(&seven).err(), Some(O2Error::Format));
    let duplicate = [approval(Branch::Open, 1, 1), approval(Branch::Open, 1, 1)];
    assert_eq!(Approvals::new(&duplicate).err(), Some(O2Error::Format));
    // The same branch and pcr7 at another generation is a distinct approval.
    let generations = [approval(Branch::Open, 1, 1), approval(Branch::Open, 2, 1)];
    assert!(Approvals::new(&generations).is_ok());
    let mut bytes = encoded(|o| approvals().encode(o));
    assert_eq!(bytes.len(), 9 + 6 * 109);
    bytes[8] = 7;
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[8] = 5; // the count disagrees with the length
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[8] = 6;
    bytes[9] = 3; // unknown branch
    assert_eq!(Approvals::decode(&bytes).err(), Some(O2Error::Format));
    bytes[9] = 0;
    bytes[9 + 109] = 0; // entry 2 becomes a duplicate of entry 1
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
    const NAME: [u8; 34] = [0x0B; 34];
    let mut d = drbg();
    let (salt, u, e) = (input32(&mut d), input32(&mut d), input32(&mut d));
    let sealed = epoch::seal(&salt, &u, 42, &NAME, &e, &mut d);
    assert_eq!(*epoch::open(&sealed, &salt, &u, 42, &NAME).unwrap(), e);
    // A rotation of `U` re-seals the same `E` under `U'`; the old `U` no longer opens it.
    let u2 = input32(&mut d);
    let resealed = epoch::seal(&salt, &u2, 42, &NAME, &e, &mut d);
    assert_eq!(*epoch::open(&resealed, &salt, &u2, 42, &NAME).unwrap(), e);
    assert_eq!(
        epoch::open(&resealed, &salt, &u, 42, &NAME).err(),
        Some(O2Error::Auth)
    );
    let other_salt = input32(&mut d);
    assert_eq!(
        epoch::open(&sealed, &other_salt, &u, 42, &NAME).err(),
        Some(O2Error::Auth)
    );
    assert_eq!(
        epoch::open(&sealed, &salt, &u, 43, &NAME).err(),
        Some(O2Error::Auth)
    );
    for bit in 0..SEALED_E_BYTES * 8 {
        let mut s = sealed;
        s[bit / 8] ^= 1 << (bit % 8);
        assert_eq!(
            epoch::open(&s, &salt, &u, 42, &NAME).err(),
            Some(O2Error::Auth),
            "bit {bit}"
        );
    }
    for bit in 0..34 * 8 {
        let mut name = NAME;
        name[bit / 8] ^= 1 << (bit % 8);
        let out = epoch::open(&sealed, &salt, &u, 42, &name);
        assert_eq!(out.err(), Some(O2Error::Auth), "another epoch index");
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

// Second slice: the A/B slot sets of ADR item 6 and the counter rules of item 4.
use keyring_core::o2::sets::{self, Pending, Side, Slots};
use keyring_core::o2::transition::{self, Booted, EpochCounter};

/// Only its digest matters to the set logic.
const RCV: &[u8] = b"O2RCV01 stand-in";
type Side4 = [Option<Vec<u8>>; 4];

/// One complete set in slot order.
fn set_bytes(set_seq: u64, d1_revision: u64, appr: &Approvals) -> Side4 {
    let seal = encoded(|o| seal().encode(o));
    let appr = encoded(|o| appr.encode(o));
    let state = State::new(State {
        set_seq,
        d1_revision,
        set_digests: set_digests(&seal, &appr, RCV),
        ..state()
    })
    .unwrap();
    [encoded(|o| state.encode(o)), seal, appr, RCV.to_vec()].map(Some)
}

fn slots(side: &Side4) -> Slots<'_> {
    core::array::from_fn(|i| side[i].as_deref())
}

/// Every PCR 13 branch of one PCR 7 state at generation 3.
fn whole(pcr7: u8, bound: u64) -> [Approval; 3] {
    Branch::ALL.map(|branch| Approval {
        bound,
        ..approval(branch, 3, pcr7)
    })
}

fn booted(pcr7: u8) -> Booted {
    Booted {
        branch: Branch::Closed,
        pcr7: [pcr7; 32],
        generation: 3,
    }
}

/// Domain 2 and the epoch counter with a power-loss budget: every COMMIT,
/// TRANSACT and increment uses one step; with none left it does not happen.
/// Account 42, domain-1 content revision `d1`.
struct Device {
    sides: [Side4; 2],
    counter: u64,
    d1: u64,
    budget: usize,
    lost: bool,
}

impl Device {
    fn new(appr: &Approvals, counter: u64) -> Self {
        Self {
            sides: [set_bytes(5, 77, appr), Default::default()],
            counter,
            d1: 77,
            budget: usize::MAX,
            lost: false,
        }
    }

    fn restart(&mut self) {
        (self.budget, self.lost) = (usize::MAX, false);
    }

    fn step(&mut self) -> Result<(), O2Error> {
        if self.budget == 0 {
            self.lost = true;
            return Err(O2Error::Busy);
        }
        self.budget -= 1;
        Ok(())
    }

    fn commit(&mut self, side: Side, slot: usize, record: &[u8]) -> Result<(), O2Error> {
        self.step()?;
        self.sides[side as usize][slot] = Some(record.to_vec());
        Ok(())
    }

    fn delete(&mut self, side: Side) -> Result<(), O2Error> {
        self.step()?;
        self.sides[side as usize] = Default::default();
        Ok(())
    }

    fn select(&self) -> Result<sets::Selection, O2Error> {
        sets::select(&slots(&self.sides[0]), &slots(&self.sides[1]), 42, self.d1)
    }

    fn approvals(&self) -> Approvals {
        let side = self.select().unwrap().side as usize;
        Approvals::decode(self.sides[side][2].as_deref().unwrap()).unwrap()
    }

    /// A set write that changes `O2APPR02` and `O2STATE03`, then the promotion.
    fn set_write(&mut self, appr: &Approvals) -> Result<(), O2Error> {
        let cur = self.select()?;
        let [_, seal, _, rcv] = self.sides[cur.side as usize].clone();
        let (seal, rcv, appr) = (seal.unwrap(), rcv.unwrap(), encoded(|o| appr.encode(o)));
        let (a, b) = (slots(&self.sides[0]), slots(&self.sides[1]));
        let (free, state) = sets::stage(&a, &b, self.d1, cur.state, &seal, &appr, &rcv)?;
        let records = [encoded(|o| state.encode(o)), seal, appr, rcv];
        for slot in sets::COMMIT_ORDER {
            self.commit(free, slot, &records[slot])?;
        }
        self.delete(cur.side)
    }

    /// Pre-UNLOCK selection and unseal, the raise, then on the first
    /// writable mount the resume or abort and the cleanup set write.
    fn boot(&mut self, state: &Booted) -> Result<(), O2Error> {
        let pending = self.select()?.pending;
        let appr = self.approvals();
        let opens = |a: &Approval| state.approves(a) && a.bound >= self.counter;
        assert!(appr.entries().iter().any(opens), "no approval opens U");
        let counter = transition::raise_counter(self, &appr, state)?;
        if let Pending::Abort(side) | Pending::Resume(side) = pending {
            self.delete(side)?; // no domain-1 history to PURGE in this model
        }
        match transition::cleanup(&appr, counter)? {
            Some(kept) => self.set_write(&kept),
            None => Ok(()),
        }
    }
}

impl EpochCounter for Device {
    fn read(&mut self) -> Result<u64, O2Error> {
        Ok(self.counter)
    }

    fn advance(&mut self) -> Result<(), O2Error> {
        self.step()?;
        self.counter += 1;
        Ok(())
    }
}

/// A TPM, or a device in front of it, that reports increments it did not make.
struct Stuck(u64);
impl EpochCounter for Stuck {
    fn read(&mut self) -> Result<u64, O2Error> {
        Ok(self.0)
    }
    fn advance(&mut self) -> Result<(), O2Error> {
        Ok(())
    }
}

#[test]
fn a_counter_that_did_not_move_is_not_raised() {
    let raise = |counter| {
        let approvals = Approvals::new(&whole(2, 10)).unwrap();
        transition::raise_counter(&mut Stuck(counter), &approvals, &booted(2))
    };
    assert_eq!(raise(8), Err(O2Error::Busy));
    assert_eq!(raise(9), Err(O2Error::Busy));
    assert_eq!(raise(10), Ok(10));
}

#[test]
fn selection_ignores_incomplete_sets_and_refuses_ambiguity() {
    let one = set_bytes(5, 77, &approvals());
    let empty = Side4::default();
    let sel = sets::select(&slots(&one), &slots(&empty), 42, 77).unwrap();
    assert_eq!(
        (sel.side, sel.state.set_seq, sel.pending),
        (Side::A, 5, Pending::None)
    );
    let none = sets::select(&slots(&empty), &slots(&empty), 42, 77);
    assert_eq!(none.err(), Some(O2Error::NoSet));
    let foreign = sets::select(&slots(&empty), &slots(&one), 43, 77);
    assert_eq!(foreign.err(), Some(O2Error::Account));
    let same_seq = sets::select(&slots(&one), &slots(&one), 42, 77);
    assert_eq!(same_seq.err(), Some(O2Error::NoSet));

    // A missing component or digest mismatch leaves an incomplete set.
    let mut altered = one.clone();
    altered[3] = Some(b"O2RCV01 altered".to_vec());
    let mut missing = one.clone();
    missing[2] = None;
    let mut garbled = one.clone();
    garbled[0].as_mut().unwrap()[0] ^= 1;
    // An unreadable publication record must never authorize cleanup.
    let mut partial = garbled.clone();
    partial[2] = None;
    for (a, b) in [(&garbled, &one), (&one, &garbled), (&partial, &one)] {
        assert_eq!(
            sets::select(&slots(a), &slots(b), 42, 77).err(),
            Some(O2Error::Format)
        );
        assert!(sets::frozen(&slots(a), &slots(b)));
    }
    for broken in [&altered, &missing] {
        let sel = sets::select(&slots(broken), &slots(&one), 42, 77).unwrap();
        assert_eq!((sel.side, sel.pending), (Side::B, Pending::Abort(Side::A)));
        assert!(sets::frozen(&slots(broken), &slots(&one)));
    }
    assert!(!sets::frozen(&slots(&one), &slots(&empty)));

    // The newer set is current only at its own domain-1 content revision.
    let newer = set_bytes(6, 78, &approvals());
    let sel = sets::select(&slots(&one), &slots(&newer), 42, 78).unwrap();
    assert_eq!(
        (sel.side, sel.state.set_seq, sel.pending),
        (Side::B, 6, Pending::Resume(Side::A))
    );
    let sel = sets::select(&slots(&newer), &slots(&one), 42, 77).unwrap();
    assert_eq!(
        (sel.side, sel.state.set_seq, sel.pending),
        (Side::B, 5, Pending::Abort(Side::A))
    );
}

#[test]
fn staging_fills_set_seq_and_digests_and_respects_the_freeze() {
    let (one, empty) = (set_bytes(5, 77, &approvals()), Side4::default());
    let seal = encoded(|o| seal().encode(o));
    let appr = encoded(|o| Approvals::new(&whole(1, 9)).unwrap().encode(o));
    let (side, next) =
        sets::stage(&slots(&empty), &slots(&one), 77, state(), &seal, &appr, RCV).unwrap();
    assert_eq!((side, next.set_seq), (Side::A, 6));
    assert!(next.completes(&seal, &appr, RCV));

    let mut staging = empty.clone();
    staging[1] = Some(seal.clone());
    for side in [&empty, &staging] {
        let missing = sets::stage(&slots(&empty), &slots(side), 77, state(), &seal, &appr, RCV);
        assert_eq!(missing.err(), Some(O2Error::NoSet));
    }
    let busy = sets::stage(
        &slots(&one),
        &slots(&staging),
        77,
        state(),
        &seal,
        &appr,
        RCV,
    );
    assert_eq!(busy.err(), Some(O2Error::Busy));
    let other = State {
        account: 43,
        ..state()
    };
    let foreign = sets::stage(&slots(&one), &slots(&empty), 77, other, &seal, &appr, RCV);
    assert_eq!(foreign.err(), Some(O2Error::Account));
    // J N2: only r (a write) or r+1 (a rotation) is a valid next d1_revision.
    for d1_revision in [76, 79] {
        let wrong = State {
            d1_revision,
            ..state()
        };
        let refused = sets::stage(&slots(&one), &slots(&empty), 77, wrong, &seal, &appr, RCV);
        assert_eq!(refused.err(), Some(O2Error::Format));
    }
}

#[test]
fn a_rotation_selects_the_set_that_opens_domain_1_after_power_loss_at_every_step() {
    // S-ADR #1056 item 3: stage the new set with d1_revision r+1, the
    // domain-1 COMMIT to r+1, the PURGE and the promotion (4 + 1 + 1 + 1
    // steps). The EPOCH_ADVANCE of ADR item 6 step 3 is not modelled here.
    for budget in 0..=7 {
        let mut dev = Device::new(&Approvals::new(&whole(1, 9)).unwrap(), 9);
        let cur = dev.select().unwrap();
        let rotated = State {
            d1_revision: 78,
            ..cur.state
        };
        let [_, seal, appr, rcv] = dev.sides[0].clone().map(Option::unwrap);
        let (a, b) = (slots(&dev.sides[0]), slots(&dev.sides[1]));
        let (free, next) = sets::stage(&a, &b, 77, rotated, &seal, &appr, &rcv).unwrap();
        let records = [encoded(|o| next.encode(o)), seal, appr, rcv];
        dev.budget = budget;
        let run = |dev: &mut Device| -> Result<(), O2Error> {
            for slot in sets::COMMIT_ORDER {
                dev.commit(free, slot, &records[slot])?;
            }
            dev.step()?;
            dev.d1 = 78;
            dev.step()?; // PURGE
            dev.delete(cur.side)
        };
        assert_eq!(run(&mut dev).is_err(), budget < 7);
        let sel = dev.select().unwrap();
        let expected = match budget {
            0 => (77, Pending::None),
            1..=4 => (77, Pending::Abort(free)),
            5 | 6 => (78, Pending::Resume(cur.side)),
            _ => (78, Pending::None),
        };
        assert_eq!(
            (sel.state.d1_revision, sel.pending),
            expected,
            "budget {budget}"
        );
    }
}

#[test]
fn the_counter_rules_refuse_out_of_rule_bounds_and_pending_transitions() {
    let current = Approvals::new(&whole(1, 9)).unwrap();
    let pending = transition::approve_next(&current, 9, &whole(2, 10)).unwrap();
    assert_eq!(pending.entries().len(), 6);
    // A next state without one of its branches, or with one of another state.
    let [one, two, three] = whole(2, 10);
    let foreign = whole(4, 10)[2];
    for next in [&[one, two][..], &[one, two, two], &[one, two, foreign]] {
        let part = transition::approve_next(&current, 9, next);
        assert_eq!(part.err(), Some(O2Error::Format));
    }
    assert!(transition::approve_next(&current, 9, &[three, one, two]).is_ok());
    let again = transition::approve_next(&pending, 9, &whole(3, 10));
    assert_eq!(again.err(), Some(O2Error::Busy));
    let ahead = transition::approve_next(&current, 9, &whole(2, 11));
    assert_eq!(ahead.err(), Some(O2Error::Format));
    assert_eq!(
        transition::approve_next(&current, 9, &[]).err(),
        Some(O2Error::Format)
    );
    // J R1: S_k+1 is approved only for the blob generation of A_k, which
    // must be one generation.
    let older = whole(2, 10).map(|a| Approval { generation: 2, ..a });
    let stale = transition::approve_next(&current, 9, &older);
    assert_eq!(stale.err(), Some(O2Error::Format));
    let [closed, ..] = whole(1, 9);
    // A mixed A_k is refused whichever generation `next` names.
    let mixed = Approvals::new(&[
        Approval {
            generation: 2,
            ..closed
        },
        whole(1, 9)[1],
    ])
    .unwrap();
    for generation in [2, 3] {
        let next = whole(2, 10).map(|a| Approval { generation, ..a });
        let mixed_next = transition::approve_next(&mixed, 9, &next);
        assert_eq!(mixed_next.err(), Some(O2Error::Format));
    }

    // A secret change and a rotation of U wait for the pending transition.
    assert_eq!(transition::settled(&pending, 9), Err(O2Error::Busy));
    assert_eq!(transition::settled(&current, 9), Ok(()));
    assert_eq!(transition::cleanup(&current, 9), Ok(None));

    // Abandonment: only while a transition is pending and the counter is
    // still k, only for the states of A_k, and only with bound k+2.
    let abandon = |appr: &Approvals, counter, resigned: &[Approval]| {
        transition::abandon(appr, counter, resigned).err()
    };
    assert_eq!(abandon(&current, 9, &whole(1, 11)), Some(O2Error::Busy));
    assert_eq!(abandon(&pending, 10, &whole(1, 12)), Some(O2Error::Busy));
    assert_eq!(abandon(&pending, 9, &whole(2, 11)), Some(O2Error::Format));
    assert_eq!(abandon(&pending, 9, &whole(1, 10)), Some(O2Error::Format));
    assert_eq!(abandon(&pending, 9, &[]), Some(O2Error::Format));

    // Only approvals of the booted state raise the counter, and a bound more
    // than two ahead is refused without an increment.
    let mut dev = Device::new(&current, 9);
    let far = Approvals::new(&whole(1, 12)).unwrap();
    assert_eq!(
        transition::raise_counter(&mut dev, &far, &booted(1)),
        Err(O2Error::Format)
    );
    assert_eq!(
        transition::raise_counter(&mut dev, &pending, &booted(1)),
        Ok(9)
    );
    let other_generation = Booted {
        generation: 4,
        ..booted(2)
    };
    assert_eq!(
        transition::raise_counter(&mut dev, &pending, &other_generation),
        Ok(9)
    );
    assert_eq!(
        transition::raise_counter(&mut dev, &pending, &booted(2)),
        Ok(10)
    );
}

#[test]
fn a_transition_survives_power_loss_at_every_step() {
    // Item 4 steps 1 and 3: the set write that approves S_k+1, the firmware
    // update (applied only after that set write), the first unseal in
    // S_k+1, its raise and the cleanup set write: 5 + 1 + 5 steps.
    let (a_k, a_next) = (whole(1, 9), whole(2, 10));
    for budget in 0..=11 {
        let mut dev = Device::new(&Approvals::new(&a_k).unwrap(), 9);
        let next = transition::approve_next(&dev.approvals(), 9, &a_next).unwrap();
        dev.budget = budget;
        let step1 = dev.set_write(&next);
        let state = booted(if step1.is_ok() { 2 } else { 1 });
        let run = step1.and_then(|()| dev.boot(&state));
        assert_eq!((run.is_err(), dev.lost), (budget < 11, budget < 11));
        dev.restart();
        dev.boot(&state).unwrap(); // asserts that an approval opens U
        let (counter, kept) = match budget {
            0..=3 => (9, a_k.to_vec()),
            4 => (9, next.entries().to_vec()), // resumed; the update is still pending
            _ => (10, a_next.to_vec()),        // A_k is revoked and dropped
        };
        assert_eq!(
            (dev.counter, dev.approvals().entries()),
            (counter, &kept[..]),
            "budget {budget}"
        );
    }
}

#[test]
fn an_abandonment_survives_power_loss_at_every_step() {
    // Item 4 step 4 in S_k: the set write with A_k and A'_k (bound k+2) in
    // place of A_k+1, the raise by two and the cleanup: 5 + 2 + 5 steps.
    let (a_k, a_next, resigned) = (whole(1, 9), whole(2, 10), whole(1, 11));
    let pending = Approvals::new([a_k, a_next].as_flattened()).unwrap();
    let abandoned = transition::abandon(&pending, 9, &resigned).unwrap();
    assert_eq!(abandoned.entries(), [a_k, resigned].as_flattened());
    for budget in 0..=12 {
        let mut dev = Device::new(&pending, 9);
        dev.budget = budget;
        let run = dev
            .set_write(&abandoned)
            .and_then(|()| dev.boot(&booted(1)));
        assert_eq!((run.is_err(), dev.lost), (budget < 12, budget < 12));
        dev.restart();
        dev.boot(&booted(1)).unwrap(); // A_k or A'_k opens U at every point
        let (counter, kept) = match budget {
            0..=3 => (9, pending.entries().to_vec()),
            _ => (11, resigned.to_vec()), // k+1 revokes A_k, k+2 revokes A_k+1
        };
        assert_eq!(
            (dev.counter, dev.approvals().entries()),
            (counter, &kept[..]),
            "budget {budget}"
        );
    }
}

#[test]
fn an_abandonment_demands_a_fresh_approval_for_every_retained_state() {
    // Item 4 step 4 regression: a resigned set that misses one retained
    // state must be rejected with Format, even when the other state
    // carries two copies of its fresh approval.
    let (a_k, a_next) = (whole(1, 9), whole(2, 10));
    let pending = Approvals::new([a_k, a_next].as_flattened()).unwrap();
    for fresh in whole(1, 11) {
        for subset in [&[fresh][..], &[fresh; 2], &[fresh; 3]] {
            assert_eq!(
                transition::abandon(&pending, 9, subset).err(),
                Some(O2Error::Format)
            );
        }
    }
}

#[test]
fn an_abandonment_accepts_reordered_approvals_and_a_single_retained_state() {
    // Reversed approval order succeeds. The kept A_k entries stay
    // ahead and the given resigned order is preserved.
    let (a_k, a_next) = (whole(1, 9), whole(2, 10));
    let pending = Approvals::new([a_k, a_next].as_flattened()).unwrap();
    let mut resigned = whole(1, 11);
    resigned.reverse();
    let abandoned = transition::abandon(&pending, 9, &resigned).unwrap();
    assert_eq!(abandoned.entries(), [a_k, resigned].as_flattened());
    // A single retained state is legitimate with exactly one fresh approval.
    let only = whole(1, 9)[1];
    let single_pending = Approvals::new(&[only, whole(2, 10)[1]]).unwrap();
    let single = transition::abandon(&single_pending, 9, &whole(1, 11)[1..2]).unwrap();
    assert_eq!(single.entries(), &[only, whole(1, 11)[1]]);
}

// The stored form of a side.
use keyring_core::o2::side::{pack, unpack, SIDE_MAX};

/// A complete set whose four records have their largest encoding.
fn largest_set(set_seq: u64, d1_revision: u64) -> Side4 {
    let rk = RecoveryKey::generate(&mut drbg());
    let rcv = recovery::seal(42, 1, &rk, &[0xA5; 32], &mut drbg());
    let mut set = set_bytes(set_seq, d1_revision, &approvals());
    let state = State::decode(set[0].as_ref().unwrap()).unwrap();
    let state = State::new(State {
        set_digests: set_digests(set[1].as_ref().unwrap(), set[2].as_ref().unwrap(), &rcv),
        ..state
    });
    set[0] = Some(encoded(|o| state.unwrap().encode(o)));
    set[3] = Some(rcv.to_vec());
    set
}

fn packed(set: &Side4) -> Vec<u8> {
    let mut out = [0xEE; SIDE_MAX];
    let length = pack(&slots(set), &mut out).unwrap();
    assert!(out[length..].iter().all(|byte| *byte == 0));
    out[..length].to_vec()
}

#[test]
fn a_packed_side_holds_the_four_largest_records_and_round_trips() {
    let set = largest_set(5, 77);
    let lengths = [0, 1, 2, 3].map(|slot| set[slot].as_ref().unwrap().len());
    assert_eq!(lengths, [754, 926, 663, 127]);
    let bytes = packed(&set);
    // The maxima in `side.rs` are exactly these, without room to spare.
    assert_eq!((bytes.len(), SIDE_MAX), (16 + 2470, 16 + 2470));
    assert_eq!(unpack(&bytes), Ok(slots(&set)));
    assert_eq!(unpack(&[&bytes[..], &[0; 9]].concat()), Ok(slots(&set)));

    let one = Approvals::new(&[approval(Branch::Open, 4, 9)]).unwrap();
    let mut partial = set_bytes(5, 77, &one);
    assert_eq!(unpack(&packed(&partial)), Ok(slots(&partial)));
    for slot in 0..3 {
        partial[slot] = None;
        assert_eq!(unpack(&packed(&partial)), Ok(slots(&partial)));
    }
    // Only no bytes at all is an empty side, and only that stands for one.
    assert_eq!(unpack(&[]), Ok([None; 4]));
    for zeros in [1, 16, SIDE_MAX] {
        assert_eq!(unpack(&vec![0; zeros]), Err(O2Error::Format));
    }
    assert_eq!(
        unpack(b"O2SIDE\x02\0\0\0\0\0\0\0\0\0"),
        Err(O2Error::Format)
    );
    assert_eq!(pack(&[None; 4], &mut [0; SIDE_MAX]), Err(O2Error::Format));
    for slot in 0..4 {
        let long = vec![1; lengths[slot] + 1];
        for record in [&[][..], &long] {
            let mut slots = slots(&set);
            slots[slot] = Some(record);
            assert_eq!(pack(&slots, &mut [0; SIDE_MAX]), Err(O2Error::Format));
        }
    }
}

#[test]
fn a_packed_side_refuses_every_altered_header_field_and_trailing_byte() {
    let set = largest_set(5, 77);
    let bytes = packed(&set);
    let refused = |data: &[u8]| assert_eq!(unpack(data), Err(O2Error::Format));
    // Bit 2 makes version 1 of the current one.
    for at in 0..7 {
        let mut altered = bytes.clone();
        altered[at] ^= 4;
        refused(&altered);
    }
    // The versions before: with a P-256 key in the records, with `U` sealed bare, with a
    // password without a slow step, and with `E` not tied to its epoch index.
    for version in [1, 2, 3, 4] {
        let mut older = bytes.clone();
        older[6] = version;
        refused(&older);
    }
    // A newer version is told apart, whatever follows it.
    for version in [6, 0x0101, u16::MAX] {
        let mut newer = bytes.clone();
        newer[6..8].copy_from_slice(&version.to_le_bytes());
        newer[8..].fill(0xFF);
        assert_eq!(unpack(&newer), Err(O2Error::Newer));
        newer[0] ^= 1;
        refused(&newer);
    }
    for length in 1..bytes.len() {
        refused(&bytes[..length]);
    }
    for at in 0..3 {
        let mut trailing = [&bytes[..], &[0; 3]].concat();
        trailing[bytes.len() + at] = 1;
        refused(&trailing);
    }
    for slot in 0..4 {
        let field = 8 + 2 * slot;
        let length = u16::from_le_bytes([bytes[field], bytes[field + 1]]);
        for wrong in [0, 1, length - 1, length + 1, u16::MAX] {
            // With zeros behind it, a length can pass every bound of its own.
            for data in [bytes.clone(), [&bytes[..], &[0; 2000]].concat()] {
                let mut altered = data;
                altered[field..field + 2].copy_from_slice(&wrong.to_le_bytes());
                refused(&altered);
            }
        }
    }
    // Too long for its slot, although the object has the bytes.
    let mut small = set_bytes(5, 77, &approvals());
    small[2] = None;
    let mut altered = [&packed(&small)[..], &[0; 2000]].concat();
    altered[12..14].copy_from_slice(&856u16.to_le_bytes());
    refused(&altered);
}

/// The volume leaves the target of a cut write as it was or completely new
/// (`a_cut_at_any_disk_step_leaves_the_old_side_and_a_whole_target` in the
/// settings service). The old set is current until the new one is stored.
#[test]
fn a_cut_write_of_a_packed_side_leaves_the_old_set_selected() {
    let old = packed(&largest_set(5, 77));
    let new = packed(&largest_set(6, 77));
    let select = |a: &[u8], b: &[u8]| {
        let selection = sets::select(&unpack(a).unwrap(), &unpack(b).unwrap(), 42, 77).unwrap();
        (selection.side, selection.state.set_seq, selection.pending)
    };
    let kept = (Side::A, 5, Pending::None);
    assert_eq!(select(&old, &[]), kept);
    assert_eq!(select(&old, &new), (Side::B, 6, Pending::Resume(Side::A)));
    assert_eq!(select(&[], &new), (Side::B, 6, Pending::None));
}

// A side of an account with security keys.
use keyring_core::o2::side::{pack_keyed, unpack_keyed, KeyMark, KEYED_MAX};

fn packed_keyed(set: &Side4, mark: &KeyMark) -> Vec<u8> {
    let mut out = [0xEE; KEYED_MAX];
    let length = pack_keyed(&slots(set), mark, &mut out).unwrap();
    assert!(out[length..].iter().all(|byte| *byte == 0));
    out[..length].to_vec()
}

#[test]
fn a_side_with_security_keys_round_trips_and_an_older_reader_calls_it_newer() {
    let set = largest_set(5, 77);
    for no_password in [false, true] {
        let digest = input32(&mut drbg());
        let mark = KeyMark {
            no_password,
            digest,
        };
        let bytes = packed_keyed(&set, &mark);
        assert_eq!((bytes.len(), KEYED_MAX), (SIDE_MAX + 33, SIDE_MAX + 33));
        assert_eq!(unpack_keyed(&bytes), Ok((slots(&set), Some(mark))));
        assert_eq!(unpack(&bytes), Err(O2Error::Newer));
        for length in 1..bytes.len() {
            assert_eq!(unpack_keyed(&bytes[..length]), Err(O2Error::Format));
        }
        let mut flags = bytes.clone();
        flags[16] |= 2;
        assert_eq!(unpack_keyed(&flags), Err(O2Error::Format));
        let mut newer = bytes.clone();
        newer[6] = 7;
        assert_eq!(unpack_keyed(&newer), Err(O2Error::Newer));
        let none = pack_keyed(&[None; 4], &mark, &mut [0; KEYED_MAX]);
        assert_eq!(none, Err(O2Error::Format));
    }
    // An account without keys keeps its bytes, and both readers take them.
    let plain = packed(&set);
    assert_eq!(plain[6], 5);
    assert_eq!(unpack_keyed(&plain), Ok((slots(&set), None)));
    assert_eq!(unpack_keyed(&[]), Ok(([None; 4], None)));
    let mut older = plain;
    older[6] = 4;
    assert_eq!(unpack_keyed(&older), Err(O2Error::Format));
}

/// Write order: the record of the keys of the free side, then that side, then the counter,
/// then the old side goes. After every cut the selected side names keys that are whole.
#[test]
fn a_cut_while_keys_change_leaves_a_side_that_names_whole_keys() {
    let d = &mut drbg();
    let records = [input32(d), input32(d)];
    let side = |set_seq, record: &[u8; 32]| {
        let mark = KeyMark {
            no_password: true,
            digest: sha(&[record]),
        };
        packed_keyed(&largest_set(set_seq, 77), &mark)
    };
    let (old, new) = (side(5, &records[0]), side(6, &records[1]));
    // What is stored after 0, 1, 2 and 3 writes: side A, its keys, side B, its keys.
    let steps = [
        (&old[..], Some(0), &[][..], None, 5),
        (&old[..], Some(0), &[][..], Some(1), 5),
        (&old[..], Some(0), &new[..], Some(1), 6),
        (&[][..], Some(0), &new[..], Some(1), 6),
    ];
    for (a, keys_a, b, keys_b, set_seq) in steps {
        let (a, mark_a) = unpack_keyed(a).unwrap();
        let (b, mark_b) = unpack_keyed(b).unwrap();
        let chosen = sets::select(&a, &b, 42, 77).unwrap();
        assert_eq!(chosen.state.set_seq, set_seq);
        let (mark, stored): (_, Option<usize>) = match chosen.side {
            Side::A => (mark_a, keys_a),
            Side::B => (mark_b, keys_b),
        };
        assert_eq!(mark.unwrap().digest, sha(&[&records[stored.unwrap()]]));
    }
}
