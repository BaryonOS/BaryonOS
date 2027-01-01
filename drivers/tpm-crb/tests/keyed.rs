//! The exchange in which the principal authorizes each command, on answers that
//! swtpm 0.10.1 gave. `crates/tpm-session/examples/exchange.rs` runs every
//! operation against a TPM.
use nieuw_os_tpm_crb::codec::{Error, Response, DIGEST, EK_POINT, MAX_COMMAND, PAK_PUBLIC};
use nieuw_os_tpm_crb::o2::{Answer, Exchange, Op, PHASES};

const OPS: [Op; 18] = [
    Op::Pcrs,
    Op::CreatePak,
    Op::CreateEao,
    Op::DefineEpoch,
    Op::EpochAdvance,
    Op::EpochRead,
    Op::Seal,
    Op::Approve,
    Op::Unseal,
    Op::Mark,
    Op::Renew,
    Op::Reapprove,
    Op::Adopt,
    Op::Check,
    Op::SealShare,
    Op::Share,
    Op::Change,
    Op::Replace,
];
const RETRY: u32 = 0x922;
/// The first answer: the point and the nonce.
const FIRST: usize = EK_POINT + DIGEST;

/// These ask again right after the start of the session; the others first send
/// commands that need no authorization.
const ASK_AGAIN: [Op; 13] = [
    Op::Pcrs,
    Op::CreatePak,
    Op::CreateEao,
    Op::DefineEpoch,
    Op::Seal,
    Op::Approve,
    Op::Renew,
    Op::Reapprove,
    Op::Adopt,
    Op::Check,
    Op::SealShare,
    Op::Change,
    Op::Replace,
];

/// The answers to `CreatePrimary` of the endorsement key and `StartAuthSession`,
/// from `crates/tpm-session/tests/sessions.txt`.
fn recorded() -> [Vec<u8>; 2] {
    let text = include_str!("keyed.txt");
    let line = |at: usize| {
        let digits = text.lines().nth(at).unwrap().as_bytes();
        let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16);
        digits.chunks(2).map(|pair| byte(pair).unwrap()).collect()
    };
    [line(0), line(1)]
}
fn sent(exchange: &Exchange) -> Vec<u8> {
    let mut out = [0; MAX_COMMAND];
    let command = exchange.command(&mut out).unwrap().unwrap();
    command.bytes().to_vec()
}
fn asked(exchange: &Exchange) -> (Vec<u8>, Vec<u8>) {
    let mut out = [0; MAX_COMMAND];
    let (_, heard, command) = exchange.question(&mut out).unwrap().unwrap();
    (heard.to_vec(), command.bytes().to_vec())
}
fn number(exchange: &Exchange) -> u64 {
    let mut out = [0; MAX_COMMAND];
    exchange.question(&mut out).unwrap().unwrap().0
}
fn answer(exchange: &mut Exchange, bytes: &[u8]) -> Result<(), Error> {
    exchange.answer(number(exchange), bytes)
}
#[test]
fn the_lockout_interval_needs_no_question_and_only_its_own_property_counts() {
    let told = |property: u8, value: u8| {
        let mut bytes = vec![0x80, 1, 0, 0, 0, 27, 0, 0, 0, 0, 1, 0, 0, 0, 6, 0, 0, 0, 1];
        bytes.extend([0, 0, 2, property, 0, 0, 0, value]);
        bytes
    };
    let mut exchange = Exchange::keyed(Op::Interval, &[]);
    assert!(!exchange.waiting());
    exchange.accept(Answer::Raw(&told(0x10, 60))).unwrap();
    assert_eq!(exchange.outcome(), Ok(&told(0x10, 60)[..]));
    let mut exchange = Exchange::keyed(Op::Interval, &[]);
    let wrong = exchange.accept(Answer::Raw(&told(0x11, 60)));
    assert_eq!(
        (wrong, exchange.outcome()),
        (Err(Error::Protocol), Err(None))
    );
}

/// Waits for the answer to its first question.
fn first(op: Op) -> Exchange {
    let mut exchange = Exchange::keyed(op, &[]);
    assert!(!exchange.waiting());
    exchange.accept(Answer::Raw(&recorded()[0])).unwrap();
    assert!(exchange.waiting());
    exchange
}
/// Waits for the answer to its second question; only the session is loaded.
fn second(op: Op) -> Exchange {
    let mut exchange = first(op);
    answer(&mut exchange, &[0x33; FIRST]).unwrap();
    exchange.accept(Answer::Raw(&recorded()[1])).unwrap();
    assert_eq!(code(&sent(&exchange)), 0x165);
    exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
    assert!(exchange.waiting());
    exchange
}
/// Every operation at its first question, and those that ask again at their second.
fn waiting() -> impl Iterator<Item = (Op, fn(Op) -> Exchange)> {
    let at_first = OPS.map(|op| (op, first as fn(Op) -> Exchange));
    let at_second = ASK_AGAIN.map(|op| (op, second as fn(Op) -> Exchange));
    at_first.into_iter().chain(at_second)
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
    for (op, at) in waiting() {
        let exchange = at(op);
        let mut out = [0; MAX_COMMAND];
        let command = exchange.command(&mut out).unwrap();
        assert_eq!(command.err(), Some(Error::Input), "{op:?}");
        assert_eq!(exchange.outcome(), Err(None));
    }
}

#[test]
fn a_question_shows_what_the_tpm_said_and_the_answer_fills_the_command() {
    let [key, start] = recorded();
    let mut exchange = first(Op::Pcrs);
    let (heard, question) = asked(&exchange);
    assert!(heard == key && code(&question) == 0x176);
    answer(&mut exchange, &[0x33; FIRST]).unwrap();
    let command = sent(&exchange);
    assert_eq!(command.len(), question.len());
    assert_eq!(command.iter().filter(|b| **b == 0x33).count(), FIRST);

    let exchange_after = second(Op::Pcrs);
    let (heard, question) = asked(&exchange_after);
    assert!(heard == start && code(&question) == 0x17e);
    let mut exchange = exchange_after;
    let bytes: Vec<u8> = (1..=2 * DIGEST as u8).collect();
    answer(&mut exchange, &bytes).unwrap();
    // Nothing else than the nonce and the HMAC changes.
    let command = sent(&exchange);
    let filled = question.iter().zip(&command).filter(|(q, c)| q != c);
    let filled: Vec<_> = filled.map(|(q, c)| (*q, *c)).collect();
    assert!(filled.iter().all(|(q, _)| *q == 0));
    assert!(filled.iter().map(|(_, c)| *c).eq(bytes));
}

#[test]
fn a_wrong_length_ends_the_exchange_and_an_answer_to_nothing_does_not() {
    // One handle is loaded at each question: the key, and then the session.
    for (op, at) in waiting() {
        let right = at(op).answer_len();
        for size in [0, right - 1, right + 1, 4 * right] {
            let mut exchange = at(op);
            assert_eq!(answer(&mut exchange, &vec![1; size]), Err(Error::Input));
            assert_eq!(flushes(&mut exchange), 1, "{op:?} {size}");
            assert_eq!(exchange.outcome(), Err(None));
        }
    }
    for op in OPS {
        let mut exchange = Exchange::keyed(op, &[]);
        assert_eq!(exchange.answer_len(), 0);
        assert_eq!(exchange.answer(0, &[]), Err(Error::Input));
        exchange.accept(Answer::Raw(&recorded()[0])).unwrap();
        exchange.abort();
        assert_eq!(flushes(&mut exchange), 1);
    }
}

/// Each question of the same kind takes the same size, so only the number tells
/// them apart.
#[test]
fn an_answer_to_another_question_changes_nothing() {
    for (op, at) in waiting() {
        let old = at(op);
        let bytes = vec![0x55; old.answer_len()];
        let mut exchange = at(op);
        assert_ne!(number(&old), number(&exchange));
        let question = asked(&exchange);
        for number in [0, number(&old), u64::MAX] {
            assert_eq!(exchange.answer(number, &bytes), Err(Error::Input));
            let mut out = [0; MAX_COMMAND];
            assert!(exchange.waiting() && exchange.command(&mut out).unwrap().is_err());
            assert!(asked(&exchange) == question);
        }
        let used = number(&exchange);
        answer(&mut exchange, &bytes).unwrap();
        // Again, while the command is under way.
        let command = sent(&exchange);
        assert_eq!(exchange.answer(used, &[0x66; FIRST]), Err(Error::Input));
        assert_eq!(sent(&exchange), command);
    }
    // The first answer does not fit the second question of the same exchange.
    let mut exchange = first(Op::Pcrs);
    let used = number(&exchange);
    answer(&mut exchange, &[0x33; FIRST]).unwrap();
    exchange.accept(Answer::Raw(&recorded()[1])).unwrap();
    exchange.accept(Answer::Decoded(Response::Empty)).unwrap();
    assert_ne!(number(&exchange), used);
}

#[test]
fn a_stop_or_a_lock_at_a_question_leaves_only_the_flushes() {
    for (op, at) in waiting() {
        let mut exchange = at(op);
        exchange.abort();
        assert_eq!(flushes(&mut exchange), 1, "{op:?}");
        let mut exchange = at(op);
        let open = number(&exchange);
        exchange.discard();
        assert!(!exchange.waiting());
        assert_eq!(exchange.answer(open, &[]), Err(Error::Input));
        assert_eq!(exchange.answer(open, &[1; FIRST]), Err(Error::Input));
        assert_eq!(flushes(&mut exchange), 1, "{op:?}");
        assert_eq!(exchange.outcome(), Err(None));

        // With the command under way there is no question either.
        let mut exchange = at(op);
        let bytes = vec![1; exchange.answer_len()];
        answer(&mut exchange, &bytes).unwrap();
        exchange.discard();
        assert!(!exchange.waiting());
    }
}

/// `TPM_RC_RETRY` says that the TPM did not start the command, so its nonce was not used.
#[test]
fn a_retry_sends_the_same_bytes_without_another_question() {
    for (op, at) in waiting() {
        let mut exchange = at(op);
        let bytes = vec![0x44; exchange.answer_len()];
        answer(&mut exchange, &bytes).unwrap();
        let command = sent(&exchange);
        exchange.accept(Answer::Refused(RETRY)).unwrap();
        assert!(!exchange.waiting());
        assert_eq!(sent(&exchange), command);
    }
}

#[test]
fn an_answer_that_is_no_answer_of_the_tpm_ends_the_exchange() {
    for (at, recorded) in recorded().iter().enumerate() {
        for size in 0..recorded.len() {
            let mut exchange = Exchange::keyed(Op::Pcrs, &[]);
            if at == 1 {
                exchange = first(Op::Pcrs);
                answer(&mut exchange, &[1; FIRST]).unwrap();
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

/// The answer to `PCR_Read` of PCR 7 and 13 in an audit session.
fn pcr_pair(pcr13: [u8; DIGEST]) -> Vec<u8> {
    let head = [
        0, 0, 0, 1, 0, 0, 0, 1, 0, 0x0b, 3, 0x80, 0x20, 0, 0, 0, 0, 2,
    ];
    let digests = [&[0, 32][..], &[7; 32], &[0, 32], &pcr13].concat();
    let parameters = [&head[..], &digests].concat();
    let session = [&[0, 32][..], &[2; 32], &[0x81, 0, 32], &[3; 32]].concat();
    let size = (parameters.len() as u32).to_be_bytes();
    let body = [&size[..], &parameters, &session].concat();
    let total = (10 + body.len() as u32).to_be_bytes();
    [&[0x80, 2][..], &total, &[0; 4], &body].concat()
}

/// The PAK is not even loaded, and the principal gets no question for a signature.
#[test]
fn nothing_is_approved_outside_an_ordinary_start() {
    let mut nearly = PHASES[0];
    nearly[31] ^= 1;
    for pcr13 in [PHASES[0], PHASES[1], PHASES[2], [0; 32], nearly] {
        let mut exchange = second(Op::Approve);
        assert_eq!(code(&asked(&exchange).1), 0x17e);
        let bytes = vec![0x33; exchange.answer_len()];
        answer(&mut exchange, &bytes).unwrap();
        exchange.accept(Answer::Raw(&pcr_pair(pcr13))).unwrap();
        if pcr13 == PHASES[0] {
            assert_eq!(code(&sent(&exchange)), 0x169);
        } else {
            assert_eq!(flushes(&mut exchange), 1);
            assert_eq!(exchange.outcome(), Err(None));
        }
    }
}

/// The operations on the share of the security keys.
const SHARE: [Op; 4] = [Op::SealShare, Op::Share, Op::Change, Op::Replace];

#[test]
fn a_share_never_passes_the_interface_in_clear_and_has_no_number_without_its_feature() {
    for op in SHARE {
        let mut exchange = Exchange::new(op);
        assert_eq!(exchange.start(), Err(Error::Input));
        assert!(exchange.command(&mut [0; MAX_COMMAND]).is_none());
        assert_eq!(exchange.outcome(), Err(None), "{op:?}");
        let named = Op::from_raw(op as u64);
        assert_eq!(named, cfg!(feature = "security-key").then_some(op));
    }
    assert_eq!(Op::from_raw(Op::Interval as u64), Some(Op::Interval));
}

#[test]
fn a_change_takes_only_the_six_changes_that_exist() {
    use nieuw_os_tpm_crb::o2::{wrapped, Change, Share, CHANGE_AT};
    let start = |op, what: u8| {
        let mut exchange = Exchange::keyed(op, &[]);
        // The request of a keyed exchange lacks the authValue.
        let (at, request) = (CHANGE_AT - DIGEST, exchange.request_mut());
        request[at] = what;
        // One byte of a private area, after an id, a signature and a public area.
        let private = at + 1 + 16 + DIGEST + PAK_PUBLIC;
        request[private] = 1;
        if op == Op::Replace {
            request[private + wrapped(PAK_PUBLIC)] = 1;
        }
        exchange.start()
    };
    for what in 0..=u8::MAX {
        // The public area of zeros is looked at only for a change that exists.
        let first = if what < 6 {
            Error::Protocol
        } else {
            Error::Input
        };
        assert_eq!(start(Op::Change, what), Err(first), "{what}");
        // A new PAK goes with a new password object, and never with the old share.
        let first = if matches!(what, 1 | 3) {
            Error::Protocol
        } else {
            Error::Input
        };
        assert_eq!(start(Op::Replace, what), Err(first), "{what}");
    }
    let raw = [Share::None, Share::New, Share::Kept]
        .map(|share| [false, true].map(|password| Change { password, share }.raw()));
    assert_eq!(raw, [[0, 1], [2, 3], [4, 5]]);
}
