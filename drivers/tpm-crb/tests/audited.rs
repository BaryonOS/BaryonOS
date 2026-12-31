//! Limits of the salted-session codecs. The bytes themselves are checked
//! against swtpm by `crates/tpm-session/tests/transcript.rs`.
use nieuw_os_tpm_crb::codec::{
    encode_audited, AuditedRead, Error, HmacSession, NvIndex, Response, MAX_COMMAND,
};

const SESSION: u32 = 0x0200_0000;

fn encode(read: AuditedRead, room: usize) -> Result<Vec<u8>, Error> {
    let session = HmacSession::new(SESSION).unwrap();
    let mut out = [0xa5; MAX_COMMAND];
    let result = encode_audited(read, session, &[7; 32], |_, _, _| [9; 32], &mut out[..room])
        .map(|command| command.bytes().to_vec());
    if result.is_err() {
        assert!(out.iter().all(|&b| b == 0xa5), "output touched on error");
    }
    result
}

#[test]
fn only_an_hmac_session_handle_is_a_session() {
    for bad in [0, 0x0300_0000, 0x8000_0000, 0x4000_0009, 0x0200_0000 - 1] {
        assert_eq!(HmacSession::new(bad), Err(Error::Input), "{bad:#x}");
    }
    assert_eq!(HmacSession::new(SESSION).unwrap().raw(), SESSION);
}

#[test]
fn reads_out_of_range_are_not_encoded() {
    let index = NvIndex::new(0x0100_B300).unwrap();
    for size in [0, 65, u16::MAX] {
        let read = AuditedRead::Nv { index, size };
        assert_eq!(encode(read, MAX_COMMAND), Err(Error::Input));
    }
    let pcr = AuditedRead::Pcr { pcr: 24 };
    assert_eq!(encode(pcr, MAX_COMMAND), Err(Error::Input));
    for read in [
        AuditedRead::Pcr { pcr: 13 },
        AuditedRead::NvPublic { index },
        AuditedRead::Nv { index, size: 64 },
    ] {
        let length = encode(read, MAX_COMMAND).unwrap().len();
        assert_eq!(encode(read, length).unwrap().len(), length);
        assert_eq!(encode(read, length - 1), Err(Error::Length));
    }
}

#[test]
fn p384_is_absent_only_after_an_empty_and_whole_list() {
    let session = HmacSession::new(SESSION).unwrap();
    let mut out = [0; MAX_COMMAND];
    let read = AuditedRead::P384;
    let command = encode_audited(read, session, &[7; 32], |_, _, _| [9; 32], &mut out).unwrap();
    let answer = |more: u8, capability: u8, curves: &[u16]| {
        let mut body = vec![more, 0, 0, 0, capability, 0, 0, 0, curves.len() as u8];
        body.extend(curves.iter().flat_map(|curve| curve.to_be_bytes()));
        let mut r = vec![0x80, 2, 0, 0, 0, (14 + body.len() + 69) as u8, 0, 0, 0, 0];
        r.extend([0, 0, 0, body.len() as u8]);
        r.extend(body);
        r.extend([0, 32]);
        r.extend([3; 32]);
        r.extend([0x81, 0, 32]);
        r.extend([4; 32]);
        command.decode(&r, |_| true)
    };
    assert_eq!(answer(0, 8, &[]), Ok(Response::Curve(false)));
    assert_eq!(answer(1, 8, &[4]), Ok(Response::Curve(true)));
    assert_eq!(answer(0, 8, &[4]), Ok(Response::Curve(true)));
    // P-521 is the first one from P-384 on.
    assert_eq!(answer(0, 8, &[5]), Ok(Response::Curve(false)));
    for (more, capability, curves) in [
        (1, 8, &[][..]),
        (2, 8, &[]),
        (0, 7, &[]),
        // A TPM that starts its list at its first curve.
        (1, 8, &[3]),
        (0, 8, &[4, 5]),
    ] {
        let got = answer(more, capability, curves);
        assert_eq!(got, Err(Error::Protocol), "{more} {capability} {curves:?}");
    }
}

#[test]
fn a_response_is_interpreted_only_after_its_hmac_is_accepted() {
    let session = HmacSession::new(SESSION).unwrap();
    let index = NvIndex::new(0x0100_B300).unwrap();
    let mut out = [0; MAX_COMMAND];
    let read = AuditedRead::Nv { index, size: 2 };
    let command = encode_audited(read, session, &[7; 32], |_, _, _| [9; 32], &mut out).unwrap();
    // TPM2B_MAX_NV_BUFFER of 2 bytes, then the trailer.
    let response = |attributes: u8| {
        let mut r = vec![
            0x80, 2, 0, 0, 0, 87, 0, 0, 0, 0, 0, 0, 0, 4, 0, 2, 1, 2, 0, 32,
        ];
        r.extend([3; 32]);
        r.extend([attributes, 0, 32]);
        r.extend([4; 32]);
        r
    };
    for attributes in [0x81, 0x83] {
        let got = command.decode(&response(attributes), |t| {
            assert_eq!((t.command_code, t.parameters), (0x14e, &[0, 2, 1, 2][..]));
            assert_eq!((t.nonce_tpm, t.hmac), (&[3; 32], &[4; 32]));
            t.attributes == attributes
        });
        assert!(matches!(got, Ok(Response::Data { len: 2, .. })));
    }
    let refused = command.decode(&response(0x81), |_| false);
    assert_eq!(refused, Err(Error::Unauthenticated));
    // Without the audit or continue attribute the caller is not even asked.
    for attributes in [0x01, 0x80, 0xa1, 0xc1] {
        let got = command.decode(&response(attributes), |_| panic!("asked"));
        assert!(matches!(got, Err(Error::Protocol | Error::Length)));
    }
    // A TPM error has no session and is reported as that error.
    let error = [0x80, 1, 0, 0, 0, 10, 0, 0, 9, 0xa2];
    let got = command.decode(&error, |_| panic!("asked"));
    assert_eq!(got, Err(Error::Tpm(0x9a2)));
}
