//! The service on the real KEY1 and v7 handlers. Transport, entropy and disk are host fixtures.
#[path = "../../byuf-project/tests/common/mod.rs"]
mod common;
use byuf_project::MAX_BYTES;
use byuf_service::{
    wire::{op, part, state, Header, Listed, Status, DATA, HEADER, TAG},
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
    rc::Rc,
};
use volume_core::{
    service::Service as VolumeService,
    table::{self, Table},
    MAX_LENGTH, PER_DOMAIN, PROJECT_DOMAIN, SECTOR, VOLUME_SECTORS_V5,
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
        break_token: false,
        lose_commit_reply: false,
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
            rng: Box::new(random(host)),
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
    /// The user confirms in the trusted shell. Returns the status.
    fn approve(&mut self, h: Header, name: &[u8]) -> u8 {
        let frame = [&h.encode()[..], name].concat();
        let reply = self.raw(SHELL, TAG, &frame).unwrap();
        // The shell never learns a handle.
        assert_eq!((reply.len(), &reply[8..16]), (HEADER, &[0; 8][..]));
        reply[2]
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
        c.save(&long).unwrap();
        assert_eq!(c.revision, 2);
        assert_eq!(c.read(part::MARKDOWN).unwrap(), long);
        assert_eq!(c.read(part::PNG).unwrap(), PNG);
        assert_eq!(c.read(3), Err(Status::Invalid as u8));
        // Only the retained version that the user chose, and never a wrong one.
        let restore = |version| Header {
            version,
            ..header(op::RESTORE, 0, 0)
        };
        let confirm = |version| Header {
            version,
            revision: 2,
            ..header(op::APPROVE_RESTORE, 0, 0)
        };
        assert_eq!(c.approve(confirm(9), b""), 0);
        assert_eq!(c.call(restore(9), b""), no(Status::Missing));
        assert_eq!(c.approve(confirm(1), b""), 0);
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
        (header(op::SEARCH, 0, 0), b"two words", Status::Invalid),
        (header(op::SEARCH, 0, 0), b"-", Status::Invalid),
        (put(255, 1, 0), b"x", Status::Invalid),
        (header(op::SAVE, 1, 0), b"", Status::Invalid),
        (header(op::SAVE, 0, 0), b"/", Status::Invalid),
        (header(op::SEARCH, 0, 0), b"\xff", Status::Invalid),
        (header(0, 0, 0), b"", Status::Invalid),
        (header(op::APPROVE_RESTORE, 0, 0), b"", Status::Invalid),
        (header(7, 1, 1), b"a.md", Status::Invalid),
        (header(12, 1, 0), b"a.md", Status::Invalid),
        (header(15, 0, 0), b"a", Status::Invalid),
        (header(19, 0, 0), b"", Status::Invalid),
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
        frame[0] = [1, 2, 3, 5, 6, 14, 0, 11][seed as usize >> 20 & 7];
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
    assert_eq!(c.list(SHELL, 0).0, state::OPEN);
    files.replace_contents(&bytes).unwrap();
    files.save().unwrap();
    // The new bytes were never authenticated, although a handle is open.
    assert_eq!(c.list(SHELL, 0).0, state::STORED);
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

/// The random service refuses request numbers that it has seen, and a new
/// session starts at 1. A restarted project service can therefore read but
/// not save while the key service keeps running. Nothing is damaged.
#[test]
fn a_restart_beside_a_running_key_service_is_read_only() {
    let host = host();
    {
        let mut mem = buffers();
        Client::start(&host, &mut mem, 1, true).create(0, b"text");
    }
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.save(b"new"), no(Status::Locked));
    c.open(0).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"text");
}

#[test]
fn a_restore_needs_the_users_confirmation() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    let refused = no(Status::NotApproved);
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    let yes = Header {
        version: 1,
        revision: 2,
        ..header(op::APPROVE_RESTORE, 0, 0)
    };
    assert_eq!(c.call(restore, b""), refused);
    // It fits one request only, and a wrong attempt uses it up.
    assert_eq!(c.approve(Header { version: 2, ..yes }, b""), 0);
    assert_eq!(c.call(restore, b""), refused);
    assert_eq!(c.approve(yes, b""), 0);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    assert_eq!(c.call(restore, b""), refused);
    // It names the open project at its current revision.
    for wrong in [Header { object: 1, ..yes }, Header { revision: 1, ..yes }] {
        assert_eq!(c.approve(wrong, b""), Status::Stale as u8);
    }
    // It ends with that revision and with the handle.
    assert_eq!(c.approve(yes, b""), 0);
    c.save(b"three").unwrap();
    assert_eq!(c.call(restore, b""), refused);
    let yes = Header { revision: 3, ..yes };
    assert_eq!(c.approve(yes, b""), 0);
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    c.open(0).unwrap();
    assert_eq!(c.call(restore, b""), refused);
    // The shell can do nothing else.
    let read = Header {
        handle: c.handle,
        revision: c.revision,
        ..header(op::READ, part::MARKDOWN, 0)
    };
    for h in [read, header(op::OPEN, 0, 0), header(op::LOCK, 0, 0)] {
        assert_eq!(c.approve(h, b""), Status::Invalid as u8);
    }
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"three");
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
    let yes = |revision, version| Header {
        op: op::APPROVE_RESTORE,
        ..recover(revision, version)
    };
    let refused = no(Status::NotApproved);
    replace(b"garbage");
    // While the project counts as open, only RESTORE with its handle exists.
    assert_eq!(c.exact(recover(3, 2), b""), no(Status::Busy));
    assert_eq!(c.approve(yes(3, 2), b""), Status::Stale as u8);
    assert_eq!(c.save(b"mine"), no(Status::Stale));
    assert!(c.open(0).is_err());

    // The client cannot confirm, and the shell cannot recover by itself.
    assert_eq!(c.exact(recover(3, 2), b""), refused);
    assert_eq!(c.exact(yes(3, 2), b""), no(Status::Invalid));
    assert_eq!(c.approve(recover(3, 2), b""), Status::Invalid as u8);
    // Any other request uses the approval up.
    let other_object = Header {
        object: 1,
        ..recover(3, 2)
    };
    for other in [
        other_object,
        recover(2, 2),
        recover(3, 1),
        header(op::OPEN, 0, 0),
        header(op::READ, part::MARKDOWN, 0),
    ] {
        assert_eq!(c.approve(yes(3, 2), b""), 0);
        assert!(c.exact(other, b"").is_err());
        assert_eq!(c.exact(recover(3, 2), b""), refused);
    }
    // So does any other message of the shell, and one that is no request.
    assert_eq!(c.approve(yes(3, 2), b""), 0);
    assert_eq!(c.approve(recover(3, 2), b""), Status::Invalid as u8);
    assert_eq!(c.exact(recover(3, 2), b""), refused);
    assert_eq!(c.approve(yes(3, 2), b""), 0);
    assert!(c.raw(CLIENT, TAG, b"short").is_none());
    assert_eq!(c.exact(recover(3, 2), b""), refused);
    // A stranger cannot use it up.
    assert_eq!(c.approve(yes(3, 9), b""), 0);
    assert!(c.raw(9, TAG, &recover(3, 9).encode()).is_none());
    assert_eq!(c.exact(recover(3, 9), b""), no(Status::Missing));
    // A version that does not exist, one that is not a project, and a
    // revision that another program moved on change nothing.
    assert_eq!(c.approve(yes(3, 9), b""), 0);
    assert_eq!(c.exact(recover(3, 9), b""), no(Status::Missing));
    replace(b"more garbage");
    assert_eq!(c.approve(yes(3, 2), b""), 0);
    assert_eq!(c.exact(recover(3, 2), b""), no(Status::Stale));
    assert_eq!(c.approve(yes(4, 3), b""), 0);
    assert!(c.exact(recover(4, 3), b"").is_err());
    assert_eq!(stored(&host), 4);
    assert!(!c.service.is_spent());

    assert_eq!(c.approve(yes(4, 2), b""), 0);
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
    // The handle works like any other, and the approval is gone.
    c.save(b"three").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.exact(recover(6, 5), b""), refused);
    drop(c);
    let mut c = Client::start(&host, &mut mem, 2, true);
    c.open(0).unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"three");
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
    assert_eq!(c.list(CLIENT, 0).4, b"Pears.byuf");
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
    let yes = Header {
        op: op::APPROVE_RESTORE,
        ..recover
    };
    // The shell that did not get its reply does not count as having confirmed.
    assert_eq!(c.approve(yes, b""), 0);
    c.service.undelivered(SHELL);
    assert_eq!(c.exact(recover, b""), no(Status::NotApproved));
    assert_eq!(c.approve(yes, b""), 0);
    let (r, _) = c.exact(recover, b"").unwrap();
    (c.handle, c.revision) = (r.handle, r.revision);
    assert_eq!(c.revision, 3);
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    // It comes back with the name it had, not with the one of the damaged version.
    assert_eq!(c.list(CLIENT, 0).4, b"Orchard.byuf");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.list(CLIENT, 0).4, b"Orchard.byuf");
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
    let yes = Header {
        op: op::APPROVE_RESTORE,
        ..recover
    };
    // Keys that would not survive a restart.
    let (mut mem, mut mem2) = (buffers(), buffers());
    let (host, _) = spoiled(&mut mem);
    let mut c = Client::start(&host, &mut mem2, 2, false);
    assert_eq!(c.approve(yes, b""), 0);
    assert_eq!(c.exact(recover, b""), no(Status::NotDurable));
    assert_eq!(stored(&host), 2);
    // A lock ends the approval.
    let (host, mut c) = spoiled(&mut mem);
    assert_eq!(c.approve(yes, b""), 0);
    c.exact(header(op::LOCK, 0, 0), b"").unwrap();
    assert_eq!(c.exact(recover, b""), no(Status::Locked));
    assert_eq!(c.approve(yes, b""), Status::Locked as u8);
    assert_eq!(stored(&host), 2);
    // The project does open, so there is nothing to recover.
    let (host, mut c) = spoiled(&mut mem);
    c.create(1, b"good");
    c.save(b"better").unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    let good = |h| Header { object: 1, ..h };
    assert_eq!(c.approve(good(yes), b""), 0);
    assert_eq!(c.exact(good(recover), b""), no(Status::Invalid));
    // Nor when the key service is what fails.
    host.borrow_mut().keys = Keys::new();
    assert_eq!(c.approve(good(yes), b""), 0);
    assert_eq!(c.exact(good(recover), b""), no(Status::Locked));
    let mut other = buffers();
    let mut files = document(&host, &mut other);
    files.open(1).unwrap();
    assert_eq!(files.draft().unwrap().loaded_revision, 2);
    // The keys are gone.
    let (host, mut c) = spoiled(&mut mem);
    host.borrow_mut().keys = Keys::new();
    assert_eq!(c.approve(yes, b""), 0);
    assert!(c.exact(recover, b"").is_err());
    assert_eq!(stored(&host), 2);
    // The reply to the commit is lost: stored once and never repeated.
    let (host, mut c) = spoiled(&mut mem);
    assert_eq!(c.approve(yes, b""), 0);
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
    fn list(&mut self, sender: u64, object: u64) -> (u8, u64, u64, [u64; 2], Vec<u8>) {
        let frame = header(op::LIST, 0, object).encode();
        let reply = self.raw(sender, TAG, &frame).unwrap();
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
fn projects_are_listed_renamed_trashed_restored_and_purged() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::projects(&host, &mut mem);
    assert_eq!(c.list(CLIENT, FIRST), Default::default());
    c.create(FIRST, b"one");
    c.save(b"two").unwrap();
    let name = b"Orchard.byuf".to_vec();
    // The shell sees the same as the client, and only an open project counts
    // as authenticated.
    for sender in [CLIENT, SHELL] {
        assert_eq!(
            c.list(sender, FIRST),
            (state::OPEN, 2, 2, [1, 0], name.clone())
        );
    }
    // Nothing here touches the open project.
    for op in [op::TRASH, op::PURGE] {
        assert_eq!(c.on(op, FIRST, 2, b""), refused(Status::Busy));
        // The shell can only look.
        let h = Header {
            revision: 2,
            ..header(op, 0, FIRST)
        };
        assert_eq!(c.approve(h, b""), Status::Invalid as u8);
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
    assert_eq!(
        c.list(CLIENT, FIRST).4,
        [nine.as_bytes(), b".byuf"].concat()
    );
    c.call(header(op::SAVE, 0, 0), b"Pears").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"two");
    assert_eq!(c.read(part::PNG).unwrap(), PNG);
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // Two renames later the older text is still there.
    assert_eq!(
        c.list(CLIENT, FIRST),
        (state::STORED, 4, 4, [1, 0], b"Pears.byuf".to_vec())
    );

    // Trash and back, while another project stays open and usable.
    c.create(FIRST + 1, b"other");
    assert_eq!(c.on(op::TRASH, FIRST, 3, b""), refused(Status::Stale));
    assert_eq!(c.on(op::TRASH, FIRST, 4, b""), Ok(5));
    assert_eq!(c.on(op::TRASH, FIRST, 5, b""), refused(Status::Missing));
    assert_eq!(
        c.list(SHELL, FIRST),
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
    assert_eq!(c.list(CLIENT, FIRST).4, b"Pears.byuf");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();

    // Only something in the trash can be purged. Its place is free again.
    assert_eq!(c.on(op::PURGE, FIRST, 7, b""), refused(Status::Stale));
    assert_eq!(c.on(op::TRASH, FIRST, 7, b""), Ok(8));
    assert_eq!(c.on(op::PURGE, FIRST, 7, b""), refused(Status::Stale));
    assert_eq!(c.on(op::PURGE, FIRST, 8, b""), Ok(9));
    assert_eq!(c.list(CLIENT, FIRST).0, state::FREE);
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
        assert_eq!(c.list(SHELL, object).4, format!("{name}.byuf").as_bytes());
    }
    assert_eq!(sizes[0], sizes[1]);
    c.open(FIRST + 1).unwrap();
    c.call(header(op::SAVE, 0, 0), b"Letter to the doctor")
        .unwrap();
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    assert_eq!(c.on(op::TRASH, FIRST + 1, 2, b""), Ok(3));
    assert_eq!(c.list(CLIENT, FIRST + 1).4, b"Letter to the doctor.byuf");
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
    for sender in [CLIENT, SHELL] {
        assert_eq!(c.list(sender, FIRST).4, b"Orchard.byuf");
        let damaged = c.list(sender, FIRST + 1);
        assert_eq!((damaged.0, damaged.4), (state::STORED, vec![]));
        assert_eq!(c.list(sender, FIRST + 2).4, b"Orchard.byuf");
    }
    c.call(header(op::SAVE, 0, 0), b"").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"edited");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    // It can still go to the trash, but it cannot get another name.
    assert_eq!(c.open(FIRST + 1), no(Status::Access));
    let revision = c.list(CLIENT, FIRST + 1).1;
    assert!(c.on(op::TRASH, FIRST + 1, revision, b"").is_ok());
    // A key service that does not answer is no damage: the list fails.
    host.borrow_mut().keys = Keys::new();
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
        c.list(CLIENT, FIRST),
        (state::OPEN, 7, 7, [2, 1], b"Dates.byuf".to_vec())
    );
    let yes = Header {
        version: 1,
        revision: 7,
        ..header(op::APPROVE_RESTORE, 0, FIRST)
    };
    assert_eq!(c.approve(yes, b""), 0);
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    c.call(restore, b"").unwrap();
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"one");
    assert_eq!(c.list(CLIENT, FIRST).4, b"Dates.byuf");
    // Text and name together are one version like any other.
    c.put(part::MARKDOWN, b"four");
    c.call(header(op::SAVE, 0, 0), b"Limes").unwrap();
    assert_eq!(
        c.list(CLIENT, FIRST),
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
        let (_, _, _, retained, name) = c.list(CLIENT, FIRST);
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
    let before = c.list(CLIENT, 0);
    assert_eq!((before.0, before.2), (state::TRASH, 2));
    // Nothing is written when the kept content is not authentic.
    assert!(c.on(op::UNTRASH, 0, 3, b"").is_err());
    assert_eq!(c.list(CLIENT, 0), before);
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
    assert_eq!(c.list(CLIENT, 1).0, state::TRASH);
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
fn the_service_makes_the_index_from_the_text() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    let search = |c: &mut Client, word: &str| {
        let reply = c.call(header(op::SEARCH, 0, 0), word.as_bytes());
        reply.map(|(r, _)| r.total == 1)
    };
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
        assert_eq!(search(&mut c, word), Ok(true), "{word}");
    }
    for word in ["app", "stanbul", "r", "0", "pear"] {
        assert_eq!(search(&mut c, word), Ok(false), "{word}");
    }
    for word in ["", "-", "apple pie", "apple\t2", "a\n"] {
        assert_eq!(search(&mut c, word), Err(Status::Invalid as u8), "{word:?}");
    }
    // It follows every save, and a text without words is allowed.
    for text in ["pear", "", "---\n"] {
        c.save(text.as_bytes()).unwrap();
        assert_eq!(search(&mut c, "apple"), Ok(false));
        assert_eq!(search(&mut c, "pear"), Ok(text == "pear"));
    }
    assert_eq!(c.save(b"\xff"), no(Status::Invalid));
    assert_eq!(c.read(part::MARKDOWN).unwrap(), b"---\n");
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
    let yes = Header {
        version: 1,
        revision: 2,
        ..header(op::APPROVE_RESTORE, 0, OBJECT)
    };
    assert_eq!(c.approve(yes, b""), 0);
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
    let yes = Header {
        object: OBJECT + 1,
        ..yes
    };
    assert_eq!(c.approve(yes, b""), 0);
    c.call(restore, b"").unwrap();
    assert!(c.read(part::MARKDOWN).unwrap() == text);
    // Text that cannot be compressed, with thousands of different words. Its
    // index does not fit beside it, and the save and SEARCH work without it.
    let text = noise(MAX_BYTES - PNG.len() - 10);
    c.save(&text).unwrap();
    assert!(c.read(part::MARKDOWN).unwrap() == text);
    let last = text
        .split(|b| !b.is_ascii_alphanumeric())
        .rfind(|w| w.len() > 4);
    for (term, found) in [(last.unwrap(), 1), (b"absent", 0)] {
        let (r, _) = c.call(header(op::SEARCH, 0, 0), term).unwrap();
        assert_eq!(r.total, found);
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
    assert!(objects.clone().all(|o| c.list(CLIENT, o).0 != state::FREE));
    let new = c.call(header(op::NEW, 0, first), b"Ninth");
    assert_eq!(new, no(Status::Occupied));
    assert_eq!(c.on(op::PURGE, first, 6, b""), Ok(7));
    c.create(first, b"ninth");
    c.call(header(op::CLOSE, 0, 0), b"").unwrap();
    for object in objects.skip(1) {
        let (_, revision, _, retained, _) = c.list(SHELL, object);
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

#[test]
fn a_lost_reply_closes_only_what_that_peer_had_open() {
    let host = host();
    let mut mem = buffers();
    let mut c = Client::start(&host, &mut mem, 1, true);
    c.create(0, b"one");
    c.save(b"two").unwrap();
    let approve = Header {
        version: 1,
        revision: 2,
        ..header(op::APPROVE_RESTORE, 0, 0)
    };
    let restore = Header {
        version: 1,
        ..header(op::RESTORE, 0, 0)
    };
    // The shell: its confirmation is void, the project stays open.
    assert_eq!(c.approve(approve, b""), 0);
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
