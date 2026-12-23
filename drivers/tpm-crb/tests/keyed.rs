//! The exchange in which the principal authorizes each command, on answers that
//! swtpm 0.10.1 gave. `crates/tpm-session/examples/exchange.rs` runs every
//! operation against a TPM.
use nieuw_os_tpm_crb::codec::{Error, Response, DIGEST, MAX_COMMAND};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op};

const OPS: [Op; 9] = [
    Op::Pcrs,
    Op::CreatePak,
    Op::CreateEao,
    Op::DefineEpoch,
    Op::EpochAdvance,
    Op::EpochRead,
    Op::Seal,
    Op::Approve,
    Op::Unseal,
];
const RETRY: u32 = 0x922;

/// The answers to `CreatePrimary` of the endorsement key and to `StartAuthSession`
/// for an HMAC session and for a policy session.
fn recorded() -> [Vec<u8>; 3] {
    let text = include_str!("../../../crates/tpm-session/tests/sessions.txt");
    let line = |at: usize| {
        let digits = text.lines().nth(at).unwrap().as_bytes();
        let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16);
        digits.chunks(2).map(|pair| byte(pair).unwrap()).collect()
    };
    [line(1), line(3), line(13)]
}
fn sent(exchange: &Exchange) -> Vec<u8> {
    let mut out = [0; MAX_COMMAND];
    let command = exchange.command(&mut out).unwrap().unwrap();
    command.bytes().to_vec()
}
fn asked(exchange: &Exchange) -> (Vec<u8>, Vec<u8>) {
    let mut out = [0; MAX_COMMAND];
    let (heard, command) = exchange.question(&mut out).unwrap().unwrap();
    (heard.to_vec(), command.bytes().to_vec())
}
/// Waits for the answer to its first question.
fn first(op: Op) -> Exchange {
    let mut exchange = Exchange::keyed(op);
    assert!(!exchange.waiting());
    exchange.accept(Answer::Raw(&recorded()[0])).unwrap();
    assert!(exchange.waiting());
    exchange
}
/// Waits for the answer to its second question; only the session is loaded.
fn second(op: Op) -> Exchange {
    let mut exchange = first(op);
    exchange.answer(&[0x33; 3 * DIGEST]).unwrap();
    let start = &recorded()[1 + usize::from(op == Op::Unseal)];
    exchange.accept(Answer::Raw(start)).unwrap();
    assert_eq!(code(&sent(&exchange)), 0x165);
    exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
    if op == Op::DefineEpoch {
        // `GetCapability`: the index of an interrupted enrolment is there.
        let mut present = vec![0x80, 1, 0, 0, 0, 23, 0, 0, 0, 0, 0];
        present.extend([0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0xb3, 0x20]);
        exchange.accept(Answer::Raw(&present)).unwrap();
    }
    assert!(exchange.waiting());
    exchange
}
fn code(command: &[u8]) -> u32 {
    u32::from_be_bytes(command[6..10].try_into().unwrap())
}
/// Sends what is left, which must be flushes only, and counts them.
fn flushes(exchange: &mut Exchange) -> usize {
    let mut count = 0;
    while !exchange.waiting() && exchange.command(&mut [0; MAX_COMMAND]).is_some() {
        assert_eq!(code(&sent(exchange)), 0x165);
        exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
        count += 1;
    }
    assert!(!exchange.waiting());
    count
}

#[test]
fn no_authorized_command_goes_out_without_an_answer() {
    for op in OPS {
        for exchange in [first(op), second(op)] {
            let mut out = [0; MAX_COMMAND];
            let command = exchange.command(&mut out).unwrap();
            assert_eq!(command.err(), Some(Error::Input), "{op:?}");
            assert_eq!(exchange.outcome(), Err(None));
        }
    }
}

#[test]
fn a_question_shows_what_the_tpm_said_and_the_answer_fills_the_command() {
    let [key, start, _] = recorded();
    let mut exchange = first(Op::Pcrs);
    let (heard, question) = asked(&exchange);
    assert!(heard == key && code(&question) == 0x176);
    exchange.answer(&[0x33; 3 * DIGEST]).unwrap();
    let command = sent(&exchange);
    assert_eq!(command.len(), question.len());
    assert_eq!(command.iter().filter(|b| **b == 0x33).count(), 3 * DIGEST);

    let exchange_after = second(Op::Pcrs);
    let (heard, question) = asked(&exchange_after);
    assert!(heard == start && code(&question) == 0x17e);
    let mut exchange = exchange_after;
    let answer: Vec<u8> = (1..=2 * DIGEST as u8).collect();
    exchange.answer(&answer).unwrap();
    // Nothing else than the nonce and the HMAC changes.
    let command = sent(&exchange);
    let filled = question.iter().zip(&command).filter(|(q, c)| q != c);
    let filled: Vec<_> = filled.map(|(q, c)| (*q, *c)).collect();
    assert!(filled.iter().all(|(q, _)| *q == 0));
    assert!(filled.iter().map(|(_, c)| *c).eq(answer));
}

#[test]
fn a_wrong_length_or_an_answer_without_a_question_ends_the_exchange() {
    for op in OPS {
        // One handle is loaded at each question: the key, and then the session.
        for at in [first, second] {
            let right = at(op).answer_len();
            for size in [0, right - 1, right + 1, 4 * right] {
                let mut exchange = at(op);
                assert_eq!(exchange.answer(&vec![1; size]), Err(Error::Input));
                assert_eq!(flushes(&mut exchange), 1, "{op:?} {size}");
                assert_eq!(exchange.outcome(), Err(None));
            }
        }
        let mut exchange = Exchange::keyed(op);
        assert_eq!(exchange.answer_len(), 0);
        assert_eq!(exchange.answer(&[]), Err(Error::Input));
        assert_eq!(flushes(&mut exchange), 0);

        // A second answer to the same question.
        let mut exchange = first(op);
        exchange.answer(&[1; 3 * DIGEST]).unwrap();
        assert_eq!(exchange.answer(&[2; 3 * DIGEST]), Err(Error::Input));
        assert_eq!(flushes(&mut exchange), 1);
    }
}

#[test]
fn a_stop_or_a_lock_at_a_question_leaves_only_the_flushes() {
    for op in OPS {
        for at in [first, second] {
            let mut exchange = at(op);
            exchange.abort();
            assert_eq!(flushes(&mut exchange), 1, "{op:?}");
            let mut exchange = at(op);
            exchange.discard();
            exchange.abort();
            assert_eq!(flushes(&mut exchange), 1, "{op:?}");
            assert_eq!(exchange.outcome(), Err(None));
        }
    }
}

/// `TPM_RC_RETRY` says that the TPM did not start the command, so its nonce was not used.
#[test]
fn a_retry_sends_the_same_bytes_without_another_question() {
    for at in [first, second] {
        let mut exchange = at(Op::Unseal);
        let answer = vec![0x44; exchange.answer_len()];
        exchange.answer(&answer).unwrap();
        let command = sent(&exchange);
        exchange.accept(Answer::Refused(RETRY)).unwrap();
        assert!(!exchange.waiting());
        assert_eq!(sent(&exchange), command);
    }
}

#[test]
fn an_answer_that_is_no_answer_of_the_tpm_ends_the_exchange() {
    for (at, recorded) in recorded()[..2].iter().enumerate() {
        for size in 0..recorded.len() {
            let mut exchange = Exchange::keyed(Op::Pcrs);
            if at == 1 {
                exchange = first(Op::Pcrs);
                exchange.answer(&[1; 3 * DIGEST]).unwrap();
            }
            assert!(exchange.accept(Answer::Raw(&recorded[..size])).is_err());
            assert_eq!(flushes(&mut exchange), at);
        }
    }
}

#[test]
fn a_password_exchange_asks_nothing() {
    for op in OPS {
        let exchange = Exchange::new(op);
        assert!(!exchange.waiting() && exchange.question(&mut [0; MAX_COMMAND]).is_none());
    }
}
