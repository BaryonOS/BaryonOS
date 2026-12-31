//! O2 (B #564 c7581921528) host tests: trial/policy, SRK, seal, load and
//! unseal codecs. Golden bytes follow TPM 2.0 Part 3 layouts; they prove
//! encoding and decoding only. Acceptance by swtpm is a separate step.
use nieuw_os_tpm_crb::codec::{
    self, refusal, Error, ObjectHandle, Password, PolicySession, Property, Refusal, Request,
    Response, DIGEST, MAX_COMMAND, MAX_PRIVATE, MAX_PROPERTIES, MAX_SEALED, SEALED_ATTRIBUTES,
    SEALED_PUBLIC,
};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op};

const SRK: u32 = 0x8000_0000;
const ITEM: u32 = 0x8000_0001;
const PW_TAIL: [u8; 5] = [0, 0, 1, 0, 0];

fn session() -> PolicySession {
    PolicySession::new(0x0300_0000, 32).unwrap()
}
fn obj(v: u32) -> ObjectHandle {
    ObjectHandle::new(v).unwrap()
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
    let mut out = [0xa5u8; MAX_COMMAND];
    let e = codec::encode(request, &mut out)
        .err()
        .expect("encode accepted");
    assert!(out.iter().all(|&b| b == 0xa5), "output touched on error");
    e
}
fn head(tag: u16, cc: u32, body: &[u8]) -> Vec<u8> {
    let mut v = tag.to_be_bytes().to_vec();
    v.extend_from_slice(&((10 + body.len()) as u32).to_be_bytes());
    v.extend_from_slice(&cc.to_be_bytes());
    v.extend_from_slice(body);
    v
}
fn tpm2b(data: &[u8]) -> Vec<u8> {
    let mut v = (data.len() as u16).to_be_bytes().to_vec();
    v.extend_from_slice(data);
    v
}
/// Session response with `handle` (if any) before parameterSize.
fn rsp_h(handle: Option<u32>, params: &[u8], trailer: &[u8]) -> Vec<u8> {
    let mut b = handle.map_or(Vec::new(), |h| h.to_be_bytes().to_vec());
    b.extend_from_slice(&(params.len() as u32).to_be_bytes());
    b.extend_from_slice(params);
    b.extend_from_slice(trailer);
    head(codec::SESSIONS, 0, &b)
}
fn policy_tail() -> Vec<u8> {
    let mut t = vec![0, 32];
    t.extend_from_slice(&[0x5a; 32]);
    t.extend_from_slice(&[0, 0, 0]);
    t
}
fn decode(request: Request<'_>, response: &[u8]) -> Result<Response, Error> {
    let mut out = [0u8; MAX_COMMAND];
    codec::encode(request, &mut out).unwrap().decode(response)
}
fn truncations_fail<'a>(request: impl Fn() -> Request<'a>, good: &[u8]) {
    assert!(decode(request(), good).is_ok());
    for len in 0..good.len() {
        assert!(decode(request(), &good[..len]).is_err(), "prefix {len}");
        if len >= 6 {
            let mut p = good[..len].to_vec();
            p[2..6].copy_from_slice(&(len as u32).to_be_bytes());
            assert!(decode(request(), &p).is_err(), "resized prefix {len}");
        }
    }
}
/// TCG SRK template (TPMT_PUBLIC) with the given unique coordinates.
fn srk_public(x: u8, y: u8) -> Vec<u8> {
    let mut v = vec![
        0x00, 0x23, 0x00, 0x0b, 0x00, 0x03, 0x04, 0x72, 0x00, 0x00, 0x00, 0x06, 0x00, 0x80, 0x00,
        0x43, 0x00, 0x10, 0x00, 0x03, 0x00, 0x10,
    ];
    v.extend_from_slice(&tpm2b(&[x; 32]));
    v.extend_from_slice(&tpm2b(&[y; 32]));
    v
}
fn sealed_public(policy: &[u8; DIGEST], unique: Option<u8>) -> Vec<u8> {
    let mut v = vec![0x00, 0x08, 0x00, 0x0b];
    v.extend_from_slice(&SEALED_ATTRIBUTES.to_be_bytes());
    v.extend_from_slice(&tpm2b(policy));
    v.extend_from_slice(&[0x00, 0x10]);
    v.extend_from_slice(&tpm2b(&unique.map_or(Vec::new(), |u| vec![u; 32])));
    v
}
/// creationData, creationHash and an owner creation ticket.
fn creation_tail() -> Vec<u8> {
    let mut v = tpm2b(&[0x11; 40]);
    v.extend_from_slice(&tpm2b(&[0x22; 32]));
    v.extend_from_slice(&[0x80, 0x21, 0x40, 0, 0, 1]);
    v.extend_from_slice(&tpm2b(&[0x33; 32]));
    v
}
fn name(fill: u8) -> Vec<u8> {
    let mut n = vec![0x00, 0x0b];
    n.extend_from_slice(&[fill; 32]);
    tpm2b(&n)
}

#[test]
fn trial_session_and_policy_commands_golden_bytes() {
    let nonce = [7u8; 16];
    let c = enc(Request::StartTrialSession {
        nonce_caller: &nonce,
    });
    assert_eq!(c.len(), 43);
    assert_eq!(c[38], 0x03, "TPM_SE_TRIAL");
    let s = 0x0300_0000u32.to_be_bytes();
    // PCRs {7, 13}: select bytes 0x80, 0x20, 0x00.
    let sel = [0, 0, 0, 1, 0x00, 0x0b, 3, 0x80, 0x20, 0x00];
    let mut body = s.to_vec();
    body.extend_from_slice(&[0, 0]);
    body.extend_from_slice(&sel);
    let live = Request::PolicyPcrSet {
        session: session(),
        pcrs: 1 << 7 | 1 << 13,
        digest: None,
    };
    assert_eq!(enc(live), head(codec::NO_SESSIONS, 0x17f, &body));
    let d = [0x44u8; 32];
    let mut body = s.to_vec();
    body.extend_from_slice(&tpm2b(&d));
    body.extend_from_slice(&sel);
    let trial = Request::PolicyPcrSet {
        session: session(),
        pcrs: 1 << 7 | 1 << 13,
        digest: Some(&d),
    };
    assert_eq!(enc(trial), head(codec::NO_SESSIONS, 0x17f, &body));
    for pcrs in [0, 1 << 24, u32::MAX] {
        let r = Request::PolicyPcrSet {
            session: session(),
            pcrs,
            digest: None,
        };
        assert_eq!(enc_err(r), Error::Input);
    }
    let auth_value = enc(Request::PolicyAuthValue { session: session() });
    assert_eq!(auth_value, head(codec::NO_SESSIONS, 0x16b, &s));
    let password = enc(Request::PolicyPassword { session: session() });
    assert_eq!(password, head(codec::NO_SESSIONS, 0x18c, &s));
    let branches = [[0xaau8; 32], [0xbb; 32]];
    let mut body = s.to_vec();
    body.extend_from_slice(&2u32.to_be_bytes());
    body.extend_from_slice(&tpm2b(&branches[0]));
    body.extend_from_slice(&tpm2b(&branches[1]));
    let or = Request::PolicyOr {
        session: session(),
        branches: &branches,
    };
    assert_eq!(enc(or), head(codec::NO_SESSIONS, 0x171, &body));
    let many = [[0u8; 32]; 9];
    for n in [0, 1, 9] {
        let r = Request::PolicyOr {
            session: session(),
            branches: &many[..n],
        };
        assert_eq!(enc_err(r), Error::Input);
    }
    let eight = Request::PolicyOr {
        session: session(),
        branches: &many[..8],
    };
    assert_eq!(enc(eight).len(), 290);
}

#[test]
fn policy_get_digest_decodes_exactly_one_digest() {
    let req = || Request::PolicyGetDigest { session: session() };
    let s = 0x0300_0000u32.to_be_bytes();
    assert_eq!(enc(req()), head(codec::NO_SESSIONS, 0x189, &s));
    let good = head(codec::NO_SESSIONS, 0, &tpm2b(&[0x5c; 32]));
    assert_eq!(decode(req(), &good), Ok(Response::PolicyDigest([0x5c; 32])));
    truncations_fail(req, &good);
    let short = head(codec::NO_SESSIONS, 0, &tpm2b(&[0x5c; 20]));
    assert_eq!(decode(req(), &short), Err(Error::Length));
}

#[test]
fn create_srk_sends_the_tcg_template_and_checks_the_returned_public() {
    let owner = [9u8; 4];
    let req = || Request::CreateSrk {
        owner_auth: Password::new(&owner).unwrap(),
    };
    let c = enc(req());
    assert_eq!(c.len(), 135);
    assert_eq!(&c[10..14], &0x4000_0001u32.to_be_bytes());
    // inSensitive: size 4, empty userAuth, empty data.
    assert_eq!(&c[31..37], &[0, 4, 0, 0, 0, 0]);
    assert_eq!(&c[37..39], &[0, 90]);
    assert_eq!(&c[39..129], &srk_public(0, 0)[..]);
    // Empty outsideInfo and creationPCR.
    assert_eq!(&c[129..], &[0, 0, 0, 0, 0, 0]);
    let mut params = tpm2b(&srk_public(0xa1, 0xb2));
    params.extend_from_slice(&creation_tail());
    params.extend_from_slice(&name(0x77));
    let good = rsp_h(Some(SRK), &params, &PW_TAIL);
    let mut n = [0x77u8; 34];
    n[..2].copy_from_slice(&[0, 0x0b]);
    assert_eq!(
        decode(req(), &good),
        Ok(Response::Object {
            handle: obj(SRK),
            name: n
        })
    );
    truncations_fail(req, &good);
    // A persistent (non-transient) handle, a changed attribute or a missing
    // creation ticket is refused.
    let mut bad = good.clone();
    bad[10] = 0x81;
    assert_eq!(decode(req(), &bad), Err(Error::Protocol));
    let mut bad = good.clone();
    bad[18 + 2 + 7] ^= 0x40; // SRK attributes: userWithAuth
    assert_eq!(decode(req(), &bad), Err(Error::Protocol));
    let mut params = tpm2b(&srk_public(0xa1, 0xb2));
    params.extend_from_slice(&name(0x77));
    assert!(decode(req(), &rsp_h(Some(SRK), &params, &PW_TAIL)).is_err());
    // The ticket HMAC uses the TPM's context hash: swtpm 0.10.1 sends 64 B
    // (SHA-512). Empty and longer than 64 B are refused.
    for (len, ok) in [(64, true), (0, false), (65, false)] {
        let mut params = tpm2b(&srk_public(0xa1, 0xb2));
        params.extend_from_slice(&tpm2b(&[0x11; 40]));
        params.extend_from_slice(&tpm2b(&[0x22; 32]));
        params.extend_from_slice(&[0x80, 0x21, 0x40, 0, 0, 1]);
        params.extend_from_slice(&tpm2b(&vec![0x33; len]));
        params.extend_from_slice(&name(0x77));
        let r = decode(req(), &rsp_h(Some(SRK), &params, &PW_TAIL));
        assert_eq!(r.is_ok(), ok, "ticket digest {len} B");
    }
}

#[test]
fn create_sealed_round_trips_through_decode_create_only() {
    let auth_value = [0x31u8; 32];
    let policy = [0x42u8; 32];
    let secret = [0x53u8; 32];
    let req = || Request::CreateSealed {
        parent: obj(SRK),
        auth_value: &auth_value,
        auth_policy: &policy,
        data: &secret,
    };
    let c = enc(req());
    assert_eq!(c.len(), 151);
    assert_eq!(&c[10..14], &SRK.to_be_bytes());
    // Empty parent authValue (password session), then inSensitive.
    assert_eq!(&c[27..29], &[0, 68]);
    assert_eq!(&c[29..63], &tpm2b(&auth_value)[..]);
    assert_eq!(&c[63..97], &tpm2b(&secret)[..]);
    assert_eq!(&c[97..99], &[0, 46]);
    assert_eq!(&c[99..145], &sealed_public(&policy, None)[..]);
    assert_eq!(&c[145..], &[0, 0, 0, 0, 0, 0]);
    let wrapped = [0x66u8; 150];
    let mut params = tpm2b(&wrapped);
    params.extend_from_slice(&tpm2b(&sealed_public(&policy, Some(0x99))));
    params.extend_from_slice(&creation_tail());
    let good = rsp_h(None, &params, &PW_TAIL);
    let mut out = [0u8; MAX_COMMAND];
    let cmd = codec::encode(req(), &mut out).unwrap();
    assert_eq!(cmd.decode(&good), Err(Error::Input), "never a Response");
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; SEALED_PUBLIC]);
    assert_eq!(cmd.decode_create(&good, &mut private, &mut public), Ok(150));
    assert_eq!(&private[..150], &wrapped[..]);
    assert_eq!(&public[..], &sealed_public(&policy, Some(0x99))[..]);
    // Wrong policy, empty unique, oversized private and truncation: refused
    // and nothing written.
    let bad_public = |p: Vec<u8>| {
        let mut params = tpm2b(&wrapped);
        params.extend_from_slice(&tpm2b(&p));
        params.extend_from_slice(&creation_tail());
        rsp_h(None, &params, &PW_TAIL)
    };
    let mut oversize = tpm2b(&[0u8; MAX_PRIVATE + 1]);
    oversize.extend_from_slice(&tpm2b(&sealed_public(&policy, Some(1))));
    oversize.extend_from_slice(&creation_tail());
    let cases = [
        bad_public(sealed_public(&[0x43; 32], Some(1))),
        bad_public(sealed_public(&policy, None)),
        rsp_h(None, &oversize, &PW_TAIL),
        good[..good.len() - 1].to_vec(),
    ];
    for bad in cases {
        let (mut private, mut public) = ([0xa5u8; MAX_PRIVATE], [0xa5u8; SEALED_PUBLIC]);
        assert!(cmd.decode_create(&bad, &mut private, &mut public).is_err());
        assert!(private.iter().chain(&public).all(|&b| b == 0xa5));
    }
    for n in [0, MAX_SEALED + 1] {
        let data = [0u8; MAX_SEALED + 1];
        let r = Request::CreateSealed {
            parent: obj(SRK),
            auth_value: &auth_value,
            auth_policy: &policy,
            data: &data[..n],
        };
        assert_eq!(enc_err(r), Error::Input);
    }
}

#[test]
fn load_sealed_checks_lengths_and_the_stored_public_header() {
    let public: [u8; SEALED_PUBLIC] = sealed_public(&[0x42; 32], Some(0x99)).try_into().unwrap();
    let private = [0x66u8; MAX_PRIVATE];
    let req = || Request::LoadSealed {
        parent: obj(SRK),
        private: &private,
        public: &public,
    };
    let c = enc(req());
    assert_eq!(c.len(), 109 + MAX_PRIVATE);
    assert_eq!(&c[27..29], &(MAX_PRIVATE as u16).to_be_bytes());
    assert_eq!(&c[c.len() - 80..], &tpm2b(&public)[..]);
    let good = rsp_h(Some(ITEM), &name(0x12), &PW_TAIL);
    assert!(matches!(
        decode(req(), &good),
        Ok(Response::Object { handle, .. }) if handle == obj(ITEM)
    ));
    truncations_fail(req, &good);
    for n in [0, MAX_PRIVATE + 1] {
        let long = [0u8; MAX_PRIVATE + 1];
        let r = Request::LoadSealed {
            parent: obj(SRK),
            private: &long[..n],
            public: &public,
        };
        assert_eq!(enc_err(r), Error::Input);
    }
    // A stored public area with userWithAuth set (or any other header
    // change) is refused before it reaches the TPM.
    for at in [1, 3, 7, 9, 43, 45] {
        let mut p = public;
        p[at] ^= 0x40;
        let r = Request::LoadSealed {
            parent: obj(SRK),
            private: &private[..10],
            public: &p,
        };
        assert_eq!(enc_err(r), Error::Input, "byte {at}");
    }
    // The TPM's integrity refusal of a tampered blob surfaces as Integrity.
    // TPM_RC_INTEGRITY is a format-one error. The low six bits alone are insufficient.
    assert_eq!(refusal(0x01f), Refusal::Other);
    assert_eq!(refusal(0x09f), Refusal::Integrity);
    let rc = 0x1df; // TPM_RC_INTEGRITY + RC_P + RC_1
    let refused = head(codec::NO_SESSIONS, rc, &[]);
    assert_eq!(decode(req(), &refused), Err(Error::Tpm(rc)));
    assert_eq!(refusal(rc), Refusal::Integrity);
}

#[test]
fn unseal_carries_the_auth_value_and_decodes_only_into_a_caller_buffer() {
    let auth_value = [0x31u8; 32];
    let req = || Request::Unseal {
        item: obj(ITEM),
        session: session(),
        auth_value: &auth_value,
    };
    let mut body = ITEM.to_be_bytes().to_vec();
    body.extend_from_slice(&41u32.to_be_bytes());
    body.extend_from_slice(&0x0300_0000u32.to_be_bytes());
    body.extend_from_slice(&[0, 0, 0]); // empty nonce, continueSession clear
    body.extend_from_slice(&tpm2b(&auth_value));
    assert_eq!(enc(req()), head(codec::SESSIONS, 0x15e, &body));
    let secret = [0x53u8; 32];
    let good = rsp_h(None, &tpm2b(&secret), &policy_tail());
    let mut out = [0u8; MAX_COMMAND];
    let cmd = codec::encode(req(), &mut out).unwrap();
    assert_eq!(cmd.decode(&good), Err(Error::Input), "never a Response");
    let mut plain = [0u8; MAX_SEALED];
    assert_eq!(cmd.decode_unsealed(&good, &mut plain), Ok(32));
    assert_eq!(&plain[..32], &secret[..]);
    // A password trailer, a truncation or a trailing byte is refused.
    let pw_trailer = rsp_h(None, &tpm2b(&secret), &PW_TAIL);
    let mut long = good.clone();
    let n = long.len();
    long[2..6].copy_from_slice(&((n + 1) as u32).to_be_bytes());
    long.push(0);
    for bad in [good[..n - 1].to_vec(), pw_trailer, long] {
        let mut plain = [0xa5u8; MAX_SEALED];
        assert!(cmd.decode_unsealed(&bad, &mut plain).is_err());
        assert!(plain.iter().all(|&b| b == 0xa5));
    }
    // decode_unsealed answers only Unseal; decode_create only CreateSealed.
    let mut other = [0u8; MAX_COMMAND];
    let flush = codec::encode(Request::FlushObject { handle: obj(ITEM) }, &mut other).unwrap();
    let expected = head(codec::NO_SESSIONS, 0x165, &ITEM.to_be_bytes());
    assert_eq!(flush.bytes(), &expected[..]);
    assert_eq!(flush.decode_unsealed(&good, &mut plain), Err(Error::Input));
    let (mut private, mut public) = ([0u8; MAX_PRIVATE], [0u8; SEALED_PUBLIC]);
    assert_eq!(
        cmd.decode_create(&good, &mut private, &mut public),
        Err(Error::Input)
    );
}

#[test]
fn unseal_refusals_map_to_auth_fail_lockout_and_policy_fail() {
    let auth_value = [0u8; 32];
    let req = || Request::Unseal {
        item: obj(ITEM),
        session: session(),
        auth_value: &auth_value,
    };
    let mut out = [0u8; MAX_COMMAND];
    let cmd = codec::encode(req(), &mut out).unwrap();
    for (rc, kind) in [
        (0x98e, Refusal::AuthFail),   // TPM_RC_AUTH_FAIL, session 1
        (0x921, Refusal::Lockout),    // TPM_RC_LOCKOUT
        (0x99D, Refusal::PolicyFail), // TPM_RC_POLICY_FAIL, session 1
        (0x999, Refusal::Other),      // 0x19 is no TPM 2.0 format-one code
        (0x101, Refusal::Other),      // TPM_RC_FAILURE
    ] {
        let mut plain = [0xa5u8; MAX_SEALED];
        let response = head(codec::NO_SESSIONS, rc, &[]);
        assert_eq!(
            cmd.decode_unsealed(&response, &mut plain),
            Err(Error::Tpm(rc))
        );
        assert!(plain.iter().all(|&b| b == 0xa5));
        assert_eq!(refusal(rc), kind);
    }
    assert!(ObjectHandle::new(0x8100_0001).is_err());
    assert!(ObjectHandle::new(0x0300_0000).is_err());
}

/// An unseal with its three objects and its session loaded.
fn loaded_exchange() -> Exchange {
    let mut exchange = Exchange::new(Op::Unseal);
    for handle in SRK..SRK + 3 {
        let name = name(1)[2..].try_into().unwrap();
        let handle = obj(handle);
        exchange
            .accept(Answer::Decoded(Response::Object { handle, name }))
            .unwrap();
    }
    exchange
        .accept(Answer::Decoded(Response::Session {
            handle: session(),
            nonce_tpm: [0; DIGEST],
        }))
        .unwrap();
    exchange
}
/// Sends what is left, which must be flushes only, and returns the handles.
fn flushed(exchange: &mut Exchange) -> Vec<u32> {
    let mut handles = Vec::new();
    let mut out = [0; MAX_COMMAND];
    while let Some(command) = exchange.command(&mut out) {
        let command = command.unwrap();
        assert_eq!(command.bytes()[6..10], 0x165u32.to_be_bytes());
        handles.push(u32::from_be_bytes(
            command.bytes()[10..14].try_into().unwrap(),
        ));
        exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
    }
    handles
}

#[test]
fn exchange_has_an_outcome_only_after_a_successful_end() {
    let pcr = || {
        Answer::Decoded(Response::Pcr {
            update_counter: 0,
            digest: [7; DIGEST],
        })
    };
    let mut exchange = Exchange::new(Op::Pcrs);
    assert_eq!(exchange.outcome(), Err(None));
    exchange.accept(pcr()).unwrap();
    assert_eq!(exchange.outcome(), Err(None));
    exchange.accept(pcr()).unwrap();
    assert_eq!(exchange.outcome(), Ok(&[7; 2 * DIGEST][..]));

    let mut exchange = Exchange::new(Op::Pcrs);
    exchange.accept(Answer::Refused(0x101)).unwrap();
    assert_eq!(exchange.outcome(), Err(Some(0x101)));
}

#[test]
fn the_lockout_interval_is_one_question_and_no_other_property_counts() {
    let answer = |property, value, count| {
        let mut values = [Property::default(); MAX_PROPERTIES];
        values[0] = Property { property, value };
        Answer::Decoded(Response::Properties {
            more: true,
            count,
            values,
        })
    };
    let mut exchange = Exchange::new(Op::Interval);
    let mut out = [0; MAX_COMMAND];
    let command = exchange.command(&mut out).unwrap().unwrap();
    // TPM2_GetCapability, TPM_CAP_TPM_PROPERTIES, TPM_PT_LOCKOUT_INTERVAL, one.
    let expected = [
        0x80, 1, 0, 0, 0, 22, 0, 0, 1, 0x7a, 0, 0, 0, 6, 0, 0, 2, 0x10, 0, 0, 0, 1,
    ];
    assert_eq!(command.bytes(), expected);
    exchange.accept(answer(0x210, 7200, 1)).unwrap();
    assert_eq!(exchange.outcome(), Ok(&7200u32.to_le_bytes()[..]));
    assert!(exchange.command(&mut out).is_none());
    for (property, count) in [(0x211, 1), (0x210, 0), (0x210, 2)] {
        let mut exchange = Exchange::new(Op::Interval);
        let wrong = exchange.accept(answer(property, 7200, count));
        assert_eq!(wrong, Err(Error::Protocol));
        assert_eq!(exchange.outcome(), Err(None));
    }
}

#[test]
fn aborted_exchange_yields_the_remaining_flushes_and_no_reply() {
    let mut exchange = loaded_exchange();
    let wrong = Answer::Decoded(Response::Counter(0));
    assert_eq!(exchange.accept(wrong), Err(Error::Protocol));
    assert_eq!(exchange.outcome(), Err(None));
    assert_eq!(flushed(&mut exchange), [0x0300_0000, SRK, SRK + 1, SRK + 2]);
    assert_eq!(exchange.outcome(), Err(None));

    // A second abort drops no flush that was never sent.
    let mut exchange = loaded_exchange();
    exchange.abort();
    exchange.abort();
    assert_eq!(flushed(&mut exchange), [0x0300_0000, SRK, SRK + 1, SRK + 2]);
    assert_eq!(exchange.outcome(), Err(None));

    // A flush with an unusable answer is not sent again; one that the TPM
    // refuses, because it was carried out before, is dropped as well.
    let mut exchange = loaded_exchange();
    exchange.abort();
    let wrong = Answer::Decoded(Response::Counter(0));
    assert_eq!(exchange.accept(wrong), Err(Error::Protocol));
    exchange.accept(Answer::Refused(0x18b)).unwrap();
    assert_eq!(flushed(&mut exchange), [SRK + 1, SRK + 2]);
    assert_eq!(exchange.outcome(), Err(None));
}

/// Only these answers name a handle; a lock in the meantime changes nothing.
#[test]
fn a_command_that_loads_is_known_until_its_answer() {
    let mut exchange = Exchange::new(Op::Unseal);
    for handle in SRK..SRK + 3 {
        assert!(exchange.loading());
        let name = name(1)[2..].try_into().unwrap();
        let handle = obj(handle);
        exchange
            .accept(Answer::Decoded(Response::Object { handle, name }))
            .unwrap();
    }
    assert!(exchange.loading());
    exchange.discard();
    assert!(exchange.loading());
    let mut exchange = loaded_exchange();
    assert!(!exchange.loading());
    exchange.abort();
    assert!(!exchange.loading() && !exchange.leaked());
}

#[test]
fn a_program_that_used_its_repetitions_leaves_those_of_the_flushes() {
    let mut exchange = loaded_exchange();
    // A hundred repetitions, and then the outcome of the program.
    for _ in 0..101 {
        exchange.accept(Answer::Refused(0x922)).unwrap();
    }
    // The first flush.
    exchange.accept(Answer::Refused(0x922)).unwrap();
    assert!(!exchange.leaked());
    assert_eq!(flushed(&mut exchange).len(), 4);
    assert!(!exchange.leaked());
}

#[test]
fn what_cannot_be_flushed_is_a_leak() {
    let wrong = || Answer::Decoded(Response::Counter(0));
    // The answer to CreatePrimary, unusable: its handle is unknown.
    let mut exchange = Exchange::new(Op::Seal);
    assert_eq!(exchange.accept(wrong()), Err(Error::Protocol));
    assert!(exchange.leaked());
    // The answer to a policy command names no handle.
    let mut exchange = loaded_exchange();
    assert_eq!(exchange.accept(wrong()), Err(Error::Protocol));
    assert!(!exchange.leaked());
    // The answer to a flush, unusable.
    assert_eq!(exchange.accept(wrong()), Err(Error::Protocol));
    assert!(exchange.leaked());
    // A refused CreatePrimary loaded nothing.
    let mut exchange = Exchange::new(Op::Seal);
    exchange.accept(Answer::Refused(0x902)).unwrap();
    assert!(!exchange.leaked());

    // A flush that the TPM refuses: at once, or after every repetition.
    for (rc, answers, leaked) in [
        (0x18b, 1, false),
        (0x1cb, 1, false),
        (0x101, 1, true),
        (0x908, 101, true),
        (0x90a, 101, true),
        (0x920, 101, true),
        (0x922, 101, true),
    ] {
        let mut exchange = loaded_exchange();
        exchange.abort();
        for _ in 0..answers {
            assert!(!exchange.leaked());
            exchange.accept(Answer::Refused(rc)).unwrap();
        }
        assert_eq!(exchange.leaked(), leaked, "{rc:#x}");
        assert_eq!(flushed(&mut exchange), [SRK, SRK + 1, SRK + 2], "{rc:#x}");
    }
}

#[test]
fn a_refused_flush_leaves_the_result_of_the_program() {
    let mut exchange = Exchange::new(Op::EpochAdvance);
    for handle in [SRK, SRK + 1] {
        let name = name(1)[2..].try_into().unwrap();
        let handle = obj(handle);
        exchange
            .accept(Answer::Decoded(Response::Object { handle, name }))
            .unwrap();
    }
    let session = Response::Session {
        handle: session(),
        nonce_tpm: [0; DIGEST],
    };
    for response in [session, Response::Empty, Response::Empty, Response::Empty] {
        exchange.accept(Answer::Decoded(response)).unwrap();
    }
    assert_eq!(
        exchange.outcome(),
        Err(None),
        "the objects are still loaded"
    );
    exchange.accept(Answer::Refused(0x1cb)).unwrap();
    assert_eq!(flushed(&mut exchange), [SRK + 1]);
    assert_eq!(exchange.outcome(), Ok(&[][..]));
}
