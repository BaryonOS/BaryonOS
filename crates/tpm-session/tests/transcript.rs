//! `transcript.txt` is one complete exchange with swtpm 0.10.1, written by
//! `examples/swtpm.rs` with fixed TEST entropy. Replaying it checks every
//! command byte, and so KDFe, KDFa and the command HMACs, against an
//! independent TPM implementation; changing it checks what is refused.
use nieuw_os_tpm_crb::codec::{EkKind, EkPublic, Error as Codec, NvIndex, MAX_RESPONSE};
use tpm_session::{create_ek, ek_name, identify, EkName, Error, ENTROPY, SECRET};

const EXCHANGES: usize = 9;
/// Exchange numbers.
const CREATE: usize = 0;
const PCR: usize = 2;
const WRITTEN_PUBLIC: usize = 3;
const WRITTEN: usize = 4;
const UNWRITTEN: usize = 6;
/// End of the EK public area in the `CreatePrimary` response. The creation
/// data, ticket and Name after it are not used.
const PUBLIC: std::ops::Range<usize> = 20..190;
/// nonceTPM, attributes and HMAC with their sizes.
const TRAILER: usize = 69;

type Exchange = (Vec<u8>, Vec<u8>);

fn transcript() -> Vec<Exchange> {
    let bytes = |line: &str| -> Vec<u8> {
        (0..line.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&line[at..at + 2], 16).unwrap())
            .collect()
    };
    let lines: Vec<_> = include_str!("transcript.txt").lines().map(bytes).collect();
    let all: Vec<_> = lines
        .chunks(2)
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect();
    assert_eq!(all.len(), EXCHANGES);
    all
}

fn enrolled(all: &[Exchange]) -> EkName {
    ek_name(&EkPublic::new(&all[CREATE].1[PUBLIC]).unwrap())
}

/// Run the recorded sequence. A command that differs from the recorded one
/// gets TPM_RC_FAILURE. Returns the result and the commands sent.
fn replay(all: &[Exchange], enrolled: &EkName) -> (Result<(), Error<()>>, Vec<Vec<u8>>) {
    let mut sent = Vec::new();
    let mut submit = |command: &[u8], out: &mut [u8; MAX_RESPONSE]| -> Result<usize, ()> {
        let known = all.iter().find(|(known, _)| known == command);
        let failure = [0x80, 1, 0, 0, 0, 10, 0, 0, 1, 1].to_vec();
        let answer = known.map_or(&failure, |(_, answer)| answer);
        sent.push(command.to_vec());
        out[..answer.len()].copy_from_slice(answer);
        Ok(answer.len())
    };
    let result = identify(&mut submit, &mut [0x42; ENTROPY], enrolled, 13, |s| {
        s.index(NvIndex::new(0x0100_B3E0).unwrap())?;
        s.index(NvIndex::new(0x0100_B3E1).unwrap())
    });
    (result.map(drop), sent)
}

#[test]
fn the_recorded_exchange_replays_byte_for_byte() {
    let all = transcript();
    let (result, sent) = replay(&all, &enrolled(&all));
    assert_eq!(result, Ok(()));
    let recorded: Vec<_> = all.into_iter().map(|(command, _)| command).collect();
    assert_eq!(sent, recorded);
}

#[test]
fn every_changed_byte_of_an_authenticated_response_is_refused() {
    let all = transcript();
    let enrolled = enrolled(&all);
    for exchange in [PCR, WRITTEN, UNWRITTEN] {
        let length = all[exchange].1.len();
        // The parameters, nonce, attributes and HMAC; the sizes between them
        // and the header fail earlier, as a malformed response.
        let sizes = [length - 69, length - 68, length - 34, length - 33];
        for at in 0..length {
            let mut bad = all.clone();
            bad[exchange].1[at] ^= 1;
            let (result, sent) = replay(&bad, &enrolled);
            let malformed = at < 14 || sizes.contains(&at) || at == length - TRAILER + 34;
            match result {
                Err(Error::Proof) => assert!(!malformed, "{exchange} byte {at}"),
                Err(Error::Tpm(_)) => assert!(malformed, "{exchange} byte {at}"),
                other => panic!("{exchange} byte {at}: {other:?}"),
            }
            // The session and the EK are flushed whatever happened.
            let flushed = &sent[sent.len() - 2..];
            assert_eq!(flushed, [all[7].0.clone(), all[8].0.clone()]);
        }
    }
}

#[test]
fn an_answer_to_another_command_is_refused() {
    let all = transcript();
    let enrolled = enrolled(&all);
    // Same length and command, but an older answer: the caller nonce differs.
    let mut bad = all.clone();
    bad[WRITTEN].1 = all[PCR].1.clone();
    assert_eq!(replay(&bad, &enrolled).0, Err(Error::Proof));
    bad[WRITTEN].1 = all[UNWRITTEN].1.clone();
    assert_eq!(replay(&bad, &enrolled).0, Err(Error::Proof));
}

#[test]
fn an_unauthenticated_step_cannot_change_the_result() {
    let all = transcript();
    let enrolled = enrolled(&all);
    // Another public area is another key.
    for at in PUBLIC {
        let mut bad = all.clone();
        bad[CREATE].1[at] ^= 1;
        let (result, _) = replay(&bad, &enrolled);
        assert!(
            matches!(result, Err(Error::OtherKey | Error::Tpm(Codec::Protocol))),
            "byte {at}: {result:?}"
        );
    }
    // The first NV_ReadPublic only names the index: a wrong Name or area ends
    // in a refusal, here or by the TPM.
    for at in 0..all[WRITTEN_PUBLIC].1.len() {
        let mut bad = all.clone();
        bad[WRITTEN_PUBLIC].1[at] ^= 1;
        assert!(replay(&bad, &enrolled).0.is_err(), "byte {at}");
    }
}

#[test]
fn entropy_that_is_no_scalar_is_refused_without_a_session() {
    let all = transcript();
    for bad in [[0; ENTROPY], [0xff; ENTROPY]] {
        let mut entropy = bad;
        let mut sent = 0;
        let mut submit = |command: &[u8], out: &mut [u8; MAX_RESPONSE]| -> Result<usize, ()> {
            sent += 1;
            let known = all.iter().find(|(known, _)| known == command).unwrap();
            out[..known.1.len()].copy_from_slice(&known.1);
            Ok(known.1.len())
        };
        let result = identify(&mut submit, &mut entropy, &enrolled(&all), 13, |_| Ok(()));
        assert_eq!(result, Err(Error::Entropy));
        assert_eq!((entropy, sent), ([0; ENTROPY], 2)); // create, flush
    }
}

/// What `create_ek` makes of one answer.
fn created(answer: &[u8]) -> Error<()> {
    let mut submit = |_: &[u8], out: &mut [u8; MAX_RESPONSE]| -> Result<usize, ()> {
        out[..answer.len()].copy_from_slice(answer);
        Ok(answer.len())
    };
    create_ek(&mut submit, EkKind::P384).unwrap_err()
}

/// `p256.txt` is what swtpm 0.10.1 answered to template L-2.
#[test]
fn a_p256_key_is_no_endorsement_key() {
    let line = include_str!("p256.txt").trim_end().as_bytes();
    let digit = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    let answer: Vec<u8> = line.chunks(2).map(digit).collect();
    assert_eq!(created(&answer), Error::Tpm(Codec::Protocol));
}

#[test]
fn a_tpm_without_the_curve_is_told_apart_from_a_failure() {
    let refused = |rc: u32| created(&[&[0x80, 1, 0, 0, 0, 10][..], &rc.to_be_bytes()].concat());
    // TPM_RC_CURVE, HASH, VALUE and SYMMETRIC for the second parameter, the template.
    for rc in [0x2e6, 0x2c3, 0x2c4, 0x2d6] {
        assert_eq!(refused(rc), Error::NoTemplate, "{rc:x}");
    }
    // A failure, a retry, a wrong endorsement password, and the other parameters.
    for rc in [0x101, 0x922, 0x9a2, 0x1c4, 0x3c4, 0x284, 0xac4] {
        assert_eq!(refused(rc), Error::Tpm(Codec::Tpm(rc)), "{rc:x}");
    }
}

/// Only the last 32 bytes of the entropy, the nonce, leave in the clear.
#[test]
fn no_byte_run_of_the_ephemeral_secret_is_sent() {
    let all = transcript();
    let mut sent = Vec::new();
    let mut submit = |command: &[u8], out: &mut [u8; MAX_RESPONSE]| -> Result<usize, ()> {
        sent.push(command.to_vec());
        if sent.len() > 1 {
            return Err(());
        }
        out[..all[CREATE].1.len()].copy_from_slice(&all[CREATE].1);
        Ok(all[CREATE].1.len())
    };
    let entropy: [u8; ENTROPY] = std::array::from_fn(|at| at as u8 + 1);
    let result = identify(
        &mut submit,
        &mut entropy.clone(),
        &enrolled(&all),
        13,
        |_| Ok(()),
    );
    assert!(result.is_err());
    let has = |part: &[u8]| sent[1].windows(part.len()).any(|run| run == part);
    assert!(has(&entropy[SECRET..]));
    assert!(!entropy[..SECRET].windows(8).any(has));
}
