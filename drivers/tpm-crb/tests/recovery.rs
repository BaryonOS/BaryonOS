//! O2 recovery codecs (#1060 c7583190128): golden structure and refusals.
//! The live round trip is `examples/o2_swtpm.rs`.
use nieuw_os_tpm_crb::codec::{
    self, Error, Name, NvIndex, ObjectHandle, Password, PolicySession, Request, Response,
    EAO_PUBLIC, EPOCH_ATTRIBUTES, MAX_COMMAND, MAX_PRIVATE, PAK_PUBLIC,
};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op, EPOCHS, EPOCH_FIRST, PHASES, RECOVERY};

const PAK: u32 = 0x8000_0001;
const SRK: u32 = 0x8000_0000;
const EPOCH: u32 = 0x0100_b3d2;
const PW_TAIL: [u8; 5] = [0, 0, 1, 0, 0];
const DIGEST: [u8; 32] = [0x44; 32];

fn obj(v: u32) -> ObjectHandle {
    ObjectHandle::new(v).unwrap()
}
fn session() -> PolicySession {
    PolicySession::new(0x0300_0000, 32).unwrap()
}
fn enc(request: Request<'_>) -> Vec<u8> {
    let mut out = [0u8; MAX_COMMAND];
    let bytes = codec::encode(request, &mut out).unwrap().bytes().to_vec();
    assert_eq!(
        u32::from_be_bytes(bytes[2..6].try_into().unwrap()) as usize,
        bytes.len()
    );
    bytes
}
fn enc_err(request: Request<'_>) -> Error {
    let mut out = [0u8; MAX_COMMAND];
    codec::encode(request, &mut out)
        .err()
        .expect("encode accepted")
}
fn tpm2b(data: &[u8]) -> Vec<u8> {
    [(data.len() as u16).to_be_bytes().as_slice(), data].concat()
}
fn head(tag: u16, body: &[u8]) -> Vec<u8> {
    let mut v = tag.to_be_bytes().to_vec();
    v.extend(((10 + body.len()) as u32).to_be_bytes());
    v.extend(0u32.to_be_bytes());
    v.extend(body);
    v
}
/// Response with parameters and a password trailer.
fn pw_rsp(params: &[u8]) -> Vec<u8> {
    let mut b = (params.len() as u32).to_be_bytes().to_vec();
    b.extend(params);
    b.extend(PW_TAIL);
    head(codec::SESSIONS, &b)
}
fn error(rc: u32) -> Vec<u8> {
    let mut v = head(codec::NO_SESSIONS, &[]);
    v[6..10].copy_from_slice(&rc.to_be_bytes());
    v
}
fn decode(request: Request<'_>, response: &[u8]) -> Result<Response, Error> {
    let mut out = [0u8; MAX_COMMAND];
    codec::encode(request, &mut out).unwrap().decode(response)
}
fn sign() -> Request<'static> {
    Request::Sign {
        key: obj(PAK),
        auth: Password::new(&[0x50; 32]).unwrap(),
        digest: &DIGEST,
    }
}
fn signature(alg: u16, hash: u16, mac: &[u8]) -> Vec<u8> {
    let mut p = alg.to_be_bytes().to_vec();
    p.extend(hash.to_be_bytes());
    p.extend(mac);
    pw_rsp(&p)
}
fn verified(tag: u16, digest: &[u8]) -> Vec<u8> {
    let mut b = tag.to_be_bytes().to_vec();
    b.extend(0x4000_0001u32.to_be_bytes());
    b.extend(tpm2b(digest));
    head(codec::NO_SESSIONS, &b)
}
const SIG: [u8; 32] = [0x0a; 32];
fn verify() -> Request<'static> {
    Request::VerifySignature {
        key: obj(PAK),
        digest: &DIGEST,
        signature: &SIG,
    }
}
fn ticket(len: usize) -> codec::VerifiedTicket {
    match decode(verify(), &verified(0x8022, &vec![0x7e; len])) {
        Ok(Response::Verified(t)) => t,
        other => panic!("{other:?}"),
    }
}
/// PAK public area as `Create` returns it.
fn pak_public(unique: u8) -> Vec<u8> {
    let mut v = vec![
        0x00, 0x08, 0x00, 0x0b, 0x00, 0x04, 0x04, 0x72, 0x00, 0x00, 0x00, 0x05, 0x00, 0x0b,
    ];
    v.extend(tpm2b(&[unique; 32]));
    v
}
fn pak_created(public: &[u8]) -> Vec<u8> {
    let mut p = tpm2b(&[0x66; 126]);
    p.extend(tpm2b(public));
    p.extend(tpm2b(&[0x11; 40]));
    p.extend(tpm2b(&[0x22; 32]));
    p.extend([0x80, 0x21, 0x40, 0, 0, 1]);
    p.extend(tpm2b(&[0x33; 64]));
    pw_rsp(&p)
}

#[test]
fn sign_and_verify_golden_structure() {
    let c = enc(sign());
    assert_eq!(c.len(), 105);
    assert_eq!(&c[6..10], &0x15du32.to_be_bytes());
    assert_eq!(&c[10..14], &PAK.to_be_bytes());
    assert_eq!(&c[14..18], &41u32.to_be_bytes(), "password session, 32 B");
    assert_eq!(&c[18..22], &0x4000_0009u32.to_be_bytes());
    assert_eq!(&c[59..93], &tpm2b(&DIGEST)[..]);
    // HMAC, SHA-256, TPM_ST_HASHCHECK, TPM_RH_NULL, empty digest.
    assert_eq!(&c[93..], &[0, 5, 0, 0x0b, 0x80, 0x24, 0x40, 0, 0, 7, 0, 0]);
    let c = enc(verify());
    assert_eq!(c.len(), 84);
    assert_eq!(&c[0..2], &codec::NO_SESSIONS.to_be_bytes());
    assert_eq!(&c[6..10], &0x177u32.to_be_bytes());
    assert_eq!(&c[14..48], &tpm2b(&DIGEST)[..]);
    assert_eq!(&c[48..52], &[0, 5, 0, 0x0b]);
    assert_eq!(&c[52..], &[0x0a; 32]);
}

#[test]
fn signature_decoding_refuses_other_algorithms_and_sizes() {
    let ok = decode(sign(), &signature(5, 0x0b, &[0x0a; 32]));
    assert_eq!(ok, Ok(Response::Signature([0x0a; 32])));
    for bad in [
        signature(0x18, 0x0b, &[1; 32]), // ECDSA
        signature(5, 0x0c, &[1; 32]),    // SHA-384
        signature(5, 0x0b, &[1; 33]),
        signature(5, 0x0b, &[1; 31]),
    ] {
        assert!(decode(sign(), &bad).is_err());
    }
    let good = signature(5, 0x0b, &[1; 32]);
    for len in 0..good.len() {
        assert!(decode(sign(), &good[..len]).is_err(), "prefix {len}");
    }
}

#[test]
fn verified_ticket_needs_the_tag_and_a_32_to_64_byte_digest() {
    assert_eq!(ticket(32).hierarchy(), 0x4000_0001);
    ticket(64);
    for bad in [
        verified(0x8021, &[1; 32]),
        verified(0x8022, &[1; 31]),
        verified(0x8022, &[1; 65]),
    ] {
        assert_eq!(decode(verify(), &bad), Err(Error::Protocol));
    }
    let good = verified(0x8022, &[1; 32]);
    for len in 0..good.len() {
        assert!(decode(verify(), &good[..len]).is_err(), "prefix {len}");
    }
    assert!(
        !format!("{:?}", ticket(32)).contains("126"),
        "no digest in Debug"
    );
}

#[test]
fn policy_authorize_carries_ref_name_and_ticket_and_bounds_the_ref() {
    let name = Name::new(
        [[0, 0x0b].as_slice(), &[0x77; 32]]
            .concat()
            .try_into()
            .unwrap(),
    )
    .unwrap();
    let t = ticket(64);
    let reference = *b"baryon-o2-u\x01\x00\x00\x00";
    let request = |r: &'static [u8], t: &codec::VerifiedTicket| -> Vec<u8> {
        enc(Request::PolicyAuthorize {
            session: session(),
            approved_policy: &[0x41; 32],
            policy_ref: r,
            key_sign: &name,
            ticket: t,
        })
    };
    let c = request(Box::leak(Box::new(reference)), &t);
    assert_eq!(c.len(), 94 + 15 + 64);
    assert_eq!(&c[0..2], &codec::NO_SESSIONS.to_be_bytes());
    assert_eq!(&c[6..10], &0x16au32.to_be_bytes());
    assert_eq!(&c[14..48], &tpm2b(&[0x41; 32])[..]);
    assert_eq!(&c[48..65], &tpm2b(&reference)[..]);
    assert_eq!(&c[65..101], &tpm2b(name.bytes())[..]);
    assert_eq!(&c[101..107], &[0x80, 0x22, 0x40, 0, 0, 1]);
    assert_eq!(&c[107..], &tpm2b(&[0x7e; 64])[..]);
    assert_eq!(request(&[1; 32], &t).len(), 190, "largest PolicyAuthorize");
    let err = enc_err(Request::PolicyAuthorize {
        session: session(),
        approved_policy: &[0x41; 32],
        policy_ref: &[1; 33],
        key_sign: &name,
        ticket: &t,
    });
    assert_eq!(err, Error::Input);
    let mut other = [0x77u8; 34];
    other[..2].copy_from_slice(&[0, 0x0c]);
    assert_eq!(Name::new(other), Err(Error::Input));
    assert_eq!(ObjectHandle::new(0x8100_0001), Err(Error::Input));
    // No authorization area: the response has no sessions.
    let mut out = [0u8; MAX_COMMAND];
    let command = codec::encode(
        Request::PolicyAuthorize {
            session: session(),
            approved_policy: &[0x41; 32],
            policy_ref: &[],
            key_sign: &name,
            ticket: &t,
        },
        &mut out,
    )
    .unwrap();
    assert_eq!(
        command.decode(&head(codec::NO_SESSIONS, &[])),
        Ok(Response::Empty)
    );
    assert_eq!(command.decode(&error(0x99d)), Err(Error::Tpm(0x99d)));
}

#[test]
fn policy_nv_compares_the_counter_unsigned_at_most_the_bound() {
    let request = || Request::PolicyNvCounterAtMost {
        session: session(),
        index: NvIndex::new(EPOCH).unwrap(),
        bound: 0x0102_0304_0506_0708,
    };
    let c = enc(request());
    assert_eq!(c.len(), 49);
    assert_eq!(&c[6..10], &0x149u32.to_be_bytes());
    assert_eq!(&c[10..14], &EPOCH.to_be_bytes(), "authHandle");
    assert_eq!(&c[14..18], &EPOCH.to_be_bytes(), "nvIndex");
    assert_eq!(&c[18..22], &0x0300_0000u32.to_be_bytes());
    assert_eq!(
        &c[22..35],
        &[0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0],
        "empty password"
    );
    assert_eq!(&c[35..], &[0, 8, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 9]);
    assert_eq!(decode(request(), &pw_rsp(&[])), Ok(Response::Empty));
    for rc in [0x14a, 0x126, 0x921] {
        assert_eq!(decode(request(), &error(rc)), Err(Error::Tpm(rc)));
    }
}

#[test]
fn policy_secret_object_and_epoch_definition_are_fixed() {
    let c = enc(Request::PolicySecretObject {
        session: session(),
        key: obj(PAK),
        auth: Password::new(&[0x50; 32]).unwrap(),
    });
    assert_eq!(c.len(), 73);
    assert_eq!(&c[6..10], &0x151u32.to_be_bytes());
    assert_eq!(&c[10..14], &PAK.to_be_bytes());
    assert_eq!(
        &c[63..],
        &[0; 10],
        "empty nonceTPM, cpHashA, policyRef; expiration 0"
    );
    let policy = [0x5c; 32];
    let c = enc(Request::NvDefineEpoch {
        index: NvIndex::new(EPOCH).unwrap(),
        auth_policy: &policy,
    });
    assert_eq!(EPOCH_ATTRIBUTES, 0x0204_0018);
    assert_eq!(c.len(), 77);
    assert_eq!(&c[6..10], &0x12au32.to_be_bytes());
    assert_eq!(&c[10..14], &0x4000_0001u32.to_be_bytes());
    assert_eq!(
        &c[14..27],
        &[0, 0, 0, 9, 0x40, 0, 0, 9, 0, 0, 0, 0, 0],
        "empty ownerAuth"
    );
    assert_eq!(&c[27..31], &[0, 0, 0, 46], "empty index auth, public size");
    assert_eq!(&c[31..41], &[1, 0, 0xb3, 0xd2, 0, 0x0b, 2, 4, 0, 0x18]);
    assert_eq!(&c[41..75], &tpm2b(&policy)[..]);
    assert_eq!(&c[75..], &[0, 8]);
    let mut out = [0u8; MAX_COMMAND];
    let command = codec::encode(
        Request::NvDefineEpoch {
            index: NvIndex::new(EPOCH).unwrap(),
            auth_policy: &policy,
        },
        &mut out,
    )
    .unwrap();
    assert!(command.is_nv_mutation());
}

#[test]
fn pak_create_and_load_use_the_fixed_template_and_decode_only_into_caller_buffers() {
    let request = || Request::CreatePak {
        parent: obj(SRK),
        auth_value: Password::new(&[0x50; 32]).unwrap(),
    };
    let c = enc(request());
    assert_eq!(c.len(), 89);
    assert_eq!(&c[6..10], &0x153u32.to_be_bytes());
    assert_eq!(&c[27..29], &[0, 36], "inSensitive: userAuth only");
    assert_eq!(&c[29..63], &tpm2b(&[0x50; 32])[..]);
    assert_eq!(&c[63..65], &[0, 0], "no sensitive data");
    let template = &pak_public(0)[..14];
    assert_eq!(&c[65..67], &[0, 16]);
    assert_eq!(&c[67..81], template);
    assert_eq!(&c[81..], &[0; 8]);
    let good = pak_created(&pak_public(0xa1));
    let mut out = [0u8; MAX_COMMAND];
    let command = codec::encode(request(), &mut out).unwrap();
    assert_eq!(command.decode(&good), Err(Error::Input), "never a Response");
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; PAK_PUBLIC]);
    assert_eq!(
        command.decode_pak(&good, &mut private, &mut public),
        Ok(126)
    );
    assert_eq!(&public[..], &pak_public(0xa1)[..]);
    let mut restricted = pak_public(0xa1);
    restricted[5] |= 0x01; // TPMA_OBJECT_RESTRICTED (bit 16, big-endian)
    let mut reserved = pak_public(0xa1);
    reserved[6] |= 0x01; // reserved bit 8
    let mut short = pak_public(0xa1);
    short[15] = 31;
    for bad in [
        pak_created(&restricted),
        pak_created(&reserved),
        pak_created(&short),
        good[..good.len() - 1].to_vec(),
        error(0x1df),
    ] {
        let (mut private, mut public) = ([0xa5u8; MAX_PRIVATE], [0xa5u8; PAK_PUBLIC]);
        assert!(command.decode_pak(&bad, &mut private, &mut public).is_err());
        assert!(private.iter().chain(public.iter()).all(|&b| b == 0xa5));
    }
    let area: [u8; PAK_PUBLIC] = pak_public(0xa1).try_into().unwrap();
    let load = |private: &'static [u8], public: &'static [u8; PAK_PUBLIC]| Request::LoadPak {
        parent: obj(SRK),
        private,
        public,
    };
    let area: &'static [u8; PAK_PUBLIC] = Box::leak(Box::new(area));
    let c = enc(load(&[0x66; MAX_PRIVATE], area));
    assert_eq!(c.len(), 79 + MAX_PRIVATE, "largest LoadPak");
    assert_eq!(&c[6..10], &0x157u32.to_be_bytes());
    assert_eq!(&c[c.len() - 50..], &tpm2b(area)[..]);
    for bad in [restricted, reserved] {
        let wrong: &'static [u8; PAK_PUBLIC] = Box::leak(Box::new(bad.try_into().unwrap()));
        assert_eq!(enc_err(load(&[0x66; 16], wrong)), Error::Protocol);
    }
    assert_eq!(enc_err(load(&[], area)), Error::Input);
    assert_eq!(enc_err(load(&[0x66; MAX_PRIVATE + 1], area)), Error::Input);
}

#[test]
fn tpm_errors_of_the_new_commands_surface_without_panic() {
    for rc in [0x2db, 0x99d, 0x14a, 0x9a2] {
        assert_eq!(decode(sign(), &error(rc)), Err(Error::Tpm(rc)));
        assert_eq!(decode(verify(), &error(rc)), Err(Error::Tpm(rc)));
    }
}

#[test]
fn every_new_response_prefix_is_refused() {
    let mut out = [0u8; MAX_COMMAND];
    let pak = codec::encode(
        Request::CreatePak {
            parent: obj(SRK),
            auth_value: Password::new(&[0x50; 32]).unwrap(),
        },
        &mut out,
    )
    .unwrap();
    let good = pak_created(&pak_public(0xa1));
    for len in 0..good.len() {
        let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; PAK_PUBLIC]);
        assert!(
            pak.decode_pak(&good[..len], &mut private, &mut public)
                .is_err(),
            "{len}"
        );
    }
    let nv = || Request::PolicyNvCounterAtMost {
        session: session(),
        index: NvIndex::new(EPOCH).unwrap(),
        bound: 1,
    };
    let good = pw_rsp(&[]);
    for len in 0..good.len() {
        assert!(decode(nv(), &good[..len]).is_err(), "PolicyNV prefix {len}");
    }
    let area: &'static [u8; PAK_PUBLIC] = Box::leak(Box::new(pak_public(1).try_into().unwrap()));
    let load = || Request::LoadPak {
        parent: obj(PAK),
        private: &[0x66; 16],
        public: area,
    };
    let mut name = vec![0, 0x0b];
    name.extend([0x77; 32]);
    let mut p = 0x8000_0002u32.to_be_bytes().to_vec();
    let mut params = tpm2b(&name);
    let mut b = (params.len() as u32).to_be_bytes().to_vec();
    b.append(&mut params);
    b.extend(PW_TAIL);
    p.extend(b);
    let good = head(codec::SESSIONS, &p);
    assert!(matches!(decode(load(), &good), Ok(Response::Object { .. })));
    for len in 0..good.len() {
        assert!(
            decode(load(), &good[..len]).is_err(),
            "LoadPak prefix {len}"
        );
    }
}

const EAO_TEMPLATE: [u8; 12] = [0, 8, 0, 0x0b, 0, 0, 4, 0x52, 0, 0, 0, 0x10];
fn eao_public(fill: u8) -> Vec<u8> {
    [&EAO_TEMPLATE[..], &tpm2b(&[fill; 32])].concat()
}
fn eao_created(public: &[u8]) -> Vec<u8> {
    let mut p = tpm2b(&[0x66; 127]);
    p.extend(tpm2b(public));
    p.extend(tpm2b(&[0x11; 40]));
    p.extend(tpm2b(&[0x22; 32]));
    p.extend([0x80, 0x21, 0x40, 0, 0, 1]);
    p.extend(tpm2b(&[0x33; 64]));
    pw_rsp(&p)
}

#[test]
fn eao_create_carries_one_fixed_data_byte_and_decodes_only_into_caller_buffers() {
    let request = || Request::CreateEao {
        parent: obj(SRK),
        auth_value: Password::new(&[0x45; 32]).unwrap(),
    };
    let c = enc(request());
    assert_eq!(c.len(), 88);
    assert_eq!(&c[6..10], &0x153u32.to_be_bytes());
    assert_eq!(&c[27..29], &[0, 37], "inSensitive: userAuth and 1 B data");
    assert_eq!(&c[29..63], &tpm2b(&[0x45; 32])[..]);
    assert_eq!(&c[63..66], &[0, 1, 0x00], "data = [0x00] (#1060 @b9b7b9f4)");
    assert_eq!(&c[66..68], &[0, 14]);
    assert_eq!(&c[68..80], &EAO_TEMPLATE);
    assert_eq!(
        &c[80..],
        &[0, 0, 0, 0, 0, 0, 0, 0],
        "empty unique, outsideInfo, PCRs"
    );
    let mut out = [0u8; MAX_COMMAND];
    let command = codec::encode(request(), &mut out).unwrap();
    let good = eao_created(&eao_public(0xc3));
    assert_eq!(command.decode(&good), Err(Error::Input), "never a Response");
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; EAO_PUBLIC]);
    assert_eq!(
        command.decode_eao(&good, &mut private, &mut public),
        Ok(127)
    );
    assert_eq!(&public[..], &eao_public(0xc3)[..]);
    let mut sign = eao_public(0xc3);
    sign[7] |= 0x20; // objectAttributes bit 5: sensitiveDataOrigin
    let mut bad = vec![
        pak_created(&pak_public(1)),
        eao_created(&sign),
        error(0x2c2),
    ];
    bad.extend((0..good.len()).map(|len| good[..len].to_vec()));
    for b in bad {
        let (mut private, mut public) = ([0xa5u8; MAX_PRIVATE], [0xa5u8; EAO_PUBLIC]);
        assert!(command.decode_eao(&b, &mut private, &mut public).is_err());
        assert!(private.iter().chain(public.iter()).all(|&b| b == 0xa5));
    }
    let area: &'static [u8; EAO_PUBLIC] = Box::leak(Box::new(eao_public(0xc3).try_into().unwrap()));
    let load = |private: &'static [u8], public: &'static [u8; EAO_PUBLIC]| Request::LoadEao {
        parent: obj(SRK),
        private,
        public,
    };
    let c = enc(load(&[0x66; MAX_PRIVATE], area));
    assert_eq!(c.len(), 77 + MAX_PRIVATE, "largest LoadEao");
    assert_eq!(&c[c.len() - 48..], &tpm2b(area)[..]);
    let wrong: &'static [u8; EAO_PUBLIC] = Box::leak(Box::new(sign.try_into().unwrap()));
    assert_eq!(enc_err(load(&[0x66; 16], wrong)), Error::Protocol);
    assert_eq!(enc_err(load(&[], area)), Error::Input);
}

/// A wrapped PAK, EAO and sealed object.
fn wrapped_areas() -> [Vec<u8>; 3] {
    let mut sealed = vec![0, 8, 0, 0x0b];
    sealed.extend(codec::SEALED_ATTRIBUTES.to_be_bytes());
    sealed.extend([&tpm2b(&[0x42; 32])[..], &[0, 0x10], &tpm2b(&[9; 32])].concat());
    let wrapped = |public: Vec<u8>| {
        let mut area = [public, 128u16.to_le_bytes().to_vec()].concat();
        area.resize(area.len() + MAX_PRIVATE, 0x66);
        area
    };
    [pak_public(1), eao_public(3), sealed].map(wrapped)
}

/// Each public area of a request must be that of its template.
#[test]
fn an_exchange_refuses_a_foreign_public_area_before_any_command() {
    let [pak, eao, sealed] = wrapped_areas();
    let two = [&pak[..], &sealed].concat();
    for (op, areas, foreign) in [
        (Op::EpochAdvance, &eao, vec![1]),
        (Op::Approve, &pak, vec![1]),
        (Op::Mark, &pak, vec![1]),
        (Op::Renew, &pak, vec![1]),
        (Op::Reapprove, &pak, vec![1]),
        (Op::Adopt, &pak, vec![1]),
        (Op::Check, &two, vec![1, pak.len() + 7]),
        (Op::Unseal, &two, vec![1, pak.len() + 7]),
    ] {
        let at = op.request_len() - areas.len() - 1;
        let mut exchange = Exchange::new(op);
        exchange.request_mut()[at..][..areas.len()].copy_from_slice(areas);
        assert_eq!(exchange.start(), Ok(()), "{op:?}");
        for byte in foreign {
            exchange.request_mut()[at + byte] ^= 0x40;
            assert!(exchange.start().is_err(), "{op:?} {byte}");
            exchange.request_mut()[at + byte] ^= 0x40;
        }
    }
}

/// The Name of the PAK: SHA-256 of the public area in `wrapped_areas`, from Python `hashlib`.
const PAK_NAME: [u8; 34] = [
    0x00, 0x0b, 0x97, 0x4b, 0x1f, 0x4e, 0xa9, 0x02, 0x95, 0xd8, 0x76, 0x11, 0xff, 0x1d, 0x90, 0x95,
    0x57, 0x6b, 0xe6, 0xd7, 0x06, 0xff, 0xaf, 0xc0, 0x3d, 0xc8, 0x9d, 0xe2, 0xf2, 0x94, 0x3f, 0x8f,
    0xfa, 0x60,
];

/// Every command of a password exchange that names an NV index, and that index. The
/// TPM accepts everything.
fn indices(op: Op, number: u8, areas: &[u8]) -> Vec<(u32, u32)> {
    let phase = if matches!(op, Op::Renew | Op::Reapprove | Op::Adopt | Op::Check) {
        RECOVERY
    } else {
        PHASES[0]
    };
    let mut exchange = Exchange::new(op);
    exchange.checked(phase);
    exchange.made(PAK_NAME, Some(number));
    fill(&mut exchange, areas, number);
    exchange.start().unwrap();
    let word = |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let (mut found, mut handle) = (Vec::new(), SRK);
    let mut out = [0; MAX_COMMAND];
    while let Some(command) = exchange.command(&mut out) {
        let command = command.unwrap();
        let bytes = command.bytes();
        let code = word(bytes, 6);
        // Where Part 3 puts the index: a handle, or `TPMS_NV_PUBLIC` at the end.
        let at = match code {
            0x122 | 0x134 | 0x14e | 0x149 => Some(14),
            0x169 => Some(10),
            0x12a => Some(bytes.len() - 46),
            _ => None,
        };
        let index = at.map(|at| word(bytes, at));
        found.extend(index.map(|index| (code, index)));
        let answer = match code {
            0x131 | 0x157 => {
                handle += 1;
                let mut name = [0x77; 34];
                name[..2].copy_from_slice(&[0, 0x0b]);
                Answer::Decoded(Response::Object {
                    handle: obj(handle - 1),
                    name,
                })
            }
            0x176 => Answer::Decoded(Response::Session {
                handle: session(),
                nonce_tpm: [0; 32],
            }),
            0x169 => {
                let mut area = index.unwrap().to_be_bytes().to_vec();
                area.extend([0, 0x0b]);
                area.extend((EPOCH_ATTRIBUTES | 1 << 29).to_be_bytes());
                area.extend([&tpm2b(&[0x44; 32])[..], &[0, 8]].concat());
                let name = [&[0, 0x0b][..], &[0x77; 32]].concat();
                let body = [tpm2b(&area), tpm2b(&name)].concat();
                Answer::Decoded(command.decode(&head(0x8001, &body)).unwrap())
            }
            0x14e => Answer::Decoded(Response::Counter(1)),
            // `VerifySignature` or `Sign` comes after the last command with an index.
            0x177 | 0x15d => Answer::Refused(0x2db),
            0x17e => Answer::Decoded(Response::Pcr {
                update_counter: 1,
                digest: phase,
            }),
            _ => Answer::Decoded(Response::Empty),
        };
        exchange.accept(answer).unwrap();
    }
    found
}
fn fill(exchange: &mut Exchange, areas: &[u8], number: u8) {
    let request = exchange.request_mut();
    let end = request.len() - 1;
    request[end] = number;
    request[end - areas.len()..end].copy_from_slice(areas);
}

#[test]
fn an_epoch_number_names_one_of_eight_indices_in_every_command() {
    let [pak, eao, sealed] = wrapped_areas();
    let two = [&pak[..], &sealed].concat();
    for (op, areas, commands) in [
        (Op::DefineEpoch, &[][..], &[0x122, 0x12a][..]),
        (Op::EpochRead, &[], &[0x169, 0x14e]),
        (Op::EpochAdvance, &eao, &[0x134]),
        (Op::Approve, &pak, &[0x169, 0x14e]),
        (Op::Unseal, &two, &[0x149]),
        (Op::Mark, &pak, &[0x14e]),
        (Op::Renew, &pak, &[0x169, 0x14e]),
        (Op::Reapprove, &pak, &[0x169, 0x14e]),
        (Op::Adopt, &pak, &[0x169, 0x14e]),
        (Op::Check, &two, &[0x169, 0x14e]),
    ] {
        for number in 0..EPOCHS {
            let index = 0x0100_B320 + u32::from(number);
            let expected: Vec<_> = commands.iter().map(|code| (*code, index)).collect();
            assert_eq!(indices(op, number, areas), expected, "{op:?} {number}");
        }
        for number in EPOCHS..=u8::MAX {
            for mut exchange in [Exchange::new(op), Exchange::keyed(op, &[])] {
                fill(&mut exchange, areas, number);
                assert_eq!(exchange.start(), Err(Error::Input), "{op:?} {number}");
            }
        }
    }
}

/// Runs a signing operation in a password exchange with these answers of the TPM.
/// Returns the command codes, and the digests that the PAK was asked to sign.
fn signed(op: Op, data: &[u8], pcr13: [u8; 32]) -> (Vec<u32>, Vec<String>, Exchange) {
    asked(op, data, pcr13, 0x0102_0304_0506_0708, None)
}
/// The same with this counter. The TPM refuses the signature or verification with number
/// `refused`. The digests include those that it verified.
fn asked(
    op: Op,
    data: &[u8],
    pcr13: [u8; 32],
    counter: u64,
    refused: Option<usize>,
) -> (Vec<u32>, Vec<String>, Exchange) {
    let mut exchange = Exchange::new(op);
    exchange.checked([7; 32]);
    run(exchange, data, pcr13, counter, refused)
}
fn run(
    mut exchange: Exchange,
    data: &[u8],
    pcr13: [u8; 32],
    counter: u64,
    refused: Option<usize>,
) -> (Vec<u32>, Vec<String>, Exchange) {
    let [pak, _, sealed] = wrapped_areas();
    let op = exchange.op();
    // `Check` signs nothing, so it has no secret in front, and it loads the sealed object.
    let (areas, at) = match op {
        Op::Check => ([&pak[..], &sealed].concat(), 0),
        _ => (pak, 32),
    };
    fill(&mut exchange, &areas, 2);
    exchange.request_mut()[at..][..data.len()].copy_from_slice(data);
    exchange.start().unwrap();
    let name = [&[0, 0x0b][..], &[0x77; 32]].concat();
    let (mut codes, mut digests, mut handle) = (Vec::new(), Vec::new(), SRK);
    let mut out = [0; MAX_COMMAND];
    while let Some(command) = exchange.command(&mut out) {
        let command = command.unwrap();
        let bytes = command.bytes();
        let code = u32::from_be_bytes(bytes[6..10].try_into().unwrap());
        codes.push(code);
        let answer = match code {
            0x17e => {
                let seven = codes.iter().filter(|code| **code == 0x17e).count() == 1;
                let digest = if seven { [7; 32] } else { pcr13 };
                Answer::Decoded(Response::Pcr {
                    update_counter: 1,
                    digest,
                })
            }
            0x169 => {
                let mut area = (EPOCH_FIRST + 2).to_be_bytes().to_vec();
                area.extend([0, 0x0b]);
                area.extend((EPOCH_ATTRIBUTES | 1 << 29).to_be_bytes());
                area.extend([&tpm2b(&[0x44; 32])[..], &[0, 8]].concat());
                let body = [tpm2b(&area), tpm2b(&name)].concat();
                Answer::Decoded(command.decode(&head(0x8001, &body)).unwrap())
            }
            0x14e => Answer::Decoded(Response::Counter(counter)),
            0x131 | 0x157 => {
                handle += 1;
                let name = name[..].try_into().unwrap();
                Answer::Decoded(Response::Object {
                    handle: obj(handle - 1),
                    name,
                })
            }
            0x15d | 0x177 if refused == Some(digests.len()) => {
                digests.push("refused".into());
                Answer::Refused(0x2db)
            }
            0x177 => {
                // The digest is the first parameter, after the handle of the key.
                digests.push(bytes[16..48].iter().map(|b| format!("{b:02x}")).collect());
                let ticket = [&[0x80, 0x22, 0x40, 0, 0, 1][..], &tpm2b(&[0x66; 32])].concat();
                Answer::Decoded(command.decode(&head(0x8001, &ticket)).unwrap())
            }
            0x15d => {
                let at = bytes.windows(2).rposition(|pair| pair == [0, 32]).unwrap() + 2;
                let hex = |digest: &[u8]| digest.iter().map(|b| format!("{b:02x}")).collect();
                digests.push(hex(&bytes[at..at + 32]));
                let mark = digests.len() as u8;
                Answer::Decoded(Response::Signature([mark; 32]))
            }
            _ => Answer::Decoded(Response::Empty),
        };
        exchange.accept(answer).unwrap();
    }
    (codes, digests, exchange)
}

/// The digests come from an independent implementation (Python `hashlib`).
#[test]
fn the_kernel_computes_what_the_pak_signs() {
    let generation = 3u32.to_le_bytes();
    let (_, digests, exchange) = signed(Op::Approve, &generation, PHASES[0]);
    let expected = [
        "74584d5045c01ad9bc60924b9d7d2bded3ceb0460dc1b6aef9ba817c80ec4706",
        "604b6ad73a873bcaf973b2e94e46c6b1414075050201b473962b73321015afac",
        "fa060989930bd614a26cea1f26a76382cff1bf15e1fc5e96c3650e4f811ef8e0",
    ];
    assert_eq!(digests, expected);
    let reply: Vec<u8> = [1, 2, 3].map(|b| [b; 32]).concat();
    assert_eq!(exchange.outcome(), Ok(&reply[..]));

    let state = [&42u64.to_le_bytes()[..], &6u64.to_le_bytes(), &[0x5d; 32]].concat();
    let (_, digests, exchange) = signed(Op::Mark, &state, PHASES[0]);
    let expected = "656f51757b53233a21720705bbefde7f9bc7eb2173134584dc881ac301adc962";
    assert_eq!(digests, [expected]);
    assert_eq!(exchange.outcome(), Ok(&reply[..32]));
}

/// Blob generation 3, and the mark of `the_kernel_computes_what_the_pak_signs`.
fn renewal(generation: u32) -> Vec<u8> {
    let state = [&42u64.to_le_bytes()[..], &6u64.to_le_bytes(), &[0x5d; 32]].concat();
    [
        &generation.to_le_bytes()[..],
        &state,
        &[0x11; 32],
        &[0x22; 32],
    ]
    .concat()
}

/// The proof of the PAK, what the TPM verifies, and only then what can be stored. The
/// digests come from Python `hashlib`.
#[test]
fn a_renewal_verifies_the_state_of_now_and_signs_only_the_next_one() {
    let (codes, digests, exchange) = signed(Op::Renew, &renewal(3), RECOVERY);
    let expected = [
        "02fd1b179e3971be372f575208482fb7a77cf9214640a16428ff70d6a9c716b7",
        "74584d5045c01ad9bc60924b9d7d2bded3ceb0460dc1b6aef9ba817c80ec4706",
        "656f51757b53233a21720705bbefde7f9bc7eb2173134584dc881ac301adc962",
        "4fc842816ae95918f721b1af06c979cf93fc90cead8083ff06395c1381c9181b",
        "f78cdefe42bc3f3a8898e9da1a9ea5b0e42de2f3151445ad22edcc8bff053101",
        "5e22c664dc3f9609fb88e6955c0be2ec3eb0ecde40c1f595b108b69f9b3471b8",
        "cb3136f09ac54c8b17b21d7ad78289e34fcd59f0cdceee3a91744a490036b77c",
    ];
    assert_eq!(digests, expected);
    let program = [
        0x17e, 0x17e, 0x169, 0x14e, 0x131, 0x157, 0x15d, 0x177, 0x177, 0x15d, 0x15d, 0x15d, 0x15d,
    ];
    assert_eq!(codes[..13], program);
    assert!(codes[13..].iter().all(|code| *code == 0x165));
    // Not the first signature: that one is only the proof.
    let reply: Vec<u8> = [4, 5, 6, 7].map(|b| [b; 32]).concat();
    assert_eq!(exchange.outcome(), Ok(&reply[..]));
}

#[test]
fn a_renewal_that_the_tpm_does_not_verify_signs_nothing_that_can_be_stored() {
    const COUNTER: u64 = 5;
    // The proof, the approval, the mark.
    for refused in 0..3 {
        let (codes, digests, exchange) =
            asked(Op::Renew, &renewal(3), RECOVERY, COUNTER, Some(refused));
        assert_eq!(digests.len(), refused + 1);
        let signs = codes.iter().filter(|code| **code == 0x15d).count();
        assert_eq!(signs, 1, "refused at {refused}");
        assert_eq!(exchange.outcome(), Err(Some(0x2db)));
        assert!(!exchange.leaked());
    }
    // Another start, and a generation or a counter that has no next one.
    let nothing = |generation, pcr13, counter, codes: usize| {
        let (sent, digests, exchange) =
            asked(Op::Renew, &renewal(generation), pcr13, counter, None);
        assert_eq!((sent.len(), digests.len()), (codes, 0));
        assert_eq!(exchange.outcome(), Err(None));
    };
    for pcr13 in [PHASES[0], PHASES[1], PHASES[2], [0; 32]] {
        nothing(3, pcr13, COUNTER, 2);
    }
    nothing(u32::MAX, RECOVERY, COUNTER, 4);
    nothing(3, RECOVERY, u64::MAX, 4);
}

/// The stored signatures are verified for the PCR 7 that the request names, and the new ones
/// are for that of now. Without a new password the generation stays. Digests as above.
#[test]
fn a_new_approval_names_the_pcr_7_of_now_and_only_a_checked_one() {
    let input =
        // Without a share: zeros for its id and its signature.
        |generation: u32, changes: u8| [&renewal(generation)[..], &[changes], &[0; 48], &[8; 32]].concat();
    let (_, renewed, _) = signed(Op::Renew, &renewal(3), RECOVERY);
    let old = "bdcab9079e21b0b3d0a0e325edc68d79114b44a97c1d70843e9e9d7753f54893";
    let same = [
        "a8611edcf3bf6fdc01d5fff4c8d8f0c84243e2df0f45be9cac77ff65258f8b71",
        "0d4779691a6b0e8f7ebaac4daaa52a02abafd560263665a074c1ebb20de1a332",
        "d07863f7095ded77ffb882b38534efd0f5a78aadb4550504904f04db1c4456f1",
    ];
    for changes in [0, 1] {
        let (codes, digests, exchange) = signed(Op::Reapprove, &input(3, changes), RECOVERY);
        let mut expected = renewed.clone();
        expected[1] = old.into();
        if changes == 0 {
            for (place, digest) in expected[3..].iter_mut().zip(same) {
                *place = digest.into();
            }
        }
        assert_eq!(digests, expected, "{changes}");
        assert_eq!(codes[6..9], [0x15d, 0x177, 0x177]);
        let reply: Vec<u8> = [4, 5, 6, 7, 0, 0, 0].map(|b| [b; 32]).concat();
        assert_eq!(exchange.outcome(), Ok(&reply[..]));
    }
    for refused in 0..3 {
        let (codes, _, exchange) = asked(Op::Reapprove, &input(3, 0), RECOVERY, 5, Some(refused));
        assert_eq!(codes.iter().filter(|code| **code == 0x15d).count(), 1);
        assert_eq!(exchange.outcome(), Err(Some(0x2db)));
    }
    // Not checked, another one checked (also the stored one), another start, and no next
    // generation or counter.
    let nothing = |checked: Option<[u8; 32]>, input: &[u8], pcr13, counter, codes: usize| {
        let mut exchange = Exchange::new(Op::Reapprove);
        if let Some(pcr7) = checked {
            exchange.checked(pcr7);
        }
        let (sent, digests, exchange) = run(exchange, input, pcr13, counter, None);
        assert_eq!((sent.len(), digests.len()), (codes, 0));
        assert_eq!(exchange.outcome(), Err(None));
    };
    let right = Some([7; 32]);
    nothing(None, &input(3, 0), RECOVERY, 5, 2);
    nothing(Some([8; 32]), &input(3, 0), RECOVERY, 5, 2);
    for pcr13 in PHASES {
        nothing(right, &input(3, 0), pcr13, 5, 2);
    }
    nothing(right, &input(u32::MAX, 1), RECOVERY, 5, 4);
    nothing(right, &input(3, 0), RECOVERY, u64::MAX, 4);

    let mut exchange = Exchange::new(Op::Reapprove);
    fill(&mut exchange, &wrapped_areas()[0], 2);
    // A new share, one that stays in a password exchange, and no change at all.
    for what in 2..=u8::MAX {
        exchange.request_mut()[32..][..input(3, what).len()].copy_from_slice(&input(3, what));
        assert_eq!(exchange.start(), Err(Error::Input), "{what}");
    }
    // No kernel can offer it.
    assert_eq!(Op::from_raw(Op::Reapprove as u64), None);
}

/// Nothing stored is verified, so it signs only with a PAK and for a number that the kernel
/// saw made in this start. The digests are those of
/// `a_renewal_verifies_the_state_of_now_and_signs_only_the_next_one`.
#[test]
fn an_account_from_another_tpm_is_signed_only_for_keys_made_in_this_start() {
    let input = |generation: u32| renewal(generation)[..52].to_vec();
    let asks = |checked: Option<[u8; 32]>, made, generation, pcr13, counter, refused| {
        let mut exchange = Exchange::new(Op::Adopt);
        if let Some(pcr7) = checked {
            exchange.checked(pcr7);
        }
        if let Some((pak, number)) = made {
            exchange.made(pak, Some(number));
        }
        run(exchange, &input(generation), pcr13, counter, refused)
    };
    let (right, made) = (Some([7; 32]), Some((PAK_NAME, 2)));
    let (_, renewed, _) = signed(Op::Renew, &renewal(3), RECOVERY);
    let counter = 0x0102_0304_0506_0708;
    let (codes, digests, exchange) = asks(right, made, 4, RECOVERY, counter, None);
    assert_eq!(digests, renewed[3..]);
    let program = [
        0x17e, 0x17e, 0x169, 0x14e, 0x131, 0x157, 0x15d, 0x15d, 0x15d, 0x15d,
    ];
    assert_eq!(codes[..10], program);
    assert!(codes[10..].iter().all(|code| *code == 0x165));
    let reply: Vec<u8> = [1, 2, 3, 4].map(|b| [b; 32]).concat();
    assert_eq!(exchange.outcome(), Ok(&reply[..]));
    assert!(!exchange.leaked());

    // `codes` counts what was sent before the end, without the commands that clean up.
    let nothing = |checked, made, pcr13, counter, codes: usize| {
        let (sent, digests, exchange) = asks(checked, made, 4, pcr13, counter, None);
        let sent = sent.iter().filter(|code| **code != 0x165).count();
        assert_eq!((sent, digests.len()), (codes, 0));
        assert_eq!(exchange.outcome(), Err(None));
        assert!(!exchange.leaked());
    };
    nothing(None, made, RECOVERY, 5, 2);
    nothing(Some([8; 32]), made, RECOVERY, 5, 2);
    for pcr13 in PHASES {
        nothing(right, made, pcr13, 5, 2);
    }
    nothing(right, made, RECOVERY, u64::MAX, 4);
    // Another PAK, another number, and nothing made. The Name that the TPM gives for the loaded
    // object is not signed, so it does not count.
    for made in [None, Some(([0x77; 34], 2)), Some((PAK_NAME, 3))] {
        nothing(right, made, RECOVERY, 5, 2);
    }
    for refused in 0..4 {
        let (_, _, exchange) = asks(right, made, 4, RECOVERY, 5, Some(refused));
        assert_eq!(exchange.outcome(), Err(Some(0x2db)));
    }
    // No kernel can offer it.
    assert_eq!(Op::from_raw(Op::Adopt as u64), None);
    // In a recovery start no index is removed: only `NV_DefineSpace` is sent.
    let mut exchange = Exchange::new(Op::DefineEpoch);
    exchange.only_new();
    fill(&mut exchange, &[], 2);
    exchange.start().unwrap();
    let mut out = [0; MAX_COMMAND];
    let command = exchange.command(&mut out).unwrap().unwrap();
    assert_eq!(command.bytes()[6..10], [0, 0, 1, 0x2a]);
    exchange.accept(Answer::Refused(0x14c)).unwrap();
    assert_eq!(exchange.outcome(), Err(Some(0x14c)));
}

/// The approvals of the next counter for the generation given, which here is the one after
/// that of `a_renewal_verifies_the_state_of_now_and_signs_only_the_next_one`. No signature.
#[test]
fn a_check_verifies_only_the_approvals_of_the_next_counter() {
    let input = |generation: u32| [&generation.to_le_bytes()[..], &[0x11; 96]].concat();
    let (codes, digests, exchange) = signed(Op::Check, &input(4), RECOVERY);
    let expected = [
        "4fc842816ae95918f721b1af06c979cf93fc90cead8083ff06395c1381c9181b",
        "f78cdefe42bc3f3a8898e9da1a9ea5b0e42de2f3151445ad22edcc8bff053101",
        "5e22c664dc3f9609fb88e6955c0be2ec3eb0ecde40c1f595b108b69f9b3471b8",
    ];
    assert_eq!(digests, expected);
    assert!(!codes.contains(&0x15d) && !codes.contains(&0x15e));
    assert_eq!(exchange.outcome(), Ok(&[][..]));
    for refused in 0..3 {
        let (_, digests, exchange) = asked(Op::Check, &input(4), RECOVERY, 5, Some(refused));
        assert_eq!(digests.len(), refused + 1);
        assert_eq!(exchange.outcome(), Err(Some(0x2db)));
        assert!(!exchange.leaked());
    }
    // An ordinary start checks the same after a change.
    let (_, digests, exchange) = signed(Op::Check, &input(4), PHASES[0]);
    assert_eq!((digests.len(), exchange.outcome()), (3, Ok(&[][..])));
    let others = [PHASES[1], PHASES[2], [0; 32]].map(|pcr13| (pcr13, 5, 2));
    for (pcr13, counter, codes) in others.into_iter().chain([(RECOVERY, u64::MAX, 4)]) {
        let (sent, digests, exchange) = asked(Op::Check, &input(4), pcr13, counter, None);
        assert_eq!((sent.len(), digests.len()), (codes, 0));
        assert_eq!(exchange.outcome(), Err(None));
    }
}

/// As the loader extends it: once, from zero.
#[test]
fn the_value_of_a_recovery_start_is_that_of_the_loader() {
    use sha2::{Digest, Sha256};
    let event = Sha256::digest(b"BARYON-RECOVERY-V1");
    let value = Sha256::new().chain_update([0; 32]).chain_update(event);
    assert_eq!(value.finalize()[..], RECOVERY);
}

/// A trial start, before and after its end, one without an extend and any other: the
/// PAK is not even loaded.
#[test]
fn nothing_is_approved_outside_an_ordinary_start() {
    let mut nearly = PHASES[0];
    nearly[31] ^= 1;
    for pcr13 in [PHASES[1], PHASES[2], RECOVERY, [0; 32], [0x5a; 32], nearly] {
        let (codes, digests, exchange) = signed(Op::Approve, &[3, 0, 0, 0], pcr13);
        assert_eq!((codes, digests), (vec![0x17e, 0x17e], vec![]));
        assert_eq!(exchange.outcome(), Err(None));
        assert!(!exchange.leaked());
    }
}

/// A refusal stands from the moment of its answer, while the flushes are still due.
#[test]
fn an_exchange_says_that_only_flushes_are_left() {
    let mut exchange = Exchange::new(Op::EpochRead);
    exchange.start().unwrap();
    assert!(!exchange.ended());
    exchange.accept(Answer::Refused(0x9a2)).unwrap();
    assert!(exchange.ended());
    assert_eq!(exchange.outcome(), Err(Some(0x9a2)));

    // Refused with the storage root key loaded: its flush is still due.
    let mut exchange = Exchange::new(Op::CreatePak);
    exchange.start().unwrap();
    let mut out = [0; MAX_COMMAND];
    let mut code = |exchange: &Exchange| {
        let command = exchange.command(&mut out)?.unwrap();
        Some(u32::from_be_bytes(
            command.bytes()[6..10].try_into().unwrap(),
        ))
    };
    assert_eq!(code(&exchange), Some(0x131));
    let name = [&[0, 0x0b][..], &[0x77; 32]].concat();
    let key = Response::Object {
        handle: obj(SRK),
        name: name[..].try_into().unwrap(),
    };
    exchange.accept(Answer::Decoded(key)).unwrap();
    assert!(!exchange.ended());
    exchange.accept(Answer::Refused(0x9a2)).unwrap();
    assert_eq!(code(&exchange), Some(0x165));
    assert!(exchange.ended());
    exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
    assert_eq!(code(&exchange), None);
    assert!(exchange.ended());
    assert_eq!(exchange.outcome(), Err(Some(0x9a2)));

    let (_, _, exchange) = signed(Op::Mark, &[0; 48], PHASES[0]);
    assert!(exchange.ended() && exchange.outcome().is_ok());
}
