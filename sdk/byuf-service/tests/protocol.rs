//! The service on the real KEY1 and v7 handlers. Transport, entropy and disk are host fixtures.
#[path = "../../byuf-project/tests/common/mod.rs"]
mod common;
use byuf_project::MAX_BYTES;
use byuf_service::{
    wire::{ask, op, outcome, part, state, Header, Listed, Status, DATA, HEADER, TAG},
    Service,
};
use capability_core::Message;
use common::{broker, document, document_in, random, Host, Memory, Noise, Port, Shared};
use keyring_core::Service as Keys;
use nieuw_os_document_session::volume::DocumentSession;
use nieuw_os_sdk_runtime::Received;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};
use volume_core::{
    checksum_update,
    service::Service as VolumeService,
    table::{self, Table},
    CHUNK, CHUNK_SECTORS, DATA_START, FNV_OFFSET, MAX_LENGTH, PER_DOMAIN, PROJECT_DOMAIN, SECTOR,
    VOLUME_SECTORS_V5,
};

/// Heap use per test thread: in use now, and the peak.
struct Counting;
thread_local!(static HEAP: Cell<(isize, isize)> = const { Cell::new((0, 0)) });
fn count(bytes: isize) {
    let _ = HEAP.try_with(|h| {
        let now = h.get().0 + bytes;
        h.set((now, h.get().1.max(now)));
    });
}
// SAFETY: every call is passed unchanged to the system allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(p, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

const CLIENT: u64 = 7;
const SHELL: u64 = 8;
/// First object of the project domain.
const FIRST: u64 = (PROJECT_DOMAIN * PER_DOMAIN) as u64;
const PNG: &[u8] = include_bytes!("../../byuf-project/tests/pixel.png");

fn host() -> Shared {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS_V5 as usize], None);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..3 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    Rc::new(RefCell::new(Host {
        keys,
        volume: VolumeService::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        unseal_limit: usize::MAX,
        break_token: false,
        lose_commit_reply: false,
        stop: None,
        ticks: 0,
        tick: 2,
    }))
}
fn buffers() -> [Vec<u8>; 3] {
    std::array::from_fn(|_| vec![0; MAX_LENGTH])
}
/// Printable text that does not compress well.
fn message(sender: u64, tag: u64, payload: &[u8]) -> Received {
    let mut m = Message::new();
    m.sender_pid = sender;
    m.tag = tag;
    m.len = payload.len() as _;
    m.data[..payload.len()].copy_from_slice(payload);
    Received::from_bytes(m.encode(), payload.len() as u64).unwrap()
}

type Fill = Box<dyn FnMut(&mut [u8]) -> Result<(), baryon_format::Error>>;
struct Client<'a> {
    rng: Fill,
    service: Service<'a, Port, Port>,
    handle: u64,
    revision: u64,
}
/// An image that no compressor makes smaller.
fn image(length: usize) -> Vec<u8> {
    let mut seed = 1u64;
    let bytes = std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 32) as u8
    });
    b"\x89PNG\r\n\x1a\n"
        .iter()
        .copied()
        .chain(bytes)
        .take(length)
        .collect()
}
fn noise(length: usize) -> Vec<u8> {
    let mut seed = 1u64;
    (0..length)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            b' ' + (seed % 95) as u8
        })
        .collect()
}
/// Text with 4,096 different words of eight letters.
fn prose(length: usize) -> Vec<u8> {
    let mut seed = 1u32;
    let words = std::iter::repeat_with(move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let n = (seed >> 16) % 4096 * 7919;
        (0..8)
            .map(move |i| b'a' + (n >> (3 * i) & 15) as u8)
            .chain(*b" ")
    });
    words.flatten().take(length).collect()
}
/// Kind, number, object with both versions, saves back and the name.
type Shown = (u8, u32, [u64; 3], u32, Vec<u8>);
impl<'a> Client<'a> {
    /// A new service process. The keys and the volume outlive it.
    fn start(host: &Shared, mem: &'a mut [Vec<u8>; 3], epoch: u32, durable: bool) -> Self {
        Self::on_document(host, document(host, mem), epoch, durable)
    }
    /// In the domain that the native service uses.
    fn projects(host: &Shared, mem: &'a mut [Vec<u8>; 3]) -> Self {
        Self::on_document(host, document_in(host, mem, PROJECT_DOMAIN), 1, true)
    }
    fn on_document(
        host: &Shared,
        doc: DocumentSession<'a, Port>,
        epoch: u32,
        durable: bool,
    ) -> Self {
        let keys = broker(host, Some(0), Some(2));
        Self {
            rng: Box::new(random(host, epoch)),
            service: Service::new(CLIENT, SHELL, epoch, durable, keys, doc),
            handle: 0,
            revision: 0,
        }
    }
    fn raw(&mut self, sender: u64, tag: u64, payload: &[u8]) -> Option<Vec<u8>> {
        let out = self
            .service
            .handle(&message(sender, tag, payload), &mut self.rng)?;
        let m = Message::decode(out.as_bytes()).unwrap();
        assert_eq!(m.tag, TAG);
        Some(m.data[..m.len as usize].to_vec())
    }
    fn exact(&mut self, h: Header, data: &[u8]) -> Result<(Header, Vec<u8>), u8> {
        let frame = [&h.encode()[..], data].concat();
        let reply = self.raw(CLIENT, TAG, &frame).unwrap();
        let (r, body) = Header::decode(&reply).unwrap();
        assert_eq!((r.op, r.request), (h.op, h.request));
        if r.status != 0 {
            // A refusal carries nothing but the reason.
            assert_eq!(reply.len(), HEADER);
            let bare = Header {
                op: r.op,
                request: r.request,
                status: r.status,
                ..Header::default()
            };
            assert_eq!(r, bare);
            return Err(r.status);
        }
        Ok((r, body.to_vec()))
    }
    /// Send with the current handle and follow a new one.
    fn call(&mut self, mut h: Header, data: &[u8]) -> Result<(Header, Vec<u8>), u8> {
        h.request = 99;
        if !matches!(h.op, op::OPEN | op::NEW | op::LOCK) {
            (h.handle, h.revision) = (self.handle, self.revision);
        }
        let (r, body) = self.exact(h, data)?;
        (self.handle, self.revision) = (r.handle, r.revision);
        Ok((r, body))
    }
    fn search(&mut self, object: u64, query: &[u8]) -> Result<bool, u8> {
        let (r, _) = self.exact(header(op::SEARCH, 0, object), query)?;
        Ok(r.total == 1)
    }
    /// The number of the new question. RECOVER names an object and a revision.
    fn ask(&mut self, kind: u8, object: u64, revision: u64, version: u64) -> Result<u32, u8> {
        let mut h = Header {
            version,
            revision,
            ..header(op::ASK, kind, object)
        };
        if kind != ask::RECOVER {
            (h.handle, h.revision, h.object) = (self.handle, self.revision, 0);
        }
        self.exact(h, b"").map(|(r, _)| r.total)
    }
    fn asked(&mut self, number: u32) -> u8 {
        let h = Header {
            total: number,
            ..header(op::ASKED, 0, 0)
        };
        self.exact(h, b"").unwrap().0.part
    }
    /// What the shell gets and confirms.
    fn question(&mut self) -> Option<Shown> {
        let shown = self.unconfirmed()?;
        self.answer(shown.1, outcome::WAITING);
        Some(shown)
    }
    fn unconfirmed(&mut self) -> Option<Shown> {
        let out = self.service.question()?;
        self.service.told();
        assert!(self.service.question().is_none());
        let m = Message::decode(out.as_bytes()).unwrap();
        let (h, name) = Header::decode(&m.data[..m.len as usize]).unwrap();
        // The shell never learns a handle.
        assert_eq!((m.tag, h.op, h.handle), (TAG, op::QUESTION, 0));
        let version = [h.object, h.revision, h.version];
        Some((h.part, h.total, version, h.offset, name.to_vec()))
    }
    fn answer(&mut self, number: u32, outcome: u8) {
        let h = Header {
            total: number,
            ..header(op::ANSWER, outcome, 0)
        };
        assert!(self.raw(SHELL, TAG, &h.encode()).is_none());
    }
    /// The user allows exactly this in the trusted shell.
    fn allow(&mut self, kind: u8, object: u64, revision: u64, version: u64) -> u32 {
        let n = self.ask(kind, object, revision, version).unwrap();
        let (shown, number, about, ..) = self.question().unwrap();
        assert_eq!(
            (shown, number, about),
            (kind, n, [object, revision, version])
        );
        self.answer(n, outcome::ALLOWED);
        n
    }
    fn open(&mut self, object: u64) -> Result<(Header, Vec<u8>), u8> {
        self.call(header(op::OPEN, 0, object), b"")
    }
    fn put(&mut self, part: u8, bytes: &[u8]) {
        let mut offset = 0;
        loop {
            let end = bytes.len().min(offset + DATA);
            let h = Header {
                total: bytes.len() as u32,
                offset: offset as u32,
                ..header(op::PUT, part, 0)
            };
            self.call(h, &bytes[offset..end]).unwrap();
            offset = end;
            if offset == bytes.len() {
                return;
            }
        }
    }
    fn save(&mut self, text: &[u8]) -> Result<(Header, Vec<u8>), u8> {
        self.put(part::MARKDOWN, text);
        self.call(header(op::SAVE, 0, 0), b"")
    }
    fn create(&mut self, object: u64, text: &[u8]) {
        self.call(header(op::NEW, 0, object), b"Orchard").unwrap();
        self.put(part::PNG, PNG);
        self.save(text).unwrap();
    }
    fn read(&mut self, part: u8) -> Result<Vec<u8>, u8> {
        let mut all = Vec::new();
        loop {
            let h = Header {
                offset: all.len() as u32,
                ..header(op::READ, part, 0)
            };
            let (r, data) = self.call(h, b"")?;
            all.extend(data);
            if all.len() == r.total as usize {
                return Ok(all);
            }
        }
    }
}
fn header(op: u8, part: u8, object: u64) -> Header {
    Header {
        op,
        part,
        object,
        ..Header::default()
    }
}
fn no(s: Status) -> Result<(Header, Vec<u8>), u8> {
    Err(s as u8)
}

#[test]
fn edits_survive_restart_and_restore() {
    let host = host();
    let long: Vec<u8> = (0..20_000).map(|i| b'a' + (i % 26) as u8).collect();
    {
        let mut mem = buffers();
        let mut c = Client::start(&host, &mut mem, 1, true);
        c.create(0, b"first");
        assert_eq!(c.revision, 1);
        // The image was not sent again and stays.
        host.borrow_mut().unsealed.clear();
        c.save(&long).unwrap();
        // One directory and four parts per revision, with no separate image read.
        assert_eq!(host.borrow().unsealed.len(), 10);
        assert_eq!(c.revision, 2);
        assert_eq!(c.read(part::MARKDOWN).unwrap(), long);
        assert_eq!(c.read(part::PNG).unwrap(), PNG);
        assert_eq!(c.read(3), Err(Status::Invalid as u8));
        // Only the retained version that the user chose, and never a wrong one.
        let restore = |version| Header {
            version,
            ..header(op::RESTORE, 0, 0)
        };
        assert_eq!(c.ask(ask::RESTORE, 0, 2, 9), Err(Status::Missing as u8));
        assert_eq!(c.call(restore(9), b""), no(Status::NotApproved));
        c.allow(ask::RESTORE, 0, 2, 1);
        c.call(restore(1), b"").unwrap();
        assert_eq!(c.revision, 3);
        assert_eq!(c.read(part::MARKDOWN).unwrap(), b"first");
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.revision, 3);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"first");
}

#[test]
fn only_the_named_client_is_heard() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"text");
    let h = Header {
        handle: c.handle,
        revision: c.revision,
        ..header(op::CLOSE, 0, 0)
    };
    for (sender, tag) in [(SHELL + 1, TAG), (CLIENT, TAG ^ 1)] {
        assert_eq!(c.raw(sender, tag, &h.encode()), None);
    }
    assert_eq!(c.raw(CLIENT, TAG, &h.encode()[..HEADER - 1]), None);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
}

#[test]
fn handles_end_with_revision_close_lock_and_restart() {
    let host = host();
    let read = |handle, revision| Header {
        handle,
        revision,
        ..header(op::READ, part::MARKDOWN, 0)
    };
    let last;
    {
        let mut mem = buffers();
        let mut c = Client::start(&host, &mut mem, 1, true);
        c.create(0, b"one");
        let old = read(c.handle, c.revision);
        assert_eq!(c.open(1), no(Status::Busy));
        c.save(b"two").unwrap();
        let now = read(c.handle, c.revision);
        for h in [
            old,
            read(old.handle, now.revision),
            read(now.handle, old.revision),
            read(now.handle + 1, now.revision),
        ] {
            assert_eq!(c.exact(h, b""), no(Status::Stale));
        }
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        assert_eq!(c.exact(now, b""), no(Status::Stale));
        c.open(0).unwrap();
        last = read(c.handle, c.revision);
        c.call(header(op::LOCK, 0, 0), b"").unwrap();
        assert_eq!(c.exact(last, b""), no(Status::Locked));
        assert_eq!(c.open(0), no(Status::Locked));
        assert!(c.service.is_spent());
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.exact(last, b""), no(Status::Stale));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
}

#[test]
fn without_durable_keys_nothing_is_stored() {
    let host = host();
    {
        let mut mem = buffers();
        Client::start(&host, &mut mem, 1, true).create(0, b"text");
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 2, false);
    let refused = no(Status::NotDurable);
    assert_eq!(c.call(header(op::NEW, 0, 1), b"Orchard"), refused);
    c.open(0).unwrap();
    let put = Header {
        total: 1,
        ..header(op::PUT, part::MARKDOWN, 0)
    };
    assert_eq!(c.call(put, b"x"), refused);
    assert_eq!(c.call(header(op::SAVE, 0, 0), b""), refused);
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    assert_eq!(c.call(restore, b""), refused);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
}

#[test]
fn hostile_frames_change_nothing() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"text");
    let put = |part, total, offset| Header {
        total,
        offset,
        ..header(op::PUT, part, 0)
    };
    let max = MAX_BYTES as u32;
    for (h, data, status) in [
        (put(1, max + 1, 0), &b"x"[..], Status::TooLarge),
        (put(1, u32::MAX, 0), b"x", Status::TooLarge),
        (put(1, 5, 1), b"x", Status::Invalid),
        (put(1, 5, u32::MAX), b"x", Status::Invalid),
        (put(1, 1, 0), b"xy", Status::Invalid),
        (put(1, 5, 0), b"", Status::Invalid),
        (put(0, 1, 0), b"x", Status::Invalid),
        (put(3, 1, 0), b"x", Status::Invalid),
        (put(255, 1, 0), b"x", Status::Invalid),
        (header(op::SAVE, 1, 0), b"", Status::Invalid),
        (header(op::SAVE, 0, 0), b"/", Status::Invalid),
        (header(op::SEARCH, 0, 0), b"x", Status::Invalid),
        (header(0, 0, 0), b"", Status::Invalid),
        (header(11, 0, 0), b"", Status::Invalid),
        (header(7, 1, 1), b"a.md", Status::Invalid),
        (header(12, 1, 0), b"a.md", Status::Invalid),
        (header(15, 0, 0), b"a", Status::Invalid),
        (header(op::ASK, 0, 0), b"", Status::Invalid),
        (header(op::ASK, 4, 0), b"", Status::Invalid),
        (header(op::ASK, ask::RESTORE, 0), b"", Status::Invalid),
        (header(op::ASK, ask::RESTORE, 1), b"", Status::Invalid),
        (header(op::ASK, ask::RECOVER, 0), b"", Status::Invalid),
        (header(op::ASK, ask::EXPORT, 0), b"x", Status::Invalid),
        (header(op::QUESTION, 0, 0), b"", Status::Invalid),
        (header(23, 0, 0), b"", Status::Invalid),
    ] {
        assert_eq!(c.call(h, data), no(status), "{h:?}");
    }
    // The limit counts all parts together.
    c.call(put(1, max - 1, 0), b"x").unwrap();
    assert_eq!(c.call(put(2, 2, 0), b"x"), no(Status::TooLarge));
    // An upload with another total, or an unfinished one, is not stored.
    assert_eq!(c.call(put(1, 9, 1), b"x"), no(Status::Invalid));
    c.call(put(1, 2, 0), b"x").unwrap();
    assert_eq!(c.call(header(op::SAVE, 0, 0), b""), no(Status::Invalid));
    // READ cannot start in the middle or run past the end.
    for offset in [1, u32::MAX] {
        let h = Header {
            offset,
            ..header(op::READ, part::MARKDOWN, 0)
        };
        assert_eq!(c.call(h, b""), no(Status::Invalid));
    }
    let mut seed = 1u64;
    for _ in 0..20_000 {
        let mut frame = [0u8; HEADER + 8];
        for b in &mut frame {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            *b = if seed & 0x300 == 0 { seed as u8 } else { 0 };
        }
        // Everything except LOCK, and SAVE and RESTORE that could succeed.
        frame[0] = [1, 2, 3, 5, 6, 14, 0, 19, 20, 21, 22][(seed >> 20) as usize % 11];
        if seed & 0x400 != 0 {
            frame[8..16].copy_from_slice(&c.handle.to_le_bytes());
            frame[16..24].copy_from_slice(&c.revision.to_le_bytes());
        }
        let n = HEADER + (seed >> 40) as usize % 9;
        c.raw(CLIENT, TAG, &frame[..n]).unwrap();
    }
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
    assert_eq!((c.revision, c.service.is_spent()), (1, false));
}

#[test]
fn another_writer_is_detected() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"text");
    // Files keeps write access to the volume, so it can replace the bytes.
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(0).unwrap();
    let mut bytes = files.draft().unwrap().contents.to_vec();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    assert_eq!(c.list(0).0, state::OPEN);
    files.replace_contents(&bytes).unwrap();
    files.save().unwrap();
    // The new bytes were never authenticated, although a handle is open.
    assert_eq!(c.list(0).0, state::STORED);
    assert_eq!(c.save(b"mine"), no(Status::Stale));
    assert_eq!(c.exact(header(op::CLOSE, 0, 0), b""), no(Status::Stale));
    // The key records belong to the replaced revision, so the bytes are
    // refused as a whole. They stay as they are.
    assert_eq!(c.open(0), no(Status::Access));
    files.release().unwrap();
    files.open(0).unwrap();
    assert_eq!(files.draft().unwrap().contents, bytes);
    // Only that project is refused. The same instance serves the others.
    files.release().unwrap();
    files.create_available(1, b"junk.byuf").unwrap();
    files
        .replace_contents(&[b"BYUF", &[0xff; 4096][..]].concat())
        .unwrap();
    files.save().unwrap();
    for damaged in [0, 1, 0] {
        assert!(c.open(damaged).is_err());
        assert!(!c.service.is_spent());
    }
    c.create(2, b"other");
    c.save(b"edited").unwrap();
    assert_eq!(c.open(0), no(Status::Busy));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"edited");
}

#[test]
fn a_lost_reply_is_uncertain_and_never_repeated() {
    let host = host();
    {
        let mut mem = buffers();
        let mut c = Client::start(&host, &mut mem, 1, true);
        c.create(0, b"one");
        host.borrow_mut().lose_commit_reply = true;
        assert_eq!(c.save(b"two"), no(Status::Uncertain));
        host.borrow_mut().lose_commit_reply = false;
        assert!(c.service.is_spent());
        assert!(c.open(0).is_err());
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.revision, 2);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
}

#[test]
fn damaged_sectors_are_refused() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    c.create(1, b"two");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // Object 1 is in the volume cache, object 0 is read from disk.
    {
        let disk = &mut host.borrow_mut().disk.0;
        let first = disk.iter().position(|s| s.starts_with(b"BYUF")).unwrap();
        disk[first + 1][0] ^= 1;
    }
    assert_eq!(c.open(0), no(Status::Damaged));
    // Only that project is refused. The same instance reads and saves others.
    assert!(!c.service.is_spent());
    c.open(1).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    c.save(b"three").unwrap();
}

/// The key service restarted, so the key session is over. A new project could
/// never be stored, and the process has to build a new instance.
#[test]
fn a_lost_key_session_ends_the_instance() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(1, b"other");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    c.create(0, b"one");
    c.ask(ask::EXPORT, 0, 0, 0).unwrap();
    assert_ne!(c.service.asking(), 0);
    host.borrow_mut().keys = Keys::new();
    assert_eq!(c.exact(header(op::LIST, 0, 1), b""), no(Status::Locked));
    // The next request, whatever it is, forgets the open project and its question.
    assert_eq!(c.call(header(op::CLOSE, 0, 0), b""), no(Status::Locked));
    assert_eq!(c.service.asking(), 0);
    let new = c.call(header(op::NEW, 0, 1), b"Later");
    assert_eq!(new, no(Status::Locked));
    assert!(c.service.is_spent());
}

/// The random service refuses request numbers that it has seen. A new process
/// starts above them only in a higher epoch; without one it can read but not
/// save. Nothing is damaged.
#[test]
fn a_restart_beside_a_running_key_service_needs_a_higher_epoch() {
    let host = host();
    {
        let mut mem = buffers();
        Client::start(&host, &mut mem, 1, true).create(0, b"text");
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.open(0).unwrap();
    assert_eq!(c.save(b"new"), no(Status::Locked));
    c.open(0).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
    drop(c);
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    c.save(b"new").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"new");
}

/// The process ends at any request to the volume or the key service, just
/// before or just after it was handled. The next process finds the old project
/// or the new one, never a mixture, and nothing of the previous session.
#[test]
fn a_stop_at_any_request_leaves_the_old_or_the_new_project() {
    type Prepare = fn(&Shared, &mut Client);
    type Act = fn(&mut Client) -> Result<u64, u8>;
    fn close(c: &mut Client) {
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    }
    fn restore(c: &mut Client) -> Result<u64, u8> {
        let h = Header {
            version: 1,
            ..header(op::RESTORE, 0, 0)
        };
        c.call(h, b"").map(|r| r.0.revision)
    }
    fn recover(c: &mut Client) -> Result<u64, u8> {
        let h = Header {
            revision: 3,
            version: 2,
            ..header(op::RECOVER, 0, FIRST)
        };
        c.exact(h, b"").map(|r| r.0.revision)
    }
    let gone = Err(Status::Missing as u8);
    // The text that opens before and after each change.
    type Text = Result<&'static [u8], u8>;
    let changes: [(&str, Prepare, Act, Text, Text); 8] = [
        (
            "save",
            |_, _| {},
            |c| c.save(b"new").map(|r| r.0.revision),
            Ok(b"two"),
            Ok(b"new"),
        ),
        (
            "rename",
            |_, _| {},
            |c| {
                c.call(header(op::SAVE, 0, 0), b"Pears")
                    .map(|r| r.0.revision)
            },
            Ok(b"two"),
            Ok(b"two"),
        ),
        (
            "restore",
            |_, c| {
                c.allow(ask::RESTORE, FIRST, 2, 1);
            },
            restore,
            Ok(b"two"),
            Ok(b"one"),
        ),
        (
            "recover",
            |host, c| {
                close(c);
                let mut other = buffers();
                let mut files = document_in(host, &mut other, PROJECT_DOMAIN);
                files.open(FIRST).unwrap();
                files.replace_contents(b"garbage").unwrap();
                files.save().unwrap();
                c.allow(ask::RECOVER, FIRST, 3, 2);
            },
            recover,
            Err(Status::Damaged as u8),
            Ok(b"two"),
        ),
        (
            "trash",
            |_, c| close(c),
            |c| c.on(op::TRASH, FIRST, 2, b""),
            Ok(b"two"),
            gone,
        ),
        (
            "restore from the trash",
            |_, c| {
                close(c);
                c.on(op::TRASH, FIRST, 2, b"").unwrap();
            },
            |c| c.on(op::UNTRASH, FIRST, 3, b""),
            gone,
            Ok(b"two"),
        ),
        (
            "purge",
            |_, c| {
                close(c);
                c.on(op::TRASH, FIRST, 2, b"").unwrap();
            },
            |c| c.on(op::PURGE, FIRST, 3, b""),
            gone,
            gone,
        ),
        (
            "create",
            |_, c| {
                close(c);
                c.on(op::TRASH, FIRST, 2, b"").unwrap();
                c.on(op::PURGE, FIRST, 3, b"").unwrap();
            },
            |c| {
                c.call(header(op::NEW, 0, FIRST), b"Quince")?;
                c.save(b"first").map(|r| r.0.revision)
            },
            gone,
            Ok(b"first"),
        ),
    ];
    for (change, prepare, act, before, after) in changes {
        let mut seen = Vec::new();
        for stop in 0.. {
            let host = host();
            let (mut mem, mut mem2) = (buffers(), buffers());
            let mut c = Client::projects(&host, &mut mem);
            c.create(FIRST, b"one");
            c.save(b"two").unwrap();
            prepare(&host, &mut c);
            host.borrow_mut().stop = Some(stop);
            let result = catch_unwind(AssertUnwindSafe(|| act(&mut c)));
            let finished = host.borrow_mut().stop.take().is_some();
            assert_eq!(finished, matches!(result, Ok(Ok(_))), "{change} {stop}");
            drop(c);
            // What the kernel has to report to the volume service.
            host.borrow_mut().volume.detach(1);

            let doc = document_in(&host, &mut mem2, PROJECT_DOMAIN);
            let mut c = Client::on_document(&host, doc, 2, true);
            assert!(c.question().is_none());
            assert_eq!(recover(&mut c), refused(Status::NotApproved));
            let project = c.list(FIRST);
            let mut parts = Vec::new();
            match c.open(FIRST) {
                Err(e) => parts.push(Err(e)),
                Ok(_) => {
                    // A handle of the old process with the same count differs
                    // in the epoch alone.
                    let new = c.handle;
                    c.handle = 1 << 32 | new & u64::from(u32::MAX);
                    assert_eq!(c.read(part::MARKDOWN), refused(Status::Stale));
                    c.handle = new;
                    parts.push(c.read(part::MARKDOWN));
                    parts.push(c.read(part::PNG));
                    for version in project.3.into_iter().filter(|v| *v != 0) {
                        let h = Header {
                            version,
                            ..header(op::READ, part::MARKDOWN, 0)
                        };
                        parts.push(c.call(h, b"").map(|r| r.1));
                    }
                    assert_eq!(restore(&mut c), refused(Status::NotApproved));
                    c.save(b"after").unwrap();
                }
            }
            seen.push((project, parts));
            if finished {
                break;
            }
        }
        let new = seen.iter().position(|s| Some(s) == seen.last()).unwrap();
        assert!(new > 0, "{change}");
        assert!(seen[..new].iter().all(|s| *s == seen[0]), "{change}");
        assert!(seen[new..].iter().all(|s| *s == seen[new]), "{change}");
        let text = |s: &(_, Vec<Result<Vec<u8>, u8>>)| s.1[0].clone();
        assert_eq!(text(&seen[0]), before.map(<[u8]>::to_vec), "{change}");
        assert_eq!(text(&seen[new]), after.map(<[u8]>::to_vec), "{change}");
        println!("{change}: {} stops, new from {new}", seen.len() - 1);
    }
}

#[test]
fn a_restore_needs_the_users_permission() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    c.save(b"three").unwrap();
    let refused = no(Status::NotApproved);
    let restore = |version| Header {
        version,
        ..header(op::RESTORE, 0, 0)
    };
    assert_eq!(c.call(restore(1), b""), refused);
    // The service answers at once and tells the shell what it knows itself.
    let n = c.ask(ask::RESTORE, 0, 0, 1).unwrap();
    let name = b"Orchard.byuf".to_vec();
    assert_eq!(
        c.question(),
        Some((ask::RESTORE, n, [0, 3, 1], 2, name.clone()))
    );
    assert_eq!(c.question(), None);
    // Everything else goes on, also an early attempt, and there is one question.
    assert_eq!(c.asked(n), outcome::WAITING);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"three");
    assert_eq!(c.call(restore(1), b""), refused);
    assert_eq!(c.ask(ask::EXPORT, 0, 0, 0), Err(Status::Busy as u8));
    // Only the shell answers, only this question, and only once.
    let yes = Header {
        total: n,
        ..header(op::ANSWER, outcome::ALLOWED, 0)
    };
    assert_eq!(c.exact(yes, b""), no(Status::Invalid));
    assert!(c.raw(SHELL + 1, TAG, &yes.encode()).is_none());
    assert!(c.raw(SHELL, TAG ^ 1, &yes.encode()).is_none());
    assert!(c.raw(SHELL, TAG, &yes.encode()[..HEADER - 1]).is_none());
    let long = [&yes.encode()[..], b"x"].concat();
    assert!(c.raw(SHELL, TAG, &long).is_none());
    let odd = Header { offset: 1, ..yes };
    assert!(c.raw(SHELL, TAG, &odd.encode()).is_none());
    let odd = Header {
        total: n,
        offset: 1,
        ..header(op::ASKED, 0, 0)
    };
    assert_eq!(c.exact(odd, b""), no(Status::Invalid));
    for (number, answer) in [
        (n + 1, outcome::ALLOWED),
        (0, outcome::ALLOWED),
        (n, 0),
        (n, 5),
    ] {
        c.answer(number, answer);
    }
    assert_eq!(c.asked(n), outcome::WAITING);
    c.answer(n, outcome::ALLOWED);
    c.answer(n, outcome::REFUSED);
    assert_eq!((c.asked(n), c.asked(n)), (outcome::ALLOWED, 1));
    assert_eq!(c.asked(n + 1), outcome::WITHDRAWN);
    // It fits one request, and a wrong attempt uses it up.
    assert_eq!(c.call(restore(2), b""), refused);
    assert_eq!(c.call(restore(1), b""), refused);
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
    let export = c.allow(ask::EXPORT, 0, 3, 0);
    assert_eq!(c.call(restore(1), b""), refused);
    assert_eq!(c.asked(export), outcome::WITHDRAWN);
    // It names the open project at its current revision.
    c.revision = 2;
    assert_eq!(c.ask(ask::RESTORE, 0, 0, 1), Err(Status::Stale as u8));
    c.revision = 3;
    // The right one works once.
    let n = c.allow(ask::RESTORE, 0, 3, 1);
    c.call(restore(1), b"").unwrap();
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
    assert_eq!(c.call(restore(3), b""), refused);
    // The shell can do nothing else.
    let read = Header {
        handle: c.handle,
        revision: c.revision,
        ..header(op::READ, part::MARKDOWN, 0)
    };
    for h in [
        read,
        header(op::OPEN, 0, 0),
        header(op::LIST, 0, 0),
        header(op::LOCK, 0, 0),
    ] {
        assert!(c.raw(SHELL, TAG, &h.encode()).is_none());
    }
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
}

/// An older version is authenticated under its own revision before any of it
/// is returned. A damaged one leaves the open project as it is.
#[test]
fn an_older_version_can_be_read_without_a_change() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    let long = "one ".repeat(200);
    c.create(0, long.as_bytes());
    let before = host.borrow().disk.0.clone();
    c.save(b"two").unwrap();
    let second: Vec<usize> = (volume_core::DATA_START as usize..before.len())
        .filter(|i| before[*i] != host.borrow().disk.0[*i])
        .collect();
    c.save(b"three").unwrap();
    let old = |version, part, offset| Header {
        version,
        offset,
        ..header(op::READ, part, 0)
    };
    let (r, first) = c.call(old(1, part::MARKDOWN, 0), b"").unwrap();
    assert_eq!((r.total as usize, first.len()), (long.len(), DATA));
    // The next piece must be of the same version and part.
    let next = DATA as u32;
    for other in [old(2, part::MARKDOWN, next), old(1, part::PNG, next)] {
        assert_eq!(c.call(other, b""), no(Status::Invalid));
    }
    assert_eq!(
        c.call(old(0, part::MARKDOWN, next), b""),
        no(Status::Invalid)
    );
    let (_, more) = c.call(old(1, part::MARKDOWN, next), b"").unwrap();
    assert_eq!([first, more].concat(), &long.as_bytes()[..2 * DATA]);
    assert_eq!(c.call(old(1, part::PNG, 0), b"").unwrap().1, PNG);
    // The current version is not an older one, and neither is one that is gone.
    for version in [3, 9] {
        let r = c.call(old(version, part::MARKDOWN, 0), b"");
        assert_eq!(r, no(Status::Missing));
    }
    assert_eq!((c.revision, stored(&host)), (3, 3));
    // Another object takes the place in the volume cache first.
    for i in second {
        host.borrow_mut().disk.0[i][0] ^= 1;
    }
    let mut fresh = buffers();
    let mut other = document(&host, &mut fresh);
    other.create_available(1, b"note").unwrap();
    other.replace_contents(&[b'x'; 5000]).unwrap();
    other.save().unwrap();
    let r = c.call(old(2, part::MARKDOWN, 0), b"");
    assert_eq!(r, no(Status::Damaged));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"three");
    c.save(b"four").unwrap();
}

/// The shell learns that a question no longer stands, and a late answer or an
/// answer that was not used yet has no effect.
#[test]
fn a_question_ends_with_what_it_is_about() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    c.create(FIRST, b"one");
    c.save(b"two").unwrap();
    type End = fn(&mut Client);
    let ends: [(End, bool); 6] = [
        (|c| drop(c.save(b"next").unwrap()), true),
        (
            |c| drop(c.call(header(op::SAVE, 0, 0), b"Pears").unwrap()),
            true,
        ),
        (
            |c| {
                c.call(header(op::CLOSE, 0, 0), b"").unwrap();
                c.open(FIRST).unwrap();
            },
            true,
        ),
        (
            |c| {
                c.service.undelivered(CLIENT);
                c.open(FIRST).unwrap();
            },
            true,
        ),
        // Nobody is left to tell.
        (|c| c.service.undelivered(SHELL), false),
        // Last: a lock is final.
        (
            |c| drop(c.exact(header(op::LOCK, 0, 0), b"").unwrap()),
            true,
        ),
    ];
    for (i, (end, told)) in ends.into_iter().enumerate() {
        for kind in [ask::RESTORE, ask::EXPORT] {
            if c.service.is_spent() {
                break;
            }
            let older = c.list(FIRST).3[0];
            let version = if kind == ask::EXPORT { 0 } else { older };
            // Allowed and not used yet.
            if i != 5 {
                let n = c.allow(kind, FIRST, c.revision, version);
                // A reminder names it, so that a shell that has ended is found.
                c.service.remind();
                assert_eq!(c.question(), Some((0, n, [0; 3], 0, vec![])), "end {i}");
                end(&mut c);
                assert_eq!(c.asked(n), outcome::WITHDRAWN, "end {i}");
                assert_eq!(c.question(), None);
            }
            // Not answered yet.
            let older = c.list(FIRST).3[0];
            let version = if kind == ask::EXPORT { 0 } else { older };
            let n = c.ask(kind, 0, 0, version).unwrap();
            c.question().unwrap();
            end(&mut c);
            let gone = c.question();
            assert_eq!(gone, told.then(|| (0, n, [0; 3], 0, vec![])), "end {i}");
            c.answer(n, outcome::ALLOWED);
            if !c.service.is_spent() {
                assert_eq!(c.asked(n), outcome::WITHDRAWN, "end {i}");
                let restore = Header {
                    version: older,
                    ..header(op::RESTORE, 0, 0)
                };
                assert_eq!(c.call(restore, b""), no(Status::NotApproved));
            }
        }
    }
    assert!(c.service.is_spent());
}

#[test]
fn an_export_is_allowed_once_and_a_question_can_come_again() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    for answer in [outcome::REFUSED, outcome::WITHDRAWN, outcome::LATER] {
        let n = c.ask(ask::EXPORT, 0, 0, 0).unwrap();
        c.answer(n, answer);
        assert_eq!((c.asked(n), c.asked(n)), (answer, answer));
        // Losing the shell afterwards does not change what it answered.
        c.service.undelivered(SHELL);
        assert_eq!(c.asked(n), answer);
    }
    // An allowed export is one export.
    let revision = c.revision;
    let n = c.allow(ask::EXPORT, 0, revision, 0);
    assert_eq!(c.asked(n), outcome::ALLOWED);
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
    // A shell that lost the message, or has ended, gets the same question.
    let n = c.ask(ask::EXPORT, 0, 0, 0).unwrap();
    let first = c.question().unwrap();
    assert_eq!(first.1, n);
    c.service.remind();
    assert_eq!(c.question(), Some(first));
    c.answer(n, outcome::REFUSED);
    c.service.remind();
    assert_eq!(c.question(), None);
}

#[test]
fn the_shell_has_at_most_one_message_to_read() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    let revision = c.revision;
    let ask = |c: &mut Client| c.ask(ask::EXPORT, 0, 0, 0).unwrap();
    let first = ask(&mut c);
    assert_eq!(c.unconfirmed().unwrap().1, first);
    // The client goes on asking and closing, and nothing more is sent.
    let mut last = first;
    for _ in 0..3 {
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        c.open(0).unwrap();
        last = ask(&mut c);
        assert_eq!(c.unconfirmed(), None);
    }
    // A confirmation of something else, or of the client, does not count.
    c.answer(last, outcome::WAITING);
    let h = Header {
        total: first,
        ..header(op::ANSWER, outcome::WAITING, 0)
    };
    assert_eq!(c.exact(h, b"").map(|_| ()), Err(Status::Invalid as u8));
    // Neither does an answer: only the confirmation says what was read.
    c.answer(first, outcome::ALLOWED);
    assert_eq!(c.unconfirmed(), None);
    // Then only the present state comes, and confirming it answers nothing.
    c.answer(first, outcome::WAITING);
    let export = (ask::EXPORT, last, [0, revision, 0]);
    let shown = c.question().unwrap();
    assert_eq!((shown.0, shown.1, shown.2), export);
    assert_eq!(c.asked(last), outcome::WAITING);
    c.answer(last, outcome::ALLOWED);
    assert_eq!(c.asked(last), outcome::ALLOWED);
}

#[test]
fn a_silent_shell_does_not_keep_the_client_waiting() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    let n = c.ask(ask::EXPORT, 0, 0, 0).unwrap();
    c.unconfirmed().unwrap();
    assert_eq!(c.asked(n), outcome::WAITING);
    c.service.remind();
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
    assert_eq!(c.unconfirmed(), None);
    // It was only slow: it hears that the question is gone.
    c.answer(n, outcome::WAITING);
    c.answer(n, outcome::ALLOWED);
    assert_eq!(c.question(), Some((0, n, [0; 3], 0, vec![])));
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
}

#[test]
fn a_new_shell_starts_without_questions_and_permissions() {
    const NEXT: u64 = SHELL + 1;
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    let answer = |c: &mut Client, sender, number, part| {
        let h = Header {
            total: number,
            ..header(op::ANSWER, part, 0)
        };
        assert!(c.raw(sender, TAG, &h.encode()).is_none());
    };
    // Allowed and not used, then not answered and not even confirmed.
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    let n = c.allow(ask::RESTORE, 0, 2, 1);
    c.service.replace_shell(NEXT);
    assert_eq!(c.asked(n), outcome::WITHDRAWN);
    assert_eq!(c.call(restore, b""), no(Status::NotApproved));
    let n = c.ask(ask::RESTORE, 0, 0, 1).unwrap();
    assert_eq!(c.unconfirmed().unwrap().1, n);
    c.service.replace_shell(SHELL);
    assert_eq!((c.asked(n), c.unconfirmed()), (outcome::WITHDRAWN, None));
    c.service.replace_shell(NEXT);
    // Only the present shell can answer.
    let n = c.ask(ask::RESTORE, 0, 0, 1).unwrap();
    assert_eq!(c.unconfirmed().unwrap().1, n);
    answer(&mut c, SHELL, n, outcome::ALLOWED);
    assert_eq!(c.asked(n), outcome::WAITING);
    answer(&mut c, NEXT, n, outcome::ALLOWED);
    assert_eq!(c.call(restore, b"").map(|(h, _)| h.revision), Ok(3));
    // And without one nobody can.
    c.service.replace_shell(0);
    let refused = Err(Status::NotApproved as u8);
    assert_eq!(c.ask(ask::EXPORT, 0, 0, 0), refused);
}

#[test]
fn without_a_shell_nobody_can_allow_anything() {
    let host = host();
    let mut mem = buffers();
    let doc = document(&host, &mut mem);
    let keys = broker(&host, Some(0), Some(2));
    let mut c = Client {
        rng: Box::new(random(&host, 1)),
        service: Service::new(CLIENT, 0, 1, true, keys, doc),
        handle: 0,
        revision: 0,
    };
    c.create(0, b"one");
    c.save(b"two").unwrap();
    let older = c.list(0).3[0];
    let refused = Err(Status::NotApproved as u8);
    assert_eq!(c.ask(ask::EXPORT, 0, 0, 0), refused);
    assert_eq!(c.ask(ask::RESTORE, 0, 0, older), refused);
    // No answer counts, and the restore itself is refused. The runtime
    // delivers no message without a sender.
    let yes = Header {
        total: 1,
        ..header(op::ANSWER, outcome::ALLOWED, 0)
    };
    assert!(c.raw(SHELL, TAG, &yes.encode()).is_none());
    let restore = Header {
        version: older,
        ..header(op::RESTORE, 0, 0)
    };
    assert_eq!(c.call(restore, b""), no(Status::NotApproved));
    let revision = c.revision;
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.ask(ask::RECOVER, 0, revision, older), refused);
    assert!(c.service.question().is_none());
}

/// The current version cannot be read, so the project never opens. An older
/// version still comes back, and only after the user chose exactly that one.
#[test]
fn an_unreadable_current_version_can_be_replaced_by_an_older_one() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    // Another program with volume access replaces the project.
    let replace = |bytes: &[u8]| {
        let mut other = buffers();
        let mut files = document(&host, &mut other);
        files.open(0).unwrap();
        files.replace_contents(bytes).unwrap();
        files.save().unwrap();
    };
    let recover = |revision, version| Header {
        revision,
        version,
        ..header(op::RECOVER, 0, 0)
    };
    let recovery = |c: &mut Client, revision, version| c.ask(ask::RECOVER, 0, revision, version);
    let refused = no(Status::NotApproved);
    replace(b"garbage");
    // While the project counts as open, only RESTORE with its handle exists.
    assert_eq!(c.exact(recover(3, 2), b""), no(Status::Busy));
    assert_eq!(recovery(&mut c, 3, 2), Err(Status::Busy as u8));
    assert_eq!(c.save(b"mine"), no(Status::Stale));
    assert!(c.open(0).is_err());

    // There is no authenticated name to show, and the shell learns that.
    assert_eq!(c.exact(recover(3, 2), b""), refused);
    let n = recovery(&mut c, 3, 2).unwrap();
    assert_eq!(c.question(), Some((ask::RECOVER, n, [0, 3, 2], 1, vec![])));
    c.answer(n, outcome::REFUSED);
    assert_eq!(c.exact(recover(3, 2), b""), refused);
    // Another attempt uses the permission up.
    let other_object = Header {
        object: 1,
        ..recover(3, 2)
    };
    for other in [other_object, recover(2, 2), recover(3, 1)] {
        c.allow(ask::RECOVER, 0, 3, 2);
        assert!(c.exact(other, b"").is_err());
        assert_eq!(c.exact(recover(3, 2), b""), refused);
    }
    // A version that does not exist, one that is not a project, and a
    // revision that another program moved on change nothing.
    assert_eq!(recovery(&mut c, 3, 9), Err(Status::Missing as u8));
    assert_eq!(recovery(&mut c, 2, 1), Err(Status::Stale as u8));
    c.allow(ask::RECOVER, 0, 3, 2);
    replace(b"more garbage");
    assert_eq!(c.exact(recover(3, 2), b""), no(Status::Stale));
    c.allow(ask::RECOVER, 0, 4, 3);
    assert!(c.exact(recover(4, 3), b"").is_err());
    assert_eq!(stored(&host), 4);
    assert!(!c.service.is_spent());

    c.allow(ask::RECOVER, 0, 4, 2);
    let (r, _) = c.exact(recover(4, 2), b"").unwrap();
    (c.handle, c.revision) = (r.handle, r.revision);
    assert_eq!(r.revision, 5);
    // The replaced bytes are still there.
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(0).unwrap();
    let mut old = [0; 32];
    let n = files.read_history(5, 1, &mut old).unwrap();
    assert_eq!(&old[..n], b"more garbage");
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    // The handle works like any other, and the permission is gone.
    c.save(b"three").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.exact(recover(6, 5), b""), refused);
    // The trash ends a question as well.
    let n = recovery(&mut c, 6, 5).unwrap();
    c.question().unwrap();
    assert_eq!(c.on(op::TRASH, 0, 6, b""), Ok(7));
    assert_eq!(c.question(), Some((0, n, [0; 3], 0, vec![])));
    let h = Header {
        revision: 7,
        ..header(op::UNTRASH, 0, 0)
    };
    c.exact(h, b"").unwrap();
    drop(c);
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"three");
}

/// A restore can be stored when a later step fails. Files must then not hear
/// that nothing changed.
#[test]
fn a_stored_restore_is_never_reported_as_refused() {
    for op in [op::UNTRASH, op::RECOVER] {
        let mut uncertain = 0;
        for limit in 0.. {
            let host = host();
            let mut mem = buffers();
            let mut c = Client::projects(&host, &mut mem);
            c.create(FIRST, b"one");
            c.save(b"two").unwrap();
            c.call(header(op::CLOSE, 0, 0), b"").unwrap();
            let mut h = Header {
                revision: 3,
                ..header(op, 0, FIRST)
            };
            if op == op::UNTRASH {
                assert!(c.on(op::TRASH, FIRST, 2, b"").is_ok());
            } else {
                let mut other = buffers();
                let mut files = document_in(&host, &mut other, PROJECT_DOMAIN);
                files.open(FIRST).unwrap();
                files.replace_contents(b"garbage").unwrap();
                files.save().unwrap();
                h.version = 2;
                c.allow(ask::RECOVER, FIRST, 3, 2);
            }
            {
                let mut host = host.borrow_mut();
                host.unseal_limit = host.unsealed.len() + limit;
            }
            let result = c.exact(h, b"").map(|(r, _)| r.revision);
            host.borrow_mut().unseal_limit = usize::MAX;
            let stored = c.list(FIRST).1 == 4;
            match result {
                Ok(new) => {
                    assert!(stored && new == 4);
                    break;
                }
                Err(e) => assert_eq!(stored, e == Status::Uncertain as u8, "{op} {limit} {e}"),
            }
            uncertain += usize::from(stored);
            assert!(c.open(FIRST).is_ok() || !stored);
        }
        assert!(uncertain > 0, "{op}");
    }
}

/// The disk damaged the current version. Recovery does not read it.
#[test]
fn a_damaged_current_version_can_be_replaced_by_an_older_one() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    let before = host.borrow().disk.0.clone();
    c.put(part::MARKDOWN, b"two");
    c.call(header(op::SAVE, 0, 0), b"Pears").unwrap();
    assert_eq!(c.list(0).4, b"Pears.byuf");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let new = (volume_core::DATA_START as usize..before.len())
        .find(|i| before[*i] != host.borrow().disk.0[*i])
        .unwrap();
    // Another object takes its place in the volume cache.
    c.create(1, b"other");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    host.borrow_mut().disk.0[new][0] ^= 1;
    assert_eq!(c.open(0), no(Status::Damaged));
    let recover = Header {
        revision: 2,
        version: 1,
        ..header(op::RECOVER, 0, 0)
    };
    // The shell that did not get its message does not count as having allowed.
    c.allow(ask::RECOVER, 0, 2, 1);
    c.service.undelivered(SHELL);
    assert_eq!(c.exact(recover, b""), no(Status::NotApproved));
    c.allow(ask::RECOVER, 0, 2, 1);
    let (r, _) = c.exact(recover, b"").unwrap();
    (c.handle, c.revision) = (r.handle, r.revision);
    assert_eq!(c.revision, 3);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    // It comes back with the name it had, not with the one of the damaged version.
    assert_eq!(c.list(0).4, b"Orchard.byuf");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.list(0).4, b"Orchard.byuf");
}

/// Someone changed stored bytes and also corrected the sums of the volume, which
/// are no protection against that. Only the service can find it.
#[test]
fn a_forged_change_anywhere_can_be_recovered() {
    let mut sectors = 0;
    let (mut open, mut name, mut text) = (0, 0, 0);
    for case in 0.. {
        // The parity flag and the number of envelopes, and then each sector.
        let (at, mask) = match case {
            0 => (12, 2),
            1 => (13, 7),
            n => ((n - 2) * SECTOR, 1),
        };
        let host = host();
        let mut mem = buffers();
        let mut c = Client::start(&host, &mut mem, 1, true);
        c.create(0, b"one");
        c.save(b"two").unwrap();
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        let mut bytes = {
            let mut other = buffers();
            let mut files = document(&host, &mut other);
            files.open(0).unwrap();
            files.draft().unwrap().contents.to_vec()
        };
        if at >= bytes.len() {
            break;
        }
        sectors += 1;
        {
            let host = &mut *host.borrow_mut();
            let mut table = *host.volume.table();
            let current = &mut table.entries[0].current;
            let (chunk, sector) = (at / CHUNK, at % CHUNK / SECTOR);
            let place = DATA_START + u64::from(current.chunks[chunk]) * CHUNK_SECTORS;
            let stored = &mut host.disk.0[place as usize + sector];
            assert_eq!(stored[..], bytes[at - at % SECTOR..][..SECTOR]);
            stored[at % SECTOR] ^= mask;
            bytes[at] ^= mask;
            let sum = |b: &[u8]| checksum_update(FNV_OFFSET, b);
            current.sums[chunk] = sum(bytes.chunks(CHUNK).nth(chunk).unwrap());
            current.content_sum = sum(&bytes);
            for i in 0..table::copy_sectors(table.format) {
                let to = table::address(Table::slot(table.generation), i);
                host.disk.0[to as usize] = table.encode_sector(i);
            }
            host.volume = VolumeService::new(17, table, false);
        }
        match (c.open(0).is_ok(), c.list(0).4.is_empty()) {
            (true, false) => {
                text += usize::from(c.read(part::MARKDOWN) == Err(Status::Damaged as u8));
                let _ = c.call(header(op::CLOSE, 0, 0), b"");
            }
            (false, false) => open += 1,
            (false, true) => name += 1,
            (true, true) => panic!("opened without a name"),
        }
        let recover = Header {
            revision: 2,
            version: 1,
            ..header(op::RECOVER, 0, 0)
        };
        c.allow(ask::RECOVER, 0, 2, 1);
        let (r, _) = c
            .exact(recover, b"")
            .unwrap_or_else(|e| panic!("{at}: {e}"));
        (c.handle, c.revision) = (r.handle, r.revision);
        assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
        assert_eq!(c.list(0).3, [2, 1]);
    }
    println!("{sectors} sectors: {open} open, {name} name, {text} text");
    assert!(name > 0 && text > 0);
}

/// One request, key answer or disk read fails, at every place in turn, while the
/// user allowed the recovery of a version that is whole.
#[test]
fn a_passing_fault_never_replaces_a_whole_version() {
    use common::{Fault, FAULT};
    use keyring_core::Status as Key;
    for kind in [
        Fault::Lost,
        Fault::Unanswered,
        Fault::Key(Key::Degraded),
        Fault::Key(Key::Quota),
        Fault::Key(Key::NotReady),
        Fault::Disk,
    ] {
        for n in 0.. {
            let host = host();
            let (mut mem, mut mem2) = (buffers(), buffers());
            let mut c = Client::start(&host, &mut mem, 1, true);
            c.create(0, b"one");
            c.save(b"two").unwrap();
            c.call(header(op::CLOSE, 0, 0), b"").unwrap();
            c.allow(ask::RECOVER, 0, 2, 1);
            {
                // An empty cache, so the disk is really read.
                let host = &mut *host.borrow_mut();
                let table = *host.volume.table();
                host.volume = VolumeService::new(17, table, false);
            }
            let recover = Header {
                revision: 2,
                version: 1,
                ..header(op::RECOVER, 0, 0)
            };
            FAULT.with(|f| f.set(Some((kind, n))));
            let result = c.exact(recover, b"");
            let fired = FAULT.with(Cell::take).is_none();
            assert_eq!(stored(&host), 2);
            if !fired {
                assert!(n > 0);
                assert_eq!(result, no(Status::Invalid));
                break;
            }
            assert!(result.is_err());
            let mut c = Client::start(&host, &mut mem2, 2, true);
            c.open(0).unwrap();
            assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
        }
    }
}

/// Another program replaced the project. Returns the client that made it.
fn spoiled(mem: &mut [Vec<u8>; 3]) -> (Shared, Client<'_>) {
    let host = host();
    let mut c = Client::start(&host, mem, 1, true);
    c.create(0, b"one");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(0).unwrap();
    files.replace_contents(b"garbage").unwrap();
    files.save().unwrap();
    (host, c)
}
fn stored(host: &Shared) -> u64 {
    let mut other = buffers();
    let mut files = document(host, &mut other);
    files.open(0).unwrap();
    files.draft().unwrap().loaded_revision
}

#[test]
fn a_failed_recovery_keeps_every_stored_version() {
    let recover = Header {
        revision: 2,
        version: 1,
        ..header(op::RECOVER, 0, 0)
    };
    let allow = |c: &mut Client, object| c.allow(ask::RECOVER, object, 2, 1);
    // Keys that would not survive a restart.
    let (mut mem, mut mem2) = (buffers(), buffers());
    let (host, _) = spoiled(&mut mem);
    let mut c = Client::start(&host, &mut mem2, 2, false);
    let question = c.ask(ask::RECOVER, 0, 2, 1);
    assert_eq!(question, Err(Status::NotDurable as u8));
    assert_eq!(c.exact(recover, b""), no(Status::NotDurable));
    assert_eq!(stored(&host), 2);
    // A lock ends the permission.
    let (host, mut c) = spoiled(&mut mem);
    allow(&mut c, 0);
    c.exact(header(op::LOCK, 0, 0), b"").unwrap();
    assert_eq!(c.exact(recover, b""), no(Status::Locked));
    let question = c.ask(ask::RECOVER, 0, 2, 1);
    assert_eq!(question, Err(Status::Locked as u8));
    assert_eq!(stored(&host), 2);
    // The project does open, so there is nothing to recover.
    let (host, mut c) = spoiled(&mut mem);
    c.create(1, b"good");
    c.save(b"better").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let good = |h| Header { object: 1, ..h };
    allow(&mut c, 1);
    assert_eq!(c.exact(good(recover), b""), no(Status::Invalid));
    // Nor when the key service is what fails.
    allow(&mut c, 1);
    host.borrow_mut().keys = Keys::new();
    assert_eq!(c.exact(good(recover), b""), no(Status::Locked));
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(1).unwrap();
    assert_eq!(files.draft().unwrap().loaded_revision, 2);
    // The keys are gone.
    let (host, mut c) = spoiled(&mut mem);
    allow(&mut c, 0);
    host.borrow_mut().keys = Keys::new();
    assert!(c.exact(recover, b"").is_err());
    assert_eq!(stored(&host), 2);
    // The reply to the commit is lost: stored once and never repeated.
    let (host, mut c) = spoiled(&mut mem);
    allow(&mut c, 0);
    host.borrow_mut().lose_commit_reply = true;
    assert_eq!(c.exact(recover, b""), no(Status::Uncertain));
    host.borrow_mut().lose_commit_reply = false;
    assert!(c.service.is_spent());
    assert_eq!(stored(&host), 3);
    let mut c = Client::start(&host, &mut mem2, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
}

impl Client<'_> {
    /// LIST: state, revision, content revision, retained versions and name.
    fn list(&mut self, object: u64) -> (u8, u64, u64, [u64; 2], Vec<u8>) {
        let frame = header(op::LIST, 0, object).encode();
        let reply = self.raw(CLIENT, TAG, &frame).unwrap();
        let (h, body) = Header::decode(&reply).unwrap();
        assert_eq!((h.op, h.status, h.handle), (op::LIST, 0, 0));
        let (l, name) = Listed::decode(body).unwrap_or_default();
        (h.part, h.revision, h.version, l.retained, name.to_vec())
    }
    fn on(&mut self, op: u8, object: u64, revision: u64, data: &[u8]) -> Result<u64, u8> {
        let h = Header {
            revision,
            ..header(op, 0, object)
        };
        self.exact(h, data).map(|(r, _)| r.revision)
    }
}
fn refused<T>(s: Status) -> Result<T, u8> {
    Err(s as u8)
}

#[test]
fn listing_reads_each_footer_byte_once_per_request() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    c.create(FIRST, &noise(24_000));
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    for _ in 0..2 {
        common::READS.set(Some(Vec::new()));
        let frame = header(op::LIST, 0, FIRST).encode();
        let reply = c.raw(CLIENT, TAG, &frame).unwrap();
        let reads = common::READS.take().unwrap();
        let (h, body) = Header::decode(&reply).unwrap();
        assert_eq!(h.part, state::STORED);
        assert_eq!(Listed::decode(body).unwrap().1, b"Orchard.byuf");
        let footer = u64::from(h.total) - 512;
        // A footer spans several volume messages. Check every offset, not just the sum.
        let requested = reads
            .iter()
            .flat_map(|&(at, n)| at.max(footer)..at + u64::from(n));
        eprintln!("{} volume reads", reads.len());
        assert!(requested.eq(footer..u64::from(h.total)));
    }
}

#[test]
fn projects_are_listed_renamed_trashed_restored_and_purged() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    assert_eq!(c.list(FIRST), Default::default());
    c.create(FIRST, b"one");
    c.save(b"two").unwrap();
    let name = b"Orchard.byuf".to_vec();
    // Only an open project counts as authenticated.
    assert_eq!(c.list(FIRST), (state::OPEN, 2, 2, [1, 0], name));
    // Nothing here touches the open project.
    for op in [op::TRASH, op::PURGE] {
        assert_eq!(c.on(op, FIRST, 2, b""), refused(Status::Busy));
    }
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();

    // A new name is a new version in the place of the current one.
    c.open(FIRST).unwrap();
    for bad in [&b" "[..], &[b'x'; 28], b"a/b", b"\xff"] {
        assert_eq!(c.call(header(op::SAVE, 0, 0), bad), no(Status::Invalid));
    }
    // The limit counts bytes: nine times three fit, ten times do not.
    let nine = "\u{20ac}".repeat(9);
    let ten = "\u{20ac}".repeat(10);
    assert_eq!(
        c.call(header(op::SAVE, 0, 0), ten.as_bytes()),
        no(Status::Invalid)
    );
    assert_eq!(c.revision, 2);
    c.call(header(op::SAVE, 0, 0), nine.as_bytes()).unwrap();
    assert_eq!(c.list(FIRST).4, [nine.as_bytes(), b".byuf"].concat());
    c.call(header(op::SAVE, 0, 0), b"Pears").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // Two renames later the older text is still there.
    assert_eq!(
        c.list(FIRST),
        (state::STORED, 4, 4, [1, 0], b"Pears.byuf".to_vec())
    );

    // Trash and back, while another project stays open and usable.
    c.create(FIRST + 1, b"other");
    assert_eq!(c.on(op::TRASH, FIRST, 3, b""), refused(Status::Stale));
    assert_eq!(c.on(op::TRASH, FIRST, 4, b""), Ok(5));
    assert_eq!(c.on(op::TRASH, FIRST, 5, b""), refused(Status::Missing));
    assert_eq!(
        c.list(FIRST),
        (state::TRASH, 5, 4, [0, 0], b"Pears.byuf".to_vec())
    );
    assert_eq!(c.on(op::UNTRASH, FIRST, 5, b""), refused(Status::Busy));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"other");
    c.save(b"still here").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert!(c.open(FIRST).is_err());
    // A new project does not take the place of one in the trash.
    let new = c.call(header(op::NEW, 0, FIRST), b"Plums");
    assert_eq!(new, no(Status::Occupied));
    assert_eq!(c.on(op::UNTRASH, FIRST, 4, b""), refused(Status::Stale));
    let h = Header {
        revision: 5,
        ..header(op::UNTRASH, 0, FIRST)
    };
    let (r, _) = c.exact(h, b"").unwrap();
    (c.handle, c.revision) = (r.handle, r.revision);
    assert_eq!(c.revision, 6);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    c.save(b"three").unwrap();
    assert_eq!(c.list(FIRST).4, b"Pears.byuf");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();

    // Only something in the trash can be purged. Its place is free again.
    assert_eq!(c.on(op::PURGE, FIRST, 7, b""), refused(Status::Stale));
    assert_eq!(c.on(op::TRASH, FIRST, 7, b""), Ok(8));
    assert_eq!(c.on(op::PURGE, FIRST, 7, b""), refused(Status::Stale));
    assert_eq!(c.on(op::PURGE, FIRST, 8, b""), Ok(9));
    assert_eq!(c.list(FIRST).0, state::FREE);
    assert_eq!(c.on(op::UNTRASH, FIRST, 9, b""), refused(Status::Stale));
    c.create(FIRST, b"new");
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"new");
    // An object outside the domain is out of reach.
    assert_eq!(c.on(op::TRASH, 8, 1, b""), refused(Status::Unavailable));
}

/// The volume and the disk never see a name, and its length does not show.
#[test]
fn a_name_is_only_readable_inside_the_project() {
    let host = host();
    let mut mem = buffers();
    host.borrow_mut().disk.1 = Some(Vec::new());
    let mut c = Client::projects(&host, &mut mem);
    let mut sizes = Vec::new();
    for (object, name) in [(FIRST, "Q"), (FIRST + 1, "Salary letter to the bank")] {
        c.call(header(op::NEW, 0, object), name.as_bytes()).unwrap();
        c.save(b"text").unwrap();
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        let (r, _) = c
            .exact(header(op::LIST, 0, object), b"")
            .expect("the list works");
        sizes.push(r.total);
        assert_eq!(c.list(object).4, format!("{name}.byuf").as_bytes());
    }
    assert_eq!(sizes[0], sizes[1]);
    c.open(FIRST + 1).unwrap();
    c.call(header(op::SAVE, 0, 0), b"Letter to the doctor")
        .unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.on(op::TRASH, FIRST + 1, 2, b""), Ok(3));
    assert_eq!(c.list(FIRST + 1).4, b"Letter to the doctor.byuf");
    let host = host.borrow();
    let writes = host.disk.1.as_ref().unwrap();
    for (_, sector) in writes {
        for word in [&b"Salary"[..], b"doctor", b"Letter"] {
            assert!(!sector.windows(word.len()).any(|w| w == word));
        }
    }
    let neutral = b"protected-25.byuf";
    let mut written = writes.iter();
    assert!(written.any(|(_, s)| s.windows(neutral.len()).any(|w| w == neutral)));
}

#[test]
fn a_layout_of_a_newer_version_is_never_replaced_by_an_older_one() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    // Text that does not compress, so that the file takes more than one chunk.
    let mut x = 1u32;
    let text: Vec<u8> = (0..9000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            b' ' + (x >> 24) as u8 % 90
        })
        .collect();
    c.create(FIRST, &text);
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // The same bytes with another layout name, stored as the next version.
    let mut other = buffers();
    let mut files = document_in(&host, &mut other, PROJECT_DOMAIN);
    files.open(FIRST).unwrap();
    let mut stored = files.draft().unwrap().contents.to_vec();
    stored[8..12].copy_from_slice(b"PRV2");
    files.replace_contents(&stored).unwrap();
    files.save().unwrap();
    let before = host.borrow().disk.0.clone();
    assert_eq!(c.open(FIRST), Err(Status::Unsupported as u8));
    let listed = c.list(FIRST);
    assert_eq!((listed.0, listed.4), (state::STORED, vec![]));
    let asked = c.ask(ask::RECOVER, FIRST, 2, 1);
    assert_eq!(asked, Err(Status::Unsupported as u8));
    assert!(host.borrow().disk.0 == before);
    // Damage behind the first chunk does not hide the layout name.
    {
        let host = &mut *host.borrow_mut();
        let table = *host.volume.table();
        let current = &table.entries[FIRST as usize].current;
        assert!(stored.len() > 2 * CHUNK);
        let last = (stored.len() - 1) / CHUNK;
        let place = DATA_START + u64::from(current.chunks[last]) * CHUNK_SECTORS;
        host.disk.0[place as usize][0] ^= 1;
        host.volume = VolumeService::new(17, table, false);
    }
    assert_eq!(c.open(FIRST), Err(Status::Damaged as u8));
    let asked = c.ask(ask::RECOVER, FIRST, 2, 1);
    assert_eq!(asked, Err(Status::Unsupported as u8));
}

#[test]
fn a_list_leaves_the_open_project_and_its_upload_alone() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    for object in [FIRST, FIRST + 1, FIRST + 2] {
        c.create(object, b"text");
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    }
    assert_eq!(c.on(op::TRASH, FIRST + 2, 1, b""), Ok(2));
    c.open(FIRST).unwrap();
    c.put(part::MARKDOWN, b"edited");
    // A damaged project in the list shows no name and hides no other one.
    let mut other = buffers();
    let mut files = document_in(&host, &mut other, PROJECT_DOMAIN);
    files.open(FIRST + 1).unwrap();
    let stored = files.draft().unwrap().contents.to_vec();
    files.replace_contents(&stored).unwrap();
    files.rename_draft(b"copy").unwrap();
    files.save().unwrap();
    assert_eq!(c.list(FIRST).4, b"Orchard.byuf");
    let damaged = c.list(FIRST + 1);
    assert_eq!((damaged.0, damaged.4), (state::STORED, vec![]));
    assert_eq!(c.search(FIRST + 1, b"x"), Err(Status::Damaged as u8));
    assert_eq!(c.list(FIRST + 2).4, b"Orchard.byuf");
    c.call(header(op::SAVE, 0, 0), b"").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"edited");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // It can still go to the trash, but it cannot get another name.
    assert_eq!(c.open(FIRST + 1), no(Status::Access));
    let revision = c.list(FIRST + 1).1;
    assert!(c.on(op::TRASH, FIRST + 1, revision, b"").is_ok());
    // A key service that does not answer is no damage: the list fails.
    host.borrow_mut().keys = Keys::new();
    let silent = c.search(FIRST, b"x").unwrap_err();
    assert_ne!(silent, Status::Damaged as u8);
    assert!(c.exact(header(op::LIST, 0, FIRST), b"").is_err());
}

/// Renames never push out the older text, and a restore keeps the new name.
#[test]
fn older_texts_survive_every_rename() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    c.create(FIRST, b"one");
    c.save(b"two").unwrap();
    c.save(b"three").unwrap();
    for name in ["Pears", "Plums", "Figs", "Dates"] {
        c.call(header(op::SAVE, 0, 0), name.as_bytes()).unwrap();
    }
    assert_eq!(
        c.list(FIRST),
        (state::OPEN, 7, 7, [2, 1], b"Dates.byuf".to_vec())
    );
    c.allow(ask::RESTORE, FIRST, 7, 1);
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    c.call(restore, b"").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
    assert_eq!(c.list(FIRST).4, b"Dates.byuf");
    // Text and name together are one version like any other.
    c.put(part::MARKDOWN, b"four");
    c.call(header(op::SAVE, 0, 0), b"Limes").unwrap();
    assert_eq!(
        c.list(FIRST),
        (state::OPEN, 9, 9, [8, 7], b"Limes.byuf".to_vec())
    );
}

/// After a power cut at any write there is the old or the new name, always
/// with the whole text and the older version.
#[test]
fn a_power_cut_during_a_rename_leaves_the_old_or_the_new_name() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    c.create(FIRST, b"one");
    c.save(b"two").unwrap();
    let before = {
        let mut h = host.borrow_mut();
        h.disk.1 = Some(Vec::new());
        h.disk.0.clone()
    };
    c.call(header(op::SAVE, 0, 0), b"Pears").unwrap();
    drop(c);
    let writes = host.borrow_mut().disk.1.take().unwrap();
    assert!(writes.len() > 8, "{}", writes.len());
    let mut names = Vec::new();
    for cut in 0..=writes.len() {
        {
            let mut h = host.borrow_mut();
            h.disk.0.clone_from(&before);
            for (sector, data) in &writes[..cut] {
                h.disk.0[*sector] = *data;
            }
            let mut table = Table::EMPTY;
            table::recover(&mut h.disk, &mut table).unwrap();
            h.volume = volume_core::service::Service::new(17, table, false);
        }
        let mut mem = buffers();
        let mut c = Client::projects(&host, &mut mem);
        let (_, _, _, retained, name) = c.list(FIRST);
        assert_eq!(retained, [1, 0], "cut {cut}");
        c.open(FIRST).unwrap();
        assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two", "cut {cut}");
        assert_eq!(c.read(part::PNG).unwrap(), PNG);
        names.push(name);
    }
    let new = names.iter().position(|n| n == b"Pears.byuf").unwrap();
    assert!(new > 0 && names[..new].iter().all(|n| n == b"Orchard.byuf"));
    assert!(names[new..].iter().all(|n| n == b"Pears.byuf"));
}

#[test]
fn an_unreadable_project_can_be_trashed_but_not_brought_back() {
    let mut mem = buffers();
    let (host, mut c) = spoiled(&mut mem);
    assert_eq!(c.on(op::TRASH, 0, 2, b""), Ok(3));
    let before = c.list(0);
    assert_eq!((before.0, before.2), (state::TRASH, 2));
    // Nothing is written when the kept content is not authentic.
    assert!(c.on(op::UNTRASH, 0, 3, b"").is_err());
    assert_eq!(c.list(0), before);
    assert!(!c.service.is_spent());

    // An old copy in the place of the newest version is refused as well.
    c.create(1, b"old");
    c.save(b"new").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(1).unwrap();
    let mut old = vec![0; MAX_LENGTH];
    let n = files.read_history(2, 1, &mut old).unwrap();
    files.replace_contents(&old[..n]).unwrap();
    files.save().unwrap();
    assert_eq!(c.on(op::TRASH, 1, 3, b""), Ok(4));
    assert_eq!(c.on(op::UNTRASH, 1, 4, b""), refused(Status::Access));
    assert_eq!(c.list(1).0, state::TRASH);
}

#[test]
fn a_lost_reply_while_restoring_from_the_trash_loses_nothing() {
    let host = host();
    let (mut mem, mut mem2) = (buffers(), buffers());
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.on(op::TRASH, 0, 1, b""), Ok(2));
    host.borrow_mut().lose_commit_reply = true;
    assert_eq!(c.on(op::UNTRASH, 0, 2, b""), refused(Status::Uncertain));
    host.borrow_mut().lose_commit_reply = false;
    assert!(c.service.is_spent());
    let mut c = Client::start(&host, &mut mem2, 2, true);
    c.open(0).unwrap();
    assert_eq!(
        (c.revision, c.read(part::MARKDOWN).unwrap()),
        (3, b"one".to_vec())
    );
}

#[test]
fn a_lost_reply_closes_only_what_that_peer_had_open() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    // The shell: its answer is void, the project stays open.
    c.allow(ask::RESTORE, 0, 2, 1);
    c.service.undelivered(SHELL);
    assert_eq!(c.call(restore, b""), no(Status::NotApproved));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    // The client: its handle and what it had not saved are gone.
    c.put(part::MARKDOWN, b"unsaved");
    c.service.undelivered(CLIENT);
    assert_eq!(c.read(part::MARKDOWN), Err(Status::Stale as u8));
    assert!(!c.service.is_spent());
    c.open(0).unwrap();
    assert_eq!(c.revision, 2);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
}

#[test]
fn search_finds_a_piece_of_the_stored_text_in_any_case() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    let text = "# Größe\n\nThe apple\ttree, **apple**-pie; İstanbul 2026.\r\nend";
    c.create(0, text.as_bytes());
    for word in [
        "größe",
        "GRÖßE",
        "the",
        "tree",
        "Apple",
        "pie",
        "İstanbul",
        "2026",
        "end",
    ] {
        assert_eq!(c.search(0, word.as_bytes()), Ok(true), "{word}");
    }
    for word in ["PP", "**-p", "apple\tTREE", "# g", "end"] {
        assert_eq!(c.search(0, word.as_bytes()), Ok(true), "{word}");
    }
    // One character at a time: no other spelling of a word is found.
    assert_eq!(c.search(0, "GRÖSSE".as_bytes()), Ok(false));
    assert_eq!(c.search(0, b"istanbul"), Ok(false));
    for word in ["pear", "apple tree", "endx", "-"] {
        let found = text.contains(word);
        assert_eq!(c.search(0, word.as_bytes()), Ok(found), "{word}");
    }
    for word in [&b""[..], b"\xff"] {
        assert_eq!(c.search(0, word), Err(Status::Invalid as u8), "{word:?}");
    }
    // Another project is searched while this one is open with unsaved text,
    // and that text is not stored yet. A free place is not searched.
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    c.create(1, b"plum");
    c.put(part::MARKDOWN, b"cherry");
    assert_eq!(c.search(0, b"apple"), Ok(true));
    assert_eq!(c.search(1, b"plum"), Ok(true));
    assert_eq!(c.search(1, b"cherry"), Ok(false));
    c.call(header(op::SAVE, 0, 0), b"").unwrap();
    assert_eq!(c.search(1, b"cherry"), Ok(true));
    assert_eq!(c.search(2, b"plum"), Err(Status::Missing as u8));
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // Neither is a project in the trash.
    assert_eq!(c.on(op::TRASH, 1, 2, b""), Ok(3));
    assert_eq!(c.search(1, b"cherry"), Err(Status::Missing as u8));
    c.open(0).unwrap();
    // It follows every save, and a text without words is allowed.
    for text in ["pear", "", "---\n"] {
        c.save(text.as_bytes()).unwrap();
        assert_eq!(c.search(0, b"apple"), Ok(false));
        assert_eq!(c.search(0, b"pear"), Ok(text == "pear"));
    }
    assert_eq!(c.save(b"\xff"), no(Status::Invalid));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"---\n");
    // A question to the user stays, and nothing answers after a lock.
    let n = c.ask(ask::EXPORT, 0, 0, 0).unwrap();
    assert_eq!(c.search(0, b"-"), Ok(true));
    assert_eq!(c.asked(n), outcome::WAITING);
    c.exact(header(op::LOCK, 0, 0), b"").unwrap();
    assert_eq!(c.search(0, b"-"), Err(Status::Locked as u8));
}

/// Heap of the service for the largest project, without the three volume
/// buffers of 64 KiB and without the stack. Includes the host fixtures.
#[test]
fn the_largest_project_stays_within_the_memory_budget() {
    const OBJECT: u64 = (PROJECT_DOMAIN * PER_DOMAIN) as u64;
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    let all = image(MAX_BYTES);
    let start = HEAP.get().0;
    HEAP.set((start, start));
    let largest = (1024..MAX_BYTES - 1024).rev().step_by(256).find(|n| {
        c.call(header(op::NEW, 0, OBJECT), b"Orchard").unwrap();
        c.put(part::PNG, &all[..*n]);
        match c.save(b"text") {
            Ok(_) => return true,
            Err(e) => assert_eq!(e, Status::TooLarge as u8),
        }
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        false
    });
    let largest = largest.unwrap();
    assert!(largest > 56 * 1024, "{largest}");
    assert!(c.read(part::PNG).unwrap() == all[..largest]);
    let before = HEAP.get().1 - start;
    c.save(b"second").unwrap();
    c.allow(ask::RESTORE, OBJECT, 2, 1);
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    c.call(restore, b"").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
    assert!(c.read(part::PNG).unwrap() == all[..largest]);
    // Text of the largest size needs the compressor as well.
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let text = prose(MAX_BYTES - PNG.len());
    c.create(OBJECT + 1, &text);
    c.save(b"second").unwrap();
    c.allow(ask::RESTORE, OBJECT + 1, 2, 1);
    c.call(restore, b"").unwrap();
    assert!(c.read(part::MARKDOWN).unwrap() == text);
    // Text that cannot be compressed, with thousands of different words. Its
    // index does not fit beside it, and the save and search do not need it.
    let text = noise(MAX_BYTES - PNG.len() - 10);
    c.save(&text).unwrap();
    assert!(c.read(part::MARKDOWN).unwrap() == text);
    let last = text
        .split(|b| !b.is_ascii_alphanumeric())
        .rfind(|w| w.len() > 4);
    for (term, found) in [(last.unwrap(), true), (b"absent", false)] {
        assert_eq!(c.search(OBJECT + 1, term), Ok(found));
    }
    // The most words that fit, which costs the index the most memory.
    let words = b"a ".repeat(MAX_BYTES / 2);
    c.save(&words).unwrap();
    assert!(c.read(part::MARKDOWN).unwrap() == words);
    let peak = HEAP.get().1 - start;
    println!(
        "image {largest} bytes, heap peak {before} bytes, with text and restores {peak} bytes"
    );
    assert!(peak < 1024 * 1024, "{peak}");
}

#[test]
fn reading_compressed_text_keeps_only_one_plaintext_buffer() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    let text = vec![b'x'; 48_000];
    c.create((PROJECT_DOMAIN * PER_DOMAIN) as u64, &text);
    // Measure the first reply. Later replies use the same authenticated part.
    let start = HEAP.get().0;
    HEAP.set((start, start));
    let (reply, first) = c.call(header(op::READ, part::MARKDOWN, 0), b"").unwrap();
    let peak = HEAP.get().1 - start;
    assert_eq!(reply.total as usize, text.len());
    assert!(!first.is_empty());
    assert_eq!(first, text[..first.len()]);
    println!("first reply heap peak {peak} bytes above baseline");
    assert!(peak < 2 * text.len() as isize, "{peak}");
}

/// The project domain has room for eight projects of the largest size with
/// their older versions, so a save never fails for lack of space.
#[test]
fn eight_of_the_largest_projects_can_always_be_saved() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    let picture = image(60_000);
    let first = (PROJECT_DOMAIN * PER_DOMAIN) as u64;
    let objects = first..first + PER_DOMAIN as u64;
    for round in 0..5u8 {
        for object in objects.clone() {
            if round == 0 {
                c.call(header(op::NEW, 0, object), b"Orchard").unwrap();
                c.put(part::PNG, &picture);
            } else {
                c.open(object).unwrap();
            }
            c.save(&[b'a' + round]).unwrap();
            c.call(header(op::CLOSE, 0, 0), b"").unwrap();
        }
    }
    // Trashed projects keep their place until they are purged.
    assert_eq!(c.on(op::TRASH, first, 5, b""), Ok(6));
    assert!(objects.clone().all(|o| c.list(o).0 != state::FREE));
    let new = c.call(header(op::NEW, 0, first), b"Ninth");
    assert_eq!(new, no(Status::Occupied));
    assert_eq!(c.on(op::PURGE, first, 6, b""), Ok(7));
    c.create(first, b"ninth");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    for object in objects.skip(1) {
        let (_, revision, _, retained, _) = c.list(object);
        assert_eq!((revision, retained), (5, [4, 3]));
        c.open(object).unwrap();
        assert_eq!(c.read(part::MARKDOWN).unwrap(), b"e");
        assert!(c.read(part::PNG).unwrap() == picture);
        c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    }
}

/// Outside the project domain other documents can take the room. The save is
/// then refused and nothing is lost.
#[test]
fn a_full_volume_refuses_the_save_and_keeps_the_project() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    let text = b"first".to_vec();
    c.call(header(op::NEW, 0, 0), b"Orchard").unwrap();
    c.put(part::PNG, &image(36_000));
    c.save(&text).unwrap();
    for _ in 0..5 {
        c.save(&text).unwrap();
    }
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(0).unwrap();
    let stored = files.draft().unwrap().contents.to_vec();
    // Ten of the 40 chunks of this domain, so four versions fit exactly.
    assert!((36_865..=40_960).contains(&stored.len()));
    files.release().unwrap();
    files.create_available(1, b"note").unwrap();
    files.replace_contents(b"small").unwrap();
    files.save().unwrap();
    assert_eq!(c.save(&text), no(Status::Full));
    assert!(!c.service.is_spent());
    assert!(c.read(part::MARKDOWN).unwrap() == text);
    files.release().unwrap();
    files.open(0).unwrap();
    assert!(files.draft().unwrap().contents == stored);
    // A smaller edit still fits in the same instance.
    c.put(part::PNG, PNG);
    c.save(b"shorter").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"shorter");

    // Above the limit both create and save are refused before any write.
    let large = image(MAX_BYTES - 1024);
    let revision = c.revision;
    c.put(part::PNG, &large);
    assert_eq!(c.save(b"text"), no(Status::TooLarge));
    assert_eq!(c.revision, revision);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"shorter");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    c.call(header(op::NEW, 0, 2), b"Orchard").unwrap();
    c.put(part::PNG, &large);
    assert_eq!(c.save(b"text"), no(Status::TooLarge));
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.open(2), no(Status::Missing));
}

#[test]
fn a_burst_of_saves_is_refused_without_closing_the_project() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"first");
    host.borrow_mut().tick = 0;
    let mut last = b"first".to_vec();
    let refused = (0..64u8).find_map(|n| {
        let text = [b'a' + n % 26; 9];
        let result = c.save(&text).err();
        if result.is_none() {
            last = text.to_vec();
        }
        result
    });
    assert_eq!(refused, Some(Status::Busy as u8));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), last);
    // A second later the same save succeeds.
    host.borrow_mut().ticks += 100;
    c.save(b"later").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"later");
}

/// Long random sessions of Files, the shell and a program that damages stored
/// projects. A small model knows what every revision contained and what the
/// user allowed. The service may refuse anything, but it never returns other
/// text and never replaces a version without a matching permission.
#[test]
fn random_sessions_follow_the_model() {
    let mut done = [0; 5];
    for seed in 1..=RANDOM_SESSIONS {
        random_session(seed, &mut done);
    }
    // The sessions did reach what they are about.
    assert!(done.iter().all(|n| *n > 0), "{done:?}");
}
const RANDOM_SESSIONS: u64 = 12;
fn random_session(mut seed: u64, done: &mut [u32; 5]) {
    seed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut below = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) % n
    };
    let host = host();
    let (mut mem, mut other) = (buffers(), buffers());
    let mut c = Client::projects(&host, &mut mem);
    // The text of every revision that the service wrote. A damaged one is not here.
    let mut texts = std::collections::BTreeMap::<(u64, u64), Vec<u8>>::new();
    let mut open = None::<u64>;
    // Number, kind, object, revision and version of the last question.
    let mut asked = (0, 0, [0; 3]);
    let mut allowed = false;
    let mut next = None;
    for step in 0..400 {
        // Mostly plausible requests, or no permission is ever used.
        let object = match below(3) {
            0 => open.unwrap_or(FIRST),
            1 if asked.0 != 0 => asked.2[0],
            _ => FIRST + below(3),
        };
        let (_, stored, _, older, _) = c.list(object);
        let version = [older[0], older[0], older[1], stored, below(9)][below(5) as usize];
        let text = format!("text {step} of {object}").into_bytes();
        let current = c.revision;
        // Usually go on with the last question.
        let choice = below(16);
        match next.take().filter(|_| below(4) > 0).unwrap_or(choice) {
            0 | 1 => {
                if c.open(object).is_ok() {
                    (open, allowed) = (Some(object), false);
                }
            }
            2 => {
                if c.call(header(op::NEW, 0, object), b"Plums").is_ok() {
                    (open, allowed) = (None, false);
                    if c.save(&text).is_ok() {
                        open = Some(object);
                        texts.insert((object, c.revision), text);
                    }
                }
            }
            3 | 4 => {
                if let Some(object) = open {
                    if c.save(&text).is_ok() {
                        allowed = false;
                        texts.insert((object, c.revision), text);
                    }
                }
            }
            5 => {
                if let Some(object) = open {
                    if c.call(header(op::SAVE, 0, 0), b"Pears").is_ok() {
                        allowed = false;
                        let same = texts[&(object, current)].clone();
                        texts.insert((object, c.revision), same);
                    }
                }
            }
            6 => {
                if c.call(header(op::CLOSE, 0, 0), b"").is_ok() {
                    (open, allowed) = (None, false);
                }
            }
            7 | 8 => {
                let kind = match below(4) {
                    0 => 1 + below(3) as u8,
                    1 => ask::EXPORT,
                    _ if open.is_some() => ask::RESTORE,
                    _ => ask::RECOVER,
                };
                let version = if kind == ask::EXPORT { 0 } else { version };
                if let Ok(n) = c.ask(kind, object, stored, version) {
                    allowed = false;
                    let about = match open {
                        Some(object) if kind != ask::RECOVER => [object, current, version],
                        _ => [object, stored, version],
                    };
                    let shown = c.question().unwrap();
                    assert_eq!((shown.0, shown.1, shown.2), (kind, n, about));
                    asked = (n, kind, about);
                    next = Some(9);
                }
            }
            9 | 10 => {
                let wrong = below(4) == 0;
                let answer = 1 + (below(6) as u8).saturating_sub(3);
                let waiting = c.asked(asked.0) == outcome::WAITING;
                c.answer(asked.0 + u32::from(wrong), answer);
                if waiting && !wrong {
                    allowed = answer == outcome::ALLOWED;
                    next = Some(if asked.1 == ask::EXPORT { 15 } else { 11 });
                }
            }
            11 | 12 => {
                let recover = open.is_none();
                let version = if below(4) > 0 { asked.2[2] } else { version };
                let mut h = header(if recover { op::RECOVER } else { op::RESTORE }, 0, 0);
                h.version = version;
                let (object, kind, before) = match open {
                    Some(object) => (object, ask::RESTORE, current),
                    None => (object, ask::RECOVER, stored),
                };
                let result = if recover {
                    (h.object, h.revision) = (object, stored);
                    c.exact(h, b"")
                } else {
                    c.call(h, b"")
                };
                if let Ok((r, _)) = result {
                    (c.handle, c.revision) = (r.handle, r.revision);
                    assert!(allowed, "step {step}");
                    assert_eq!((kind, [object, before, version]), (asked.1, asked.2));
                    assert_eq!(recover, !texts.contains_key(&(object, before)));
                    let same = texts[&(object, version)].clone();
                    texts.insert((object, c.revision), same);
                    open = Some(object);
                    done[usize::from(recover)] += 1;
                }
                allowed = false;
            }
            13 => {
                let op = [op::TRASH, op::UNTRASH, op::PURGE][below(3) as usize];
                let h = Header {
                    revision: stored,
                    ..header(op, 0, object)
                };
                if let Ok((r, _)) = c.exact(h, b"") {
                    if op == op::UNTRASH {
                        (c.handle, c.revision) = (r.handle, r.revision);
                        (open, allowed) = (Some(object), false);
                        let last = texts.range(..(object, stored)).next_back().unwrap();
                        let same = (*last.0, last.1.clone());
                        assert_eq!(same.0 .0, object);
                        texts.insert((object, c.revision), same.1);
                        done[2] += 1;
                    }
                }
            }
            14 => {
                // Another program writes over a project that is not open.
                let mut files = document_in(&host, &mut other, PROJECT_DOMAIN);
                if open != Some(object) && files.open(object).is_ok() {
                    files.replace_contents(b"garbage").unwrap();
                    files.save().unwrap();
                    done[3] += 1;
                }
            }
            _ => {
                let state = c.asked(asked.0);
                if state == outcome::ALLOWED {
                    assert!(allowed, "step {step}");
                    // An allowed export is reported once.
                    allowed = asked.1 != ask::EXPORT;
                    next = Some(15);
                }
            }
        }
        if let Some(object) = open {
            let read = |c: &mut Client, version| {
                let h = Header {
                    version,
                    ..header(op::READ, part::MARKDOWN, 0)
                };
                c.call(h, b"").map(|(_, text)| text)
            };
            match read(&mut c, 0) {
                Ok(text) => assert_eq!(text, texts[&(object, c.revision)], "step {step}"),
                Err(_) => open = None,
            }
            if open.is_some() {
                if let Ok(text) = read(&mut c, version) {
                    let version = if version == 0 { c.revision } else { version };
                    assert_eq!(text, texts[&(object, version)], "step {step}");
                    done[4] += 1;
                }
            }
        }
        assert!(!c.service.is_spent(), "step {step}");
    }
}
