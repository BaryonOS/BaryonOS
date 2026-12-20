//! Shortened systematic RS(10,8) in parity-check form over GF(256), polynomial 0x11d.
//! Each column at the same byte offset across the ten lanes is one codeword.
use super::*;
type Page = [u8; PAGE];
fn double(x: u8) -> u8 {
    (x << 1) ^ if x & 128 != 0 { 0x1d } else { 0 }
}
pub(super) fn width(s: &impl Storage) -> Result<u64> {
    let n = s.extent()?;
    check(n >= 10 * P && n.is_multiple_of(10 * P))?;
    Ok(n / 10)
}
fn sums(lanes: &[Page]) -> [Page; 2] {
    let mut p = [0; PAGE];
    let mut q = [0; PAGE];
    for d in lanes[..8].iter().rev() {
        for i in 0..PAGE {
            p[i] ^= d[i];
            q[i] = double(q[i]) ^ d[i];
        }
    }
    [p, q]
}
pub(super) fn encode(s: &mut impl Storage, w: u64) -> Result<()> {
    let mut pages = vec![[0; PAGE]; 8];
    for at in (0..w).step_by(PAGE) {
        for (i, d) in pages.iter_mut().enumerate() {
            s.read(at + i as u64 * w, d)?;
        }
        let [p, q] = sums(&pages);
        s.write(at + 8 * w, &p)?;
        s.write(at + 9 * w, &q)?;
    }
    Ok(())
}
pub(super) fn check_or_repair(
    s: &mut impl Storage,
    mut dest: Option<&mut dyn Storage>,
) -> Result<()> {
    let w = width(s)?;
    let mut pages = vec![[0; PAGE]; 10];
    for at in (0..w).step_by(PAGE) {
        for (i, d) in pages.iter_mut().enumerate() {
            s.read(at + i as u64 * w, d)?;
        }
        let [p, q] = sums(&pages);
        for j in 0..PAGE {
            let a = p[j] ^ pages[8][j];
            let b = q[j] ^ pages[9][j];
            if a == 0 && b == 0 {
                continue;
            }
            if dest.is_none() {
                return Err(Error::Integrity);
            }
            if a == 0 {
                pages[9][j] ^= b;
            } else if b == 0 {
                pages[8][j] ^= a;
            } else {
                let mut v = a;
                let mut i = 0;
                while v != b && i < 8 {
                    v = double(v);
                    i += 1;
                }
                if i == 8 {
                    return Err(Error::Integrity);
                }
                pages[i][j] ^= a;
            }
        }
        if let Some(out) = dest.as_deref_mut() {
            for (i, d) in pages.iter().enumerate() {
                out.write(at + i as u64 * w, d)?;
            }
        }
    }
    Ok(())
}
