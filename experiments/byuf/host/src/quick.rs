//! Experiment: get back to work at once after an interrupted save, and check
//! the rest afterwards. The layout does not change and `baryon-format` parses
//! every record. This file only reads fields of the commit footer.
//!
//! Appending never touches a confirmed byte. The trusted head outside the file
//! names the end of the confirmed version, so nothing has to be searched and an
//! unfinished tail can stay where it is until the full check has passed.
use baryon_format::*;

const PAGE_U64: u64 = PAGE as u64;
/// Each candidate costs at most one directory (270 KiB) of reading, hashing and
/// decryption. Without a limit a hostile file could hold one in every sector.
const CANDIDATES: usize = 64;

fn u64at(d: &[u8], i: usize) -> u64 {
    let mut v = [0; 8];
    v.copy_from_slice(&d[i..i + 8]);
    u64::from_le_bytes(v)
}
fn check(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(Error::Integrity)
}

/// The confirmed part of the file, read only.
pub struct Confirmed<'a, S>(pub &'a mut S, pub u64);
impl<S: Storage> Storage for Confirmed<'_, S> {
    fn extent(&self) -> Result<u64> {
        Ok(self.1)
    }
    fn read(&mut self, at: u64, out: &mut [u8]) -> Result<()> {
        match at.checked_add(out.len() as u64) {
            Some(end) if end <= self.1 => self.0.read(at, out),
            _ => Err(Error::Bounds),
        }
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<()> {
        Err(Error::Authorization)
    }
    fn trim(&mut self, _: u64) -> Result<()> {
        Err(Error::Authorization)
    }
    fn flush(&mut self) -> Result<()> {
        Err(Error::Authorization)
    }
}

/// Open the last confirmed version without writing anything. This checks the
/// header, the footer and the directory. Every part is still checked when it is
/// read. The caller must say that the rest has not been checked until `settle`.
pub fn resume(s: &mut impl Storage, k: &mut impl Keyring) -> Result<Project> {
    let head = k.current()?.ok_or(Error::Locked)?;
    if s.extent()? < head.end {
        return Err(Error::Rollback);
    }
    Project::open(&mut Confirmed(s, head.end), k)
}

/// Compare every confirmed byte with the trusted head, in one pass and without
/// any key. The head fixes the last footer, and each footer fixes the bytes of
/// its own save and the footer before it.
pub fn check_all<S: Storage>(
    s: &mut S,
    head: Head,
    mut digest: impl FnMut(&mut S, u64, u64) -> Result<[u8; 32]>,
) -> Result<()> {
    let mut header = [0; PAGE];
    s.read(0, &mut header)?;
    let header = blake3::hash(&header);
    let mut want = head;
    loop {
        check(want.end >= 3 * PAGE_U64 && want.end.is_multiple_of(PAGE_U64))?;
        let stop = want.end - PAGE_U64;
        let mut f = [0; PAGE];
        s.read(stop, &mut f)?;
        check(*blake3::hash(&f).as_bytes() == want.root && u64at(&f, 40) == want.revision)?;
        check(f[8..40] == *header.as_bytes())?;
        let from = u64at(&f, 48);
        check(from >= PAGE_U64 && from.is_multiple_of(PAGE_U64) && from < stop)?;
        check(digest(s, from, stop)?[..] == f[136..168])?;
        if want.revision == 1 {
            return check(from == PAGE_U64 && f[56..88] == [0; 32]);
        }
        let mut root = [0; 32];
        root.copy_from_slice(&f[56..88]);
        want = Head {
            revision: want.revision - 1,
            end: from,
            root,
        };
    }
}
/// The digest of one save, read in blocks.
pub fn one_pass(s: &mut impl Storage, from: u64, stop: u64) -> Result<[u8; 32]> {
    let mut buf = vec![0; 256 * PAGE];
    let mut hasher = blake3::Hasher::new();
    let mut pos = from;
    while pos < stop {
        let n = (stop - pos).min(buf.len() as u64) as usize;
        s.read(pos, &mut buf[..n])?;
        hasher.update(&buf[..n]);
        pos += n as u64;
    }
    Ok(*hasher.finalize().as_bytes())
}

/// The second half of a recovery: check everything, then remove the unfinished
/// tail. On damage nothing is removed.
pub fn settle<S: Storage>(
    s: &mut S,
    k: &impl Keyring,
    digest: impl FnMut(&mut S, u64, u64) -> Result<[u8; 32]>,
) -> Result<()> {
    let head = k.current()?.ok_or(Error::Locked)?;
    check_all(s, head, digest)?;
    if s.extent()? > head.end {
        s.trim(head.end)?;
        s.flush()?;
    }
    Ok(())
}

/// A key provider that names a version found in the file itself.
struct Found<'a, K>(&'a mut K, Head);
impl<K: Keyring> Keyring for Found<'_, K> {
    fn random(&mut self, _: &mut [u8]) -> Result<()> {
        Err(Error::Authorization)
    }
    fn wrap_new(&mut self, _: &[u8; 16]) -> Result<Vec<Envelope>> {
        Err(Error::Authorization)
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], domain: Domain) -> Result<Secret> {
        self.0.key(id, env, domain)
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(Some(self.1))
    }
    fn publish(&mut self, _: Option<Head>, _: Head) -> Result<()> {
        Err(Error::Authorization)
    }
}

/// Find the newest complete version when the trusted head is gone, for example
/// on a USB stick or another computer. The key is still needed. Searches back
/// from the end, so the cost follows the unfinished tail and the last save, not
/// the file.
///
/// This cannot tell whether a newer version ever existed: anyone who can write
/// the file can also shorten it. The user has to accept the result before it
/// becomes the trusted head.
pub fn find(s: &mut impl Storage, k: &mut impl Keyring) -> Result<(Head, Project)> {
    let mut header = [0; PAGE];
    s.read(0, &mut header)?;
    if &header[..8] != MAGIC {
        return Err(Error::InvalidMagic);
    }
    if &header[8..12] != b"PRV1" {
        return Err(Error::Unsupported);
    }
    let header = blake3::hash(&header);
    let mut left = CANDIDATES;
    let mut buf = vec![0; 128 * PAGE];
    let mut top = s.extent()? / PAGE_U64 * PAGE_U64;
    while top > PAGE_U64 {
        let from = top.saturating_sub(buf.len() as u64).max(PAGE_U64);
        let n = (top - from) as usize;
        s.read(from, &mut buf[..n])?;
        for (i, f) in buf[..n].as_chunks::<PAGE>().0.iter().enumerate().rev() {
            if &f[..8] != b"BYUFCMT1" || f[8..40] != *header.as_bytes() {
                continue;
            }
            left = left.checked_sub(1).ok_or(Error::TooLarge)?;
            let stop = from + (i * PAGE) as u64;
            let head = Head {
                revision: u64at(f, 40),
                end: stop + PAGE_U64,
                root: *blake3::hash(f).as_bytes(),
            };
            // The directory is authenticated together with the revision, the
            // end of the previous version and its own place.
            let open = Project::open(&mut Confirmed(s, head.end), &mut Found(k, head));
            let project = match open {
                Ok(p) => p,
                Err(Error::Io) => return Err(Error::Io),
                Err(e @ (Error::Authorization | Error::Locked)) => return Err(e),
                Err(_) => continue,
            };
            // The footer can reach the disk before the parts it describes.
            if one_pass(s, u64at(f, 48), stop)?[..] == f[136..168] {
                return Ok((head, project));
            }
        }
        top = from;
    }
    Err(Error::Missing)
}

#[cfg(test)]
mod tests;
