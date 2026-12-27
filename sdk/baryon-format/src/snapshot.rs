//! Immutable, portable transfer copy. A mutable project retains its separate trusted head.
use super::*;
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
#[cfg(test)]
mod hostile;
mod stripe;
const MARK: &[u8; 8] = b"BYUF1.1S";
pub const KEY_ENVELOPE: usize = 72;
const _: () = assert!(KEY_ENVELOPE <= 128);

fn sub(key: &Secret, label: &'static str) -> Secret {
    Zeroizing::new(blake3::derive_key(label, key.as_ref()))
}
fn root_key(key: &Secret) -> Secret {
    sub(key, "BYUF snapshot v1.1 wrap")
}
fn head_key(key: &Secret) -> Secret {
    sub(key, "BYUF snapshot v1.1 checkpoint")
}

type Entropy<'a> = &'a mut dyn FnMut(&mut [u8]) -> Result<()>;
struct Ring<'a> {
    random: Option<Entropy<'a>>,
    wrapping: Secret,
    head: Option<Head>,
}
impl Keyring for Ring<'_> {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.random.as_mut().ok_or(Error::Authorization)?(out)
    }
    fn wrap_new(&mut self, id: &[u8; 16]) -> Result<Vec<Envelope>> {
        let mut d = Zeroizing::new([0u8; KEY_ENVELOPE]);
        let mut nonce = [0u8; 24];
        self.random(&mut nonce)?;
        self.random(&mut d[24..56])?;
        d[..24].copy_from_slice(&nonce);
        let tag = XChaCha20Poly1305::new((&*self.wrapping).into())
            .encrypt_inout_detached(&XNonce::from(nonce), id, (&mut d[24..56]).into())
            .map_err(|_| Error::Integrity)?;
        d[56..].copy_from_slice(&tag);
        Ok(vec![*d])
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], domain: Domain) -> Result<Secret> {
        check(env.len() == 1)?;
        let d = &env[0];
        let mut master = Zeroizing::new(bytes::<32>(d, 24));
        XChaCha20Poly1305::new((&*self.wrapping).into())
            .decrypt_inout_detached(
                &XNonce::from(bytes::<24>(d, 0)),
                id,
                master[..].as_mut().into(),
                &Tag::from(bytes::<16>(d, 56)),
            )
            .map_err(|_| Error::Authorization)?;
        Ok(derive(&master, domain))
    }
    fn current(&self) -> Result<Option<Head>> {
        Ok(self.head)
    }
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()> {
        check(old.is_none() && self.head.is_none() && new.revision == 1)?;
        self.head = Some(new);
        Ok(())
    }
}

pub struct Snapshot {
    project: Project,
    wrapping: Secret,
}

impl Snapshot {
    /// Write only into an empty, unpublished destination. Use fresh OS entropy.
    pub fn create(
        s: &mut impl Storage,
        psk: &Secret,
        random: &mut impl FnMut(&mut [u8]) -> Result<()>,
        next: impl FnMut(&mut [u8]) -> Result<Option<(u16, usize)>>,
    ) -> Result<()> {
        let mut ring = Ring {
            random: Some(random),
            wrapping: root_key(psk),
            head: None,
        };
        let head = Project::create(s, &mut ring, false, next)?.head();
        Self::seal(s, psk, &mut ring, head)
    }
    fn seal(s: &mut impl Storage, psk: &Secret, ring: &mut Ring<'_>, h: Head) -> Result<()> {
        let mut record = [0; 48];
        record[..8].copy_from_slice(&h.revision.to_le_bytes());
        record[8..16].copy_from_slice(&h.end.to_le_bytes());
        record[16..].copy_from_slice(&h.root);
        let seal = encrypt(&head_key(psk), ring, MARK, &record, false)?;
        let width = (h.end + P).div_ceil(8 * P) * P;
        let mut page = [0u8; PAGE];
        for i in h.end / P..8 * width / P - 1 {
            s.write(i * P, &page)?;
        }
        page[..8].copy_from_slice(MARK);
        page[8..84].copy_from_slice(&seal[..76]);
        s.write(8 * width - P, &page)?;
        stripe::encode(s, width)?;
        s.flush()
    }

    /// The caller can pin a previously trusted footer root for rollback protection.
    pub fn open(s: &mut impl Storage, psk: &Secret, pin: Option<Hash>) -> Result<Self> {
        let width = stripe::width(s)?;
        let head = {
            let mut page = Zeroizing::new([0u8; PAGE]);
            s.read(8 * width - P, &mut page[..])?;
            if &page[..8] != MARK {
                return Err(Error::InvalidMagic);
            }
            check(page[84..].iter().all(|x| *x == 0))?;
            let d = decrypt_in_place(&head_key(psk), MARK, &mut page[8..84], 76)?;
            Head {
                revision: u64at(d, 0),
                end: u64at(d, 8),
                root: bytes(d, 16),
            }
        };
        check(
            head.revision == 1
                && head.end.is_multiple_of(P)
                && head.end <= 8 * width - P
                && head.end >= 8 * (width - P),
        )?;
        if pin.is_some_and(|p| p != head.root) {
            return Err(Error::Rollback);
        }
        let mut ring = Ring {
            random: None,
            wrapping: root_key(psk),
            head: Some(head),
        };
        let project = Project::open(&mut Prefix(s, head.end), &mut ring)?;
        check(!project.rs && project.env.len() == 1)?;
        Ok(Self {
            project,
            wrapping: ring.wrapping,
        })
    }
    fn ring(&self) -> Ring<'static> {
        // Read-only key provider, with no entropy or publication capability.
        Ring {
            random: None,
            wrapping: self.wrapping.clone(),
            head: Some(self.project.head),
        }
    }
    pub fn blocks(&self, kind: u16) -> usize {
        self.project.blocks(kind)
    }
    pub fn root(&self) -> Hash {
        self.project.head.root
    }
    pub fn read(&self, s: &mut impl Storage, kind: u16, seq: u32) -> Result<Bytes> {
        self.project.read(
            &mut Prefix(s, self.project.head.end),
            &mut self.ring(),
            kind,
            seq,
        )
    }
    pub fn search(&self, s: &mut impl Storage, term: &str) -> Result<bool> {
        self.project.search(
            &mut Prefix(s, self.project.head.end),
            &mut self.ring(),
            term,
        )
    }
    pub fn verify(&self, s: &mut impl Storage) -> Result<()> {
        let width = stripe::width(s)?;
        let mut zero = [0; PAGE];
        for i in self.project.head.end / P..8 * width / P - 1 {
            s.read(i * P, &mut zero)?;
            check(zero == [0; PAGE])?;
        }
        self.project
            .verify(&mut Prefix(s, self.project.head.end), &mut self.ring())?;
        stripe::check_or_repair(s, None)
    }
    /// Rotate the whole project seed and all ciphertext. Keep the original unchanged.
    /// The caller must supply a fresh, independent 32-byte pre-shared key.
    /// Reusing the old key leaves its holders able to open the new copy.
    pub fn rotate(
        &self,
        s: &mut impl Storage,
        out: &mut impl Storage,
        new_key: &Secret,
        random: &mut impl FnMut(&mut [u8]) -> Result<()>,
    ) -> Result<()> {
        self.verify(s)?;
        let mut rows = self.project.rows.iter();
        Self::create(out, new_key, random, |dst| {
            let Some(r) = rows.next() else {
                return Ok(None);
            };
            let d = self.read(s, r.kind(), r.seq())?;
            dst[..d.len()].copy_from_slice(&d);
            Ok(Some((r.kind(), d.len())))
        })
    }
    /// The destination must be unpublished scratch space. Discard on any error.
    pub fn repair(
        s: &mut impl Storage,
        out: &mut impl Storage,
        psk: &Secret,
        pin: Option<Hash>,
    ) -> Result<()> {
        check(out.extent()? == 0)?;
        stripe::check_or_repair(s, Some(out))?;
        out.flush()?;
        Self::open(out, psk, pin)?.verify(out)
    }
}
#[cfg(test)]
#[test]
fn invalid_envelope_and_cross_project_substitution_are_rejected() {
    let mut entropy = |b: &mut [u8]| {
        b.fill(7);
        Ok(())
    };
    let mut ring = Ring {
        random: Some(&mut entropy),
        wrapping: Secret::new(hash(b"test wrap")),
        head: None,
    };
    let project = [7; 16];
    let mut slots = ring.wrap_new(&project).unwrap();
    assert!(ring.key(&[8; 16], &slots, Domain::Search).is_err());
    for i in [0, 24, 55, 56, 71] {
        slots[0][i] ^= 1;
        assert_eq!(
            ring.key(&project, &slots, Domain::Content).err(),
            Some(Error::Authorization)
        );
        slots[0][i] ^= 1;
    }
}
