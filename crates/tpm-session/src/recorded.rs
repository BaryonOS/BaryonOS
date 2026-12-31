//! Checks a recorded exchange with swtpm 0.10.1 in which commands are
//! authorized and first parameters are encrypted (made by
//! `examples/swtpm.rs`). The HMACs of the commands come from this crate.
//! Independent of it are the answers of the TPM with their HMACs, and that the
//! TPM accepted these commands: it is the judge of the key, the order of the
//! nonces, the trailing zeros and the policy rule.
use crate::{cp_hash, ek_name, name, salt, AuthValue, Key, Role};
use nieuw_os_tpm_crb::codec::Trailer;

const VALUE: [u8; 64] = [0x5c; 64];
/// CreatePrimary, StartAuthSession, and the calls of each session.
const CALLS: [usize; 2] = [3, 1];

fn auth() -> [u8; 32] {
    std::array::from_fn(|i| if i < 29 { 0xa7 } else { 0 })
}

fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes[..N].try_into().unwrap()
}

#[test]
fn the_tpm_and_this_crate_agree() {
    let lines: Vec<Vec<u8>> = include_str!("../tests/sessions.txt")
        .lines()
        .map(|l| {
            let digit = |i: usize| u8::from_str_radix(&l[i..i + 2], 16).unwrap();
            (0..l.len()).step_by(2).map(digit).collect()
        })
        .collect();
    let mut exchanges = lines.as_chunks().0.iter().map(|[c, a]| (c, a));
    let mut index = Vec::new();
    for (policy, calls) in CALLS.into_iter().enumerate() {
        let public: [u8; 170] = array(&exchanges.next().unwrap().1[20..]);
        let (salt, point) = salt::<()>([0x42; 48].into(), &public, &ek_name(&public)).unwrap();
        let (command, answer) = exchanges.next().unwrap();
        let at = command.len() - 7 - 100; // type, XOR, two hashes
        assert_eq!(command[at + 2..at + 50], point.0);
        assert_eq!(command[at + 52..at + 100], point.1);
        assert_eq!(usize::from(command[at + 100]), policy);
        let mut nonce_tpm: [u8; 32] = array(&answer[16..]);
        let key = Key::new(&salt, &nonce_tpm, &array(&command[20..]));

        for _ in 0..calls {
            let (command, answer) = exchanges.next().unwrap();
            let code = u32::from_be_bytes(array(&command[6..]));
            let define = code == 0x12a;
            let area = 10 + if define { 4 } else { 8 };
            let caller: [u8; 32] = array(&command[area + 10..]);
            let attributes = command[area + 42];
            let parameters = &command[area + 77..];
            // The owner has an empty authValue.
            let value = AuthValue::new(&auth());
            let role = match (define, policy) {
                (true, _) => Role::Value(&AuthValue::EMPTY),
                (_, 1) => Role::Policy(&value),
                _ => Role::Value(&value),
            };
            let index_name = name(&index);
            let names: &[&[u8]] = match define {
                true => &[&command[10..14]],
                false => &[&index_name, &index_name],
            };
            let hash = cp_hash(code, names, parameters);
            assert_eq!(
                key.command(role.hmac(), &hash, &caller, &nonce_tpm, attributes),
                command[area + 45..area + 77]
            );
            if attributes & 0x20 != 0 {
                let size = usize::from(parameters[1]);
                let mut sent = parameters[2..2 + size].to_vec();
                assert_ne!(sent, [&auth()[..], &VALUE][usize::from(!define)]);
                key.obfuscate(role.mask(), &caller, &nonce_tpm, &mut sent);
                assert_eq!(sent, [&auth()[..], &VALUE][usize::from(!define)]);
                if define {
                    index = parameters[2 + size + 2..].to_vec();
                } else {
                    index[6] |= 0x20; // written
                }
            }
            let (parameters, tail) = answer[14..].split_at(answer.len() - 14 - 69);
            let (nonce, mac): ([u8; 32], [u8; 32]) = (array(&tail[2..]), array(&tail[37..]));
            let trailer = Trailer {
                command_code: code,
                parameters,
                nonce_tpm: &nonce,
                attributes: tail[34],
                hmac: &mac,
            };
            assert!(key.accepts(role.hmac(), &trailer, &caller));
            nonce_tpm = nonce;
            if attributes & 0x40 != 0 {
                let mut data = parameters[2..].to_vec();
                assert_ne!(data, VALUE);
                key.obfuscate(role.mask(), &nonce_tpm, &caller, &mut data);
                assert_eq!(data, VALUE);
            }
        }
    }
    assert!(exchanges.next().is_none());
}
