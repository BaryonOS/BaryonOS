//! Commands and answers against bytes that an independent implementation made (the Python package `fido2` 2.3.0),
//! and every damaged form of the answers.

use ctap_core::{cbor, message::*};

const NAME: &str = "baryon-os:sign-in";
const PLATFORM: Point = Point {
    x: [0x11; 32],
    y: [0x22; 32],
};

const TOKEN_9: &str = "06a60102020903a50102033818200121582011111111111111111111111111111111111111111111111111111111111111112258202222222222222222222222222222222222222222222222222222222222222222065820555555555555555555555555555555555555555555555555555555555555555509020a71626172796f6e2d6f733a7369676e2d696e";
const TOKEN_5: &str = "06a40101020503a50102033818200121582011111111111111111111111111111111111111111111111111111111111111112258202222222222222222222222222222222222222222222222222222222222222222065055555555555555555555555555555555";
const MAKE: &str = "01a7015820666666666666666666666666666666666666666666666666666666666666666602a162696471626172796f6e2d6f733a7369676e2d696e03a1626964582077777777777777777777777777777777777777777777777777777777777777770481a263616c672664747970656a7075626c69632d6b657906a26b6372656450726f74656374026b686d61632d736563726574f508582088888888888888888888888888888888888888888888888888888888888888880902";
const SECRET: &str = "02a60171626172796f6e2d6f733a7369676e2d696e02582066666666666666666666666666666666666666666666666666666666666666660381a26269645864000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f6061626364747970656a7075626c69632d6b657904a16b686d61632d736563726574a401a50102033818200121582011111111111111111111111111111111111111111111111111111111111111112258202222222222222222222222222222222222222222222222222222222222222222025830999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999999035820aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa040206582088888888888888888888888888888888888888888888888888888888888888880702";
const RECOGNISE: &str = "02a40171626172796f6e2d6f733a7369676e2d696e02582066666666666666666666666666666666666666666666666666666666666666660381a26269645864000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f6061626364747970656a7075626c69632d6b657905a1627570f4";
const INFO: &str = "00ac0183665532465f5632684649444f5f325f30684649444f5f325f3102836b6372656450726f746563746b686d61632d7365637265746c6c61726765426c6f624b657903500101010101010101010101010101010104a562726bf5627570f564706c6174f469636c69656e7450696ef56e70696e557641757468546f6b656ef5051905000682020107080818800a81a263616c672664747970656a7075626c69632d6b65790cf40d0413a1644649444f01";
const AGREEMENT: &str = "00a101a50102033818200121582011111111111111111111111111111111111111111111111111111111111111112258202222222222222222222222222222222222222222222222222222222222222222";
const MADE: &str = "00a301667061636b65640259010307f0228da32078b096e230d4d844fb4b629c6ec3e316e04b93102a1250704e7ac500000007010101010101010101010101010101010064000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f60616263a501020326200121582033333333333333333333333333333333333333333333333333333333333333332258204444444444444444444444444444444444444444444444444444444444444444a26b6372656450726f74656374026b686d61632d736563726574f503a363616c672663736967584605050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505050505637835638159012c060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606060606";
const ASSERTED: &str = "00a301a26269645864000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f6061626364747970656a7075626c69632d6b657902586407f0228da32078b096e230d4d844fb4b629c6ec3e316e04b93102a1250704e7a8500000008a16b686d61632d7365637265745830bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb0358470707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707070707";

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

fn credential() -> Vec<u8> {
    (0..100).collect()
}

/// Replaces the only occurrence of `from`.
fn changed(answer: &str, from: &str, to: &str) -> Vec<u8> {
    assert_eq!(answer.matches(from).count(), 1, "{from}");
    bytes(&answer.replace(from, to))
}

#[test]
fn commands_equal_those_of_another_implementation() {
    let sent = |request: Result<Request, Error>| request.unwrap().as_bytes().to_vec();
    assert_eq!(sent(get_info()), [4]);
    assert_eq!(sent(get_pin_retries()), [6, 0xa1, 2, 1]);
    assert_eq!(
        sent(get_key_agreement(PinProtocol::Two)),
        [6, 0xa2, 1, 2, 2, 2]
    );
    let scope = Some((Permission::GetAssertion, NAME));
    assert_eq!(
        sent(get_pin_token(
            PinProtocol::Two,
            &PLATFORM,
            &[0x55; 32],
            scope
        )),
        bytes(TOKEN_9)
    );
    assert_eq!(
        sent(get_pin_token(
            PinProtocol::One,
            &PLATFORM,
            &[0x55; 16],
            None
        )),
        bytes(TOKEN_5)
    );
    let proof = PinProof {
        protocol: PinProtocol::Two,
        mac: &[0x88; 32],
    };
    assert_eq!(
        sent(make_credential(NAME, &[0x66; 32], &[0x77; 32], true, proof)),
        bytes(MAKE)
    );
    let salts = Salts {
        protocol: PinProtocol::Two,
        platform: &PLATFORM,
        encrypted: &[0x99; 48],
        mac: &[0xaa; 32],
    };
    let secret = Assertion::Secret {
        salts,
        proof: Some(proof),
    };
    assert_eq!(
        sent(get_assertion(NAME, &[0x66; 32], &credential(), secret)),
        bytes(SECRET)
    );
    assert_eq!(
        sent(get_assertion(
            NAME,
            &[0x66; 32],
            &credential(),
            Assertion::Recognise
        )),
        bytes(RECOGNISE)
    );
}

#[test]
fn commands_refuse_lengths_that_the_protocol_does_not_have() {
    let refused = |request: Result<Request, Error>| request.err() == Some(Error::Value);
    assert!(refused(get_pin_token(
        PinProtocol::Two,
        &PLATFORM,
        &[0; 16],
        None
    )));
    let short = PinProof {
        protocol: PinProtocol::Two,
        mac: &[0; 16],
    };
    assert!(refused(make_credential(
        NAME, &[0; 32], &[0; 32], true, short
    )));
    for id in [0, MAX_CREDENTIAL_ID + 1] {
        let id = vec![0; id];
        assert!(refused(get_assertion(
            NAME,
            &[0; 32],
            &id,
            Assertion::Recognise
        )));
    }
    let salts = Salts {
        protocol: PinProtocol::Two,
        platform: &PLATFORM,
        encrypted: &[0; 32],
        mac: &[0; 32],
    };
    let kind = Assertion::Secret { salts, proof: None };
    assert!(refused(get_assertion(NAME, &[0; 32], &[1], kind)));
    // The largest request fits in what every key accepts; a name without a limit does not.
    let salts = Salts {
        encrypted: &[0; 80],
        ..salts
    };
    let proof = Some(PinProof {
        protocol: PinProtocol::Two,
        mac: &[0; 32],
    });
    let kind = Assertion::Secret { salts, proof };
    let id = [0; MAX_CREDENTIAL_ID];
    assert!(get_assertion(NAME, &[0; 32], &id, kind).is_ok());
    assert!(refused(get_assertion(
        &"x".repeat(1024),
        &[0; 32],
        &id,
        kind
    )));
}

#[test]
fn what_a_key_says_about_itself() {
    let answer = bytes(INFO);
    let info = Info::read(&answer).unwrap();
    assert_eq!(
        info,
        Info {
            ctap2: true,
            hmac_secret: true,
            cred_protect: true,
            client_pin: Some(true),
            pin_uv_auth_token: true,
            no_pin_for_credentials: false,
            pin_change_forced: false,
            protocol_one: true,
            protocol_two: true,
        }
    );
    assert_eq!(info.protocol(), Some(PinProtocol::Two));
    // Only the older protocol, and nothing else.
    let old = Info::read(b"\0\xa1\x01\x81\x66U2F_V2").unwrap();
    assert_eq!(old, Info::default());
    assert_eq!(old.protocol(), None);
    assert_eq!(Info::read(&[0, 0xa0]), Err(Error::Missing));
}

#[test]
fn retries_agreement_and_token() {
    let retries = |body: &[u8]| PinRetries::read(&[&[0], body].concat());
    assert_eq!(
        retries(&[0xa2, 3, 5, 4, 0xf5]),
        Ok(PinRetries {
            left: 5,
            reinsert: true
        })
    );
    assert_eq!(
        retries(&[0xa1, 3, 0]),
        Ok(PinRetries {
            left: 0,
            reinsert: false
        })
    );
    assert_eq!(retries(&[0xa1, 3, 9]), Err(Error::Value));
    assert_eq!(retries(&[0xa1, 4, 0xf5]), Err(Error::Missing));
    assert_eq!(
        PinRetries::read(&[status::PIN_NOT_SET]),
        Err(Error::Status(0x35))
    );
    assert_eq!(PinRetries::read(&[]), Err(Error::Empty));

    assert_eq!(read_key_agreement(&bytes(AGREEMENT)), Ok(PLATFORM));
    // Another curve, another algorithm, and a coordinate that is one byte short.
    for (from, to) in [
        ("20012158", "20022158"),
        ("0338182001", "0338192001"),
        ("215820", "21581f"),
    ] {
        assert!(read_key_agreement(&changed(AGREEMENT, from, to)).is_err());
    }

    let token = |length: usize| {
        let mut answer = vec![0, 0xa1, 2, 0x58, length as u8];
        answer.resize(5 + length, 7);
        answer
    };
    for (protocol, length, accepted) in [
        (PinProtocol::Two, 48, true),
        (PinProtocol::Two, 32, false),
        (PinProtocol::One, 32, true),
        (PinProtocol::One, 48, false),
        (PinProtocol::One, 24, false),
    ] {
        let answer = token(length);
        assert_eq!(
            read_pin_token(&answer, protocol).is_ok(),
            accepted,
            "{protocol:?} {length}"
        );
    }
}

#[test]
fn a_new_credential() {
    let answer = bytes(MADE);
    let made = Made::read(&answer).unwrap();
    assert_eq!(made.credential, credential());
    assert_eq!(
        (made.public_key.x, made.public_key.y),
        ([0x33; 32], [0x44; 32])
    );
    assert!(made.hmac_secret && made.data.touched && made.data.verified);
    assert_eq!(made.protect, Some(2));

    // The longest id that fits in a key slot, and one byte more.
    let raw = made.data.raw;
    for (length, accepted) in [(MAX_CREDENTIAL_ID, true), (MAX_CREDENTIAL_ID + 1, false)] {
        let mut data = raw[..53].to_vec();
        data.extend((length as u16).to_be_bytes());
        data.extend(vec![5; length]);
        data.extend(&raw[155..]);
        let mut answer = vec![0; 600];
        let mut writer = cbor::Writer::new(&mut answer[1..]);
        writer.map(1).unsigned(2).bytes(&data);
        let end = writer.finish().unwrap();
        let made = Made::read(&answer[..=end]);
        assert_eq!(
            made.map(|made| made.credential.len()).ok(),
            accepted.then_some(length)
        );
    }

    // The lengths of the bytes around stay right, so only the changed field is wrong.
    let id = "006400010203";
    assert_eq!(
        Made::read(&changed(MADE, id, "000000010203")),
        Err(Error::Value)
    );
    assert_eq!(
        Made::read(&changed(MADE, id, "010000010203")),
        Err(Error::Value)
    );
    assert!(Made::read(&changed(MADE, id, "006300010203")).is_err());
    // A key for RSA, and flags without a credential or without extensions while the bytes are there.
    assert_eq!(
        Made::read(&changed(MADE, "01020326", "01030326")),
        Err(Error::Value)
    );
    assert_eq!(
        Made::read(&changed(MADE, "c500000007", "8500000007")),
        Err(Error::Missing)
    );
    assert_eq!(
        Made::read(&changed(MADE, "c500000007", "4500000007")),
        Err(Error::Value)
    );
    assert_eq!(
        Made::read(&changed(MADE, "6f7465637402", "6f7465637404")),
        Err(Error::Value)
    );
}

#[test]
fn an_answer_with_the_secret() {
    let answer = bytes(ASSERTED);
    let read = |credential: &[u8], salts| Asserted::read(&answer, credential, salts).map(drop);
    let asserted = Asserted::read(&answer, &credential(), Some(48)).unwrap();
    assert_eq!(asserted.secret, Some(&[0xbb; 48][..]));
    assert_eq!(asserted.signature, [7; 71]);
    assert!(asserted.data.touched && asserted.data.verified);
    assert!(answer
        .windows(asserted.data.raw.len())
        .any(|part| part == asserted.data.raw));

    assert_eq!(read(&[1; 100], Some(48)), Err(Error::Value));
    // Half the secret, and a secret that nobody asked for.
    assert_eq!(read(&credential(), Some(80)), Err(Error::Value));
    assert_eq!(read(&credential(), None), Err(Error::Value));
    // No extensions, with the bytes still there.
    assert_eq!(
        Asserted::read(
            &changed(ASSERTED, "8500000008", "0500000008"),
            &credential(),
            Some(48)
        ),
        Err(Error::Value)
    );
    let flags = |flags: &str| {
        let answer = changed(ASSERTED, "8500000008", &format!("{flags}00000008"));
        Asserted::read(&answer, &credential(), Some(48)).map(|asserted| asserted.data.copyable)
    };
    assert_eq!(flags("85"), Ok(false));
    assert_eq!(flags("8d"), Ok(true));
    assert_eq!(flags("9d"), Ok(true));
    // Copied, and yet not to be copied.
    assert_eq!(flags("95"), Err(Error::Value));
    // A new credential, which only a registration gives.
    assert_eq!(flags("c5"), Err(Error::Value));
    // Another type, or no id.
    for (from, to) in [
        ("6b6579025864", "6b6578025864"),
        ("a262696458", "a262696558"),
    ] {
        let answer = changed(ASSERTED, from, to);
        let read = Asserted::read(&answer, &credential(), Some(48));
        assert_eq!(read.map(drop), Err(Error::Value));
    }
}

#[test]
fn an_answer_without_the_secret() {
    // {2: data without extensions, 3: signature}
    let mut answer = vec![0, 0xa2, 2, 0x58, 37];
    answer.extend([9; 32]);
    answer.extend([0, 0, 0, 0, 0, 3, 0x41, 7]);
    let asserted = Asserted::read(&answer, &[1], None).unwrap();
    assert!(!asserted.data.touched && !asserted.data.verified);
    assert_eq!(asserted.data.name_hash, &[9; 32]);
    assert_eq!(Asserted::read(&answer, &[1], Some(48)), Err(Error::Missing));
}

/// Reads one answer in every way there is.
fn read_all(answer: &[u8]) {
    let _ = Info::read(answer);
    let _ = PinRetries::read(answer);
    let _ = read_key_agreement(answer);
    let _ = read_pin_token(answer, PinProtocol::Two);
    let _ = Made::read(answer);
    let _ = Asserted::read(answer, &credential(), Some(48));
}

#[test]
fn damaged_answers_never_pass_as_a_shorter_one_and_never_panic() {
    for (index, hex) in [INFO, AGREEMENT, MADE, ASSERTED].into_iter().enumerate() {
        let whole = bytes(hex);
        let accepted = |answer: &[u8]| match index {
            0 => Info::read(answer).is_ok(),
            1 => read_key_agreement(answer).is_ok(),
            2 => Made::read(answer).is_ok(),
            _ => Asserted::read(answer, &credential(), Some(48)).is_ok(),
        };
        assert!(accepted(&whole));
        for end in 0..whole.len() {
            assert!(!accepted(&whole[..end]), "{index} {end}");
        }
        let mut longer = whole.clone();
        longer.push(0);
        assert!(!accepted(&longer));
        for at in 0..whole.len() {
            for bit in 0..8 {
                let mut answer = whole.clone();
                answer[at] ^= 1 << bit;
                read_all(&answer);
            }
        }
    }
}

#[test]
fn the_reader_refuses_what_the_standard_forbids() {
    use cbor::Error::*;
    for (input, expected) in [
        (&[0x18, 23][..], NotCanonical),
        (&[0x19, 0, 255], NotCanonical),
        (&[0x1a, 0, 0, 255, 255], NotCanonical),
        (&[0x1b, 0, 0, 0, 0, 255, 255, 255, 255], NotCanonical),
        // Without an end, and reserved forms.
        (&[0x5f, 0x41, 1, 0xff], NotCanonical),
        (&[0x9f, 0xff], NotCanonical),
        (&[0x1c], NotCanonical),
        // A tag, a half float, null and undefined.
        (&[0xc0, 0], Unsupported),
        (&[0xf9, 0, 0], Unsupported),
        (&[0xf6], Unsupported),
        (&[0xf7], Unsupported),
        // Repeated, out of order, and a list as key.
        (&[0xa2, 1, 0, 1, 0], Keys),
        (&[0xa2, 2, 0, 1, 0], Keys),
        (&[0xa2, 0x61, b'b', 0, 0x61, b'a', 0], Keys),
        (&[0xa2, 0x62, b'a', b'a', 0, 0x61, b'b', 0], Keys),
        (&[0xa1, 0x80, 0], Keys),
        (&[0x61, 0xff], Utf8),
        (&[], Truncated),
        (&[0x42, 1], Truncated),
        // The largest lengths and counts.
        (&[0x5b, 255, 255, 255, 255, 255, 255, 255, 255], Truncated),
        (&[0x9b, 255, 255, 255, 255, 255, 255, 255, 255], Truncated),
        (&[0xbb, 255, 255, 255, 255, 255, 255, 255, 255], Truncated),
        (&[0x81, 0x81, 0x81, 0x81, 0x80], Depth),
        (&[0, 0], Trailing),
    ] {
        assert_eq!(cbor::single(input).err(), Some(expected), "{input:02x?}");
    }
    assert!(cbor::single(&[0x81, 0x81, 0x81, 0x80]).is_ok());
    // Numbers before text, short text before long text.
    assert!(cbor::single(&[0xa4, 1, 0, 0x20, 0, 0x61, b'b', 0, 0x62, b'a', b'a', 0]).is_ok());
}

#[test]
fn numbers_survive_writing_and_reading() {
    for value in [
        0,
        23,
        24,
        255,
        256,
        65535,
        65536,
        0xffff_ffff,
        1 << 32,
        u64::MAX,
    ] {
        let mut buffer = [0; 9];
        let mut writer = cbor::Writer::new(&mut buffer);
        writer.unsigned(value);
        let length = writer.finish().unwrap();
        assert_eq!(
            cbor::single(&buffer[..length]).unwrap().unsigned(),
            Ok(value)
        );
        let mut writer = cbor::Writer::new(&mut buffer[..length - 1]);
        writer.unsigned(value);
        assert_eq!(writer.finish(), None);
    }
}
