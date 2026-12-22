//! Routing only. Require authenticated directory validation before displaying any part.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Project,
    Transfer,
    Unsupported,
}

pub const MAX_BYTES: usize = 64_896;
const SIGNATURE: &[u8; 8] = b"BYUF\r\n\x1a\n";

/// Any project or transfer, supported or not. The first eight bytes suffice.
pub fn is_project(bytes: &[u8]) -> bool {
    bytes.starts_with(SIGNATURE)
}

pub fn identify(bytes: &[u8]) -> Option<Kind> {
    if !is_project(bytes) {
        return None;
    }
    let n = bytes.len();
    if !(2048..=MAX_BYTES).contains(&n)
        || !n.is_multiple_of(512)
        || &bytes[8..12] != b"PRV1"
        || bytes[12] > 1
        || !(1..=6).contains(&bytes[13])
        || bytes[14..16] != [0; 2]
        || bytes[32 + 72 * usize::from(bytes[13])..512]
            .iter()
            .any(|b| *b != 0)
    {
        return Some(Kind::Unsupported);
    }
    if n.is_multiple_of(5120)
        && bytes[12..14] == [0, 1]
        && &bytes[n / 10 * 8 - 512..][..8] == b"BYUF1.1S"
    {
        return Some(Kind::Transfer);
    }
    if &bytes[n - 512..][..8] == b"BYUFCMT1" {
        Some(Kind::Project)
    } else {
        Some(Kind::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_signature_and_supported_layout_are_required() {
        assert_eq!(identify(b"BYUF notes"), None);
        let mut b = [0; 5120];
        b[..12].copy_from_slice(b"BYUF\r\n\x1a\nPRV1");
        b[13] = 1;
        for n in 8..b.len() {
            assert_eq!(identify(&b[..n]), Some(Kind::Unsupported));
        }
        b[3584..3592].copy_from_slice(b"BYUF1.1S");
        assert_eq!(identify(&b), Some(Kind::Transfer));
        b[14] = 1;
        assert_eq!(identify(&b), Some(Kind::Unsupported));
    }
}
