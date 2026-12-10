// Keep in sync with `hayro-postscript/src/string/ascii_hex.rs`.

use crate::trivia::is_white_space_character;
use crate::util::ByteBuf;
use alloc::vec::Vec;

pub(crate) fn decode(data: &[u8]) -> Option<Vec<u8>> {
    decode_into(data)
}

pub(crate) fn decode_into<B: ByteBuf>(data: &[u8]) -> Option<B> {
    let mut has_whitespace = false;
    let mut end = data.len();

    for (idx, byte) in data.iter().enumerate() {
        has_whitespace |= is_white_space_character(*byte);

        if *byte == b'>' {
            end = idx;
            break;
        }
    }

    let data = &data[..end];
    // Fork (limits): output past `MAX_OUTPUT` is refused while decoding, before it is
    // allocated. Only the exact output size of whitespace-free input is reserved up front;
    // input with whitespace grows on demand, so padding cannot reserve memory.
    let mut len = 0_usize;
    let mut push = |decoded: &mut B, byte: u8| -> Option<()> {
        len += 1;
        (len <= crate::filter::MAX_OUTPUT).then(|| decoded.push(byte))
    };

    let mut decoded;
    if !has_whitespace {
        let size = data.len().div_ceil(2);
        if size > crate::filter::MAX_OUTPUT {
            return None;
        }
        decoded = B::with_capacity(size);
        let (chunks, remainder) = data.as_chunks::<2>();

        for &[hi, lo] in chunks {
            push(&mut decoded, decode_hex_digit(hi)? << 4 | decode_hex_digit(lo)?)?;
        }

        if let [hi] = remainder {
            push(&mut decoded, decode_hex_digit(*hi)? << 4)?;
        }
    } else {
        decoded = B::default();
        let mut iter = data.iter().copied();
        let mut read_byte = || -> Option<u8> {
            loop {
                let b = iter.next()?;
                if !is_white_space_character(b) {
                    return Some(b);
                }
            }
        };

        loop {
            match (read_byte(), read_byte()) {
                (Some(hi), Some(lo)) => {
                    push(&mut decoded, decode_hex_digit(hi)? << 4 | decode_hex_digit(lo)?)?;
                }
                (Some(hi), None) => {
                    push(&mut decoded, decode_hex_digit(hi)? << 4)?;

                    break;
                }
                (None, _) => break,
            }
        }
    }

    Some(decoded)
}

#[inline(always)]
pub(crate) fn decode_hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::filter::ascii_hex::decode;

    #[test]
    fn decode_simple() {
        let input = b"AF3E2901>";
        assert_eq!(decode(input).unwrap(), vec![0xaf, 0x3e, 0x29, 0x01]);
    }

    #[test]
    fn decode_whitespaces() {
        let input = b"AF3   E2   901>";
        assert_eq!(decode(input).unwrap(), vec![0xaf, 0x3e, 0x29, 0x01]);
    }

    #[test]
    fn decode_without_gt() {
        let input = b"AF3E2901";
        assert_eq!(decode(input).unwrap(), vec![0xaf, 0x3e, 0x29, 0x01]);
    }

    #[test]
    fn decode_with_padding() {
        let input = b"AF3E291>";
        assert_eq!(decode(input).unwrap(), vec![0xaf, 0x3e, 0x29, 0x10]);
    }
}
