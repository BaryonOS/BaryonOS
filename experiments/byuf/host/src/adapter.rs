//! Offline test harness. File-backed sectors and an in-process instance
//! of the real key service. The trusted directory models separate custody.
use baryon_format::*;
use keyring_core::{
    records::{RecordContext, RecordKind},
    wire, EntropySource, Service,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use volume_core::{seal::Key1, Disk, Status, SECTOR};
use zeroize::Zeroizing;
type VResult = std::result::Result<(), Status>;
pub fn io<T>(r: std::io::Result<T>) -> Result<T> {
    r.map_err(|_| Error::Io)
}
pub fn new_file(path: &Path) -> Result<File> {
    io(OpenOptions::new()
        .mode(0o600)
        .read(true)
        .write(true)
        .create_new(true)
        .open(path))
}
pub fn sync_parent(path: &Path) -> Result<()> {
    let p = path
        .parent()
        .filter(|x| !x.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    io(io(File::open(p))?.sync_all())
}
pub struct Store {
    pub file: File,
    pub reads: u64,
    pub writes: u64,
    pub cut: Option<u64>,
    pub images: Vec<(u64, u64)>,
    pub image_reads: u64,
    /// Read a whole request at once instead of sector by sector.
    pub bulk: bool,
}
impl Store {
    pub fn open(path: &Path, create: bool, writable: bool) -> Result<Self> {
        let file = if create {
            let file = new_file(path)?;
            sync_parent(path)?;
            file
        } else {
            io(OpenOptions::new().read(true).write(writable).open(path))?
        };
        io(file.try_lock().map_err(std::io::Error::from))?;
        Ok(Self {
            bulk: false,
            ..Self::shared(file)
        })
    }
    /// One more reader of a file that this process has already locked.
    pub fn shared(file: File) -> Self {
        Self {
            file,
            reads: 0,
            writes: 0,
            cut: None,
            images: vec![],
            image_reads: 0,
            bulk: true,
        }
    }
}
impl Disk for Store {
    fn read(&mut self, sector: u64, b: &mut [u8; SECTOR]) -> VResult {
        let at = sector.checked_mul(SECTOR as u64).ok_or(Status::Range)?;
        if self.images.iter().any(|&(a, z)| a <= at && at < z) {
            self.image_reads += 1;
        }
        self.file.read_exact_at(b, at).map_err(|_| Status::Io)?;
        self.reads += SECTOR as u64;
        Ok(())
    }
    fn write(&mut self, sector: u64, b: &[u8; SECTOR]) -> VResult {
        let at = sector.checked_mul(SECTOR as u64).ok_or(Status::Range)?;
        let n = self.cut.map_or(SECTOR, |v| {
            v.saturating_sub(self.writes).min(SECTOR as u64) as usize
        });
        self.file
            .write_all_at(&b[..n], at)
            .map_err(|_| Status::Io)?;
        self.writes += n as u64;
        if n != SECTOR {
            self.file.sync_all().map_err(|_| Status::Io)?;
            return Err(Status::Io);
        }
        Ok(())
    }
    fn flush(&mut self) -> VResult {
        self.file.sync_all().map_err(|_| Status::Io)
    }
}
impl Storage for Store {
    fn extent(&self) -> Result<u64> {
        Ok(io(self.file.metadata())?.len())
    }
    fn read(&mut self, at: u64, d: &mut [u8]) -> Result<()> {
        if !at.is_multiple_of(SECTOR as u64) || !d.len().is_multiple_of(SECTOR) {
            return Err(Error::Bounds);
        }
        if self.bulk {
            self.reads += d.len() as u64;
            return io(self.file.read_exact_at(d, at));
        }
        for (i, b) in d.as_chunks_mut::<SECTOR>().0.iter_mut().enumerate() {
            Disk::read(self, at / SECTOR as u64 + i as u64, b).map_err(|_| Error::Io)?;
        }
        Ok(())
    }
    fn write(&mut self, at: u64, d: &[u8]) -> Result<()> {
        if !at.is_multiple_of(SECTOR as u64) || !d.len().is_multiple_of(SECTOR) {
            return Err(Error::Bounds);
        }
        for (i, b) in d.as_chunks::<SECTOR>().0.iter().enumerate() {
            Disk::write(self, at / SECTOR as u64 + i as u64, b).map_err(|_| Error::Io)?;
        }
        Ok(())
    }
    fn trim(&mut self, n: u64) -> Result<()> {
        io(self.file.set_len(n))
    }
    fn flush(&mut self) -> Result<()> {
        Disk::flush(self).map_err(|_| Error::Io)
    }
}
struct OsRandom(File);
impl EntropySource for OsRandom {
    fn read(&mut self, out: &mut [u8]) -> std::result::Result<(), keyring_core::Status> {
        self.0
            .read_exact(out)
            .map_err(|_| keyring_core::Status::Entropy)
    }
}
pub struct Keys {
    dir: PathBuf,
    _guard: File,
    rng: OsRandom,
    service: Service,
    serial: u64,
    pub search_only: bool,
    pub counts: [usize; 3],
    pub fail_publish: bool,
    pub recipients: Vec<Keys>,
}
impl Key1 for Keys {
    fn exchange(&mut self, req: &[u8; wire::SIZE], reply: &mut [u8; wire::SIZE]) -> VResult {
        let h = wire::Header::decode(req).ok_or(Status::Protocol)?;
        if h.request != self.serial
            || !matches!(h.op, wire::SEAL_RECORD | wire::UNSEAL_RECORD)
            || h.index != 0
        {
            return Err(Status::Access);
        }
        let body = req
            .get(wire::HEADER..wire::HEADER + usize::from(h.length))
            .ok_or(Status::Range)?;
        *reply = wire::dispatch_domain(&mut self.service, &mut self.rng, 0, &h, body);
        Ok(())
    }
}
impl Keys {
    pub fn open(dir: &Path, create: bool, search_only: bool) -> Result<Self> {
        if !io(dir.parent().unwrap_or(Path::new(".")).canonicalize())?.starts_with("/dev/shm") {
            return Err(Error::Locked);
        }
        if create {
            io(fs::DirBuilder::new().recursive(false).create(dir))?;
            io(fs::set_permissions(dir, fs::Permissions::from_mode(0o700)))?;
        }
        let md = fs::symlink_metadata(dir).map_err(|_| Error::Locked)?;
        if !md.is_dir() || md.permissions().mode() & 0o077 != 0 {
            return Err(Error::Locked);
        }
        let guard = io(File::open(dir))?;
        guard.try_lock().map_err(|_| Error::Locked)?;
        let mut rng = OsRandom(io(File::open("/dev/urandom"))?);
        let mut service = Service::new();
        service.start(&mut rng).map_err(|_| Error::Locked)?;
        let mut secret = Zeroizing::new([0; keyring_core::SECRET_BYTES]);
        let mut blob = [0; keyring_core::RECOVERY_BLOB];
        let path = dir.join("provision");
        if create {
            if service.generate(0, &mut rng).map_err(|_| Error::Locked)? != 0 {
                return Err(Error::Locked);
            }
            service
                .export_recovery(&mut rng, &mut secret, &mut blob)
                .map_err(|_| Error::Locked)?;
            let mut f = new_file(&path)?;
            io(f.write_all(&*secret))?;
            io(f.write_all(&blob))?;
            io(f.sync_all())?;
            io(guard.sync_all())?;
        } else {
            let mut f = File::open(&path).map_err(|_| Error::Locked)?;
            io(f.read_exact(&mut *secret))?;
            io(f.read_exact(&mut blob))?;
            service
                .restore(&secret, &blob, &mut rng)
                .map_err(|_| Error::Locked)?;
        }
        Ok(Self {
            dir: dir.to_owned(),
            _guard: guard,
            rng,
            service,
            serial: 0,
            search_only,
            counts: [0; 3],
            fail_publish: false,
            recipients: Vec::new(),
        })
    }
    fn record<const N: usize>(
        &mut self,
        id: &[u8; 16],
        op: u8,
        input: &[u8],
    ) -> Result<Zeroizing<[u8; N]>> {
        self.serial = self.serial.checked_add(1).ok_or(Error::Bounds)?;
        let ctx = RecordContext {
            volume: *id,
            domain: 0,
            object: 1,
            revision: 1,
            chunk: 0,
            length: 32,
            kind: RecordKind::ObjectMetadata,
            schema: 0x4259,
        };
        let req = Zeroizing::new(
            wire::record_request(op, 0, self.serial, ctx, input).map_err(|_| Error::Bounds)?,
        );
        let mut reply = Zeroizing::new([0; wire::SIZE]);
        self.exchange(&req, &mut reply)
            .map_err(|_| Error::Authorization)?;
        let hdr = wire::Header::decode(&reply[..]).ok_or(Error::Authorization)?;
        if hdr.status != 0
            || hdr.index != 0
            || hdr.request != self.serial
            || hdr.op != op | wire::REPLY
            || usize::from(hdr.length) != N
            || N > 128
        {
            return Err(Error::Authorization);
        }
        let mut key = Zeroizing::new([0; N]);
        key.copy_from_slice(&reply[wire::HEADER..wire::HEADER + N]);
        Ok(key)
    }
}
impl Keyring for Keys {
    fn random(&mut self, out: &mut [u8]) -> Result<()> {
        self.rng.read(out).map_err(|_| Error::Locked)
    }
    fn wrap_new(&mut self, id: &[u8; 16]) -> Result<Vec<Envelope>> {
        if self.search_only {
            return Err(Error::Authorization);
        }
        let mut secret = Zeroizing::new([0; 32]);
        self.random(&mut *secret)?;
        let mut v = vec![*self.record(id, wire::SEAL_RECORD, &*secret)?];
        for recipient in &mut self.recipients {
            v.push(*recipient.record(id, wire::SEAL_RECORD, &*secret)?);
        }
        Ok(v)
    }
    fn key(&mut self, id: &[u8; 16], env: &[Envelope], d: Domain) -> Result<Secret> {
        if d == Domain::Content && self.search_only {
            return Err(Error::Authorization);
        }
        self.counts[d as usize] += 1;
        for sealed in env {
            if let Ok(master) = self.record(id, wire::UNSEAL_RECORD, sealed) {
                return Ok(derive(&master, d));
            }
        }
        Err(Error::Authorization)
    }
    fn current(&self) -> Result<Option<Head>> {
        let path = self.dir.join("head");
        let buf = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::Io),
        };
        if buf.len() != 48 {
            return Err(Error::Integrity);
        }
        Ok(Some(Head {
            revision: u64::from_le_bytes(buf[..8].try_into().unwrap()),
            end: u64::from_le_bytes(buf[8..16].try_into().unwrap()),
            root: buf[16..].try_into().unwrap(),
        }))
    }
    fn publish(&mut self, old: Option<Head>, new: Head) -> Result<()> {
        if self.search_only
            || self.current()? != old
            || new.revision != old.map_or(1, |x| x.revision.saturating_add(1))
        {
            return Err(Error::Stale);
        }
        let path = self.dir.join("head");
        let temp = self.dir.join("pending");
        if temp.try_exists().map_err(|_| Error::Io)? {
            io(fs::remove_file(&temp))?;
        }
        let mut f = new_file(&temp)?;
        io(f.write_all(&new.revision.to_le_bytes()))?;
        io(f.write_all(&new.end.to_le_bytes()))?;
        io(f.write_all(&new.root))?;
        io(f.sync_all())?;
        if self.fail_publish {
            return Err(Error::Io);
        }
        io(fs::rename(temp, &path))?;
        io(self._guard.sync_all())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_round_trips_as_one_key1_record() {
        let mut rng = OsRandom(File::open("/dev/urandom").unwrap());
        let mut service = Service::new();
        service.start(&mut rng).unwrap();
        service.generate(0, &mut rng).unwrap();
        let data = [0x55; baryon_format::snapshot::KEY_ENVELOPE];
        let ctx = RecordContext {
            volume: [5; 16],
            domain: 0,
            object: 1,
            revision: 1,
            chunk: 0,
            length: data.len() as u16,
            kind: RecordKind::ObjectMetadata,
            schema: 0x4259,
        };
        let mut submit = |op, seq, input: &[u8]| {
            let request = wire::record_request(op, 0, seq, ctx, input).unwrap();
            let h = wire::Header::decode(&request).unwrap();
            let response = wire::dispatch_domain(
                &mut service,
                &mut rng,
                0,
                &h,
                &request[wire::HEADER..wire::HEADER + usize::from(h.length)],
            );
            let reply = wire::Header::decode(&response).unwrap();
            assert_eq!(reply.status, 0);
            response[wire::HEADER..wire::HEADER + usize::from(reply.length)].to_vec()
        };
        let sealed = submit(wire::SEAL_RECORD, 1, &data);
        assert_eq!(sealed.len(), 112);
        assert_eq!(submit(wire::UNSEAL_RECORD, 2, &sealed), data);
    }
}
