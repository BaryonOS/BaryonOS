//! The real volume service behind the right of one document app, on a disk in
//! memory. No native run and no proof about a real disk.
use capability_core::Message;
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::{Buffers, Error, VolumeSession};
use nieuw_os_graphics::probe;
use nieuw_os_graphics::text::{
    labels::{DUTCH, ENGLISH, UI},
    Font, Size, Weight,
};
use nieuw_os_heap_allocator::UserAllocator;
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_table_editor::{
    document::{Action, Ask, Document, Notice, Target},
    document_view::{choice, words, View},
    editor::{Editor, Refusal, NATIVE_LIMITS},
    render::Frame,
    review::{Again, Change},
    Error as TableError,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    collections::VecDeque,
    mem::MaybeUninit,
    rc::Rc,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{
    client::{Client, Transport as CoreTransport},
    service::{Binding, Service},
    table::{self, Table},
    upload, wire, Disk, Status, MAX_LENGTH, SECTOR, VOLUME_SECTORS,
};
#[path = "pixels/mod.rs"]
mod pixels;
use pixels::Picture;
#[path = "semantics/mod.rs"]
mod semantics;

const EPOCH: u64 = 17;
const SERVICE: u64 = 2;
const APP: usize = 0;
const FILE: u64 = 1;

/// Where the present thread gets its memory.
#[derive(Clone, Copy)]
enum Heap {
    Host,
    /// The allocator and the arena of the native app.
    Native,
    /// The host, for this many allocations. The next ones fail.
    Limited(usize),
}
thread_local! {
    static HEAP: Cell<Heap> = const { Cell::new(Heap::Host) };
}
const ARENA_BYTES: usize = 1280 * 1024;
static mut ARENA: [MaybeUninit<u8>; ARENA_BYTES] = [MaybeUninit::uninit(); ARENA_BYTES];
static NATIVE: UserAllocator = UserAllocator::new();
struct Switch;
#[global_allocator]
static SWITCH: Switch = Switch;
// SAFETY: a block comes from `NATIVE` or `System` and returns to the same one:
// only blocks of `NATIVE` are inside the arena.
unsafe impl GlobalAlloc for Switch {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match HEAP.get() {
            // SAFETY: the caller keeps the contract of `alloc`.
            Heap::Native => return unsafe { NATIVE.alloc(layout) },
            Heap::Limited(0) => return core::ptr::null_mut(),
            Heap::Limited(left) => HEAP.set(Heap::Limited(left - 1)),
            Heap::Host => {}
        }
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        let arena = (&raw const ARENA).addr();
        if (arena..arena + ARENA_BYTES).contains(&block.addr()) {
            // SAFETY: the caller keeps the contract of `dealloc`.
            unsafe { NATIVE.dealloc(block, layout) }
        } else {
            // SAFETY: the caller keeps the contract of `dealloc`.
            unsafe { System.dealloc(block, layout) }
        }
    }
}
/// Run `work` with memory from `heap`. Limits that were used up stay so.
fn with<T>(heap: Heap, work: impl FnOnce() -> T) -> T {
    let before = HEAP.replace(heap);
    let result = work();
    HEAP.set(before);
    result
}

struct Memory(Vec<[u8; SECTOR]>);
impl Disk for Memory {
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
        *out = self.0[sector as usize];
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
        self.0[sector as usize] = *data;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lose {
    Nothing,
    ReadIo,
    ReadDenied,
    ReadReply,
    CommitRequest,
    CommitReply,
    EndReply,
    /// Nothing is lost: the service refuses the start of a save.
    Refuse(Status),
}

struct Host {
    service: Service,
    disk: Memory,
    replies: VecDeque<[u8; wire::SIZE]>,
    /// Every operation that the app sent.
    sent: Vec<u16>,
    lose: Lose,
    /// The COMMIT that `Lose::CommitRequest` keeps from the service.
    held: Option<[u8; wire::SIZE]>,
}
impl CoreTransport for &mut Host {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        Ok(self.service.handle(0, request, &mut self.disk))
    }
}
/// What Files does with its own full right.
impl Host {
    fn save(&mut self, object: u64, content: &[u8]) -> u64 {
        let mut files = Client::new(self, EPOCH, 100_000);
        // A deleted file still has a revision.
        let revision = files
            .stat(object)
            .map_or_else(|(_, revision)| revision, |stat| stat.revision);
        let fill = |at: usize, out: &mut [u8]| out.copy_from_slice(&content[at..at + out.len()]);
        files
            .write(object, revision, b"Table.csv", content.len(), fill)
            .unwrap();
        revision + 1
    }
    fn send(&mut self, header: wire::Header, data: &[u8]) {
        let reply = self
            .service
            .handle(0, &wire::encode(&header, data), &mut self.disk);
        assert_eq!(wire::header(&reply).status, 0);
    }
    fn grant(&mut self, object: u64, revision: u64, write: bool) {
        let mut h = wire::Header::new(wire::GRANT, 200_000, EPOCH, object);
        h.revision = revision;
        h.aux = APP as u64;
        h.count = u32::from(write);
        self.send(h, &[]);
    }
    fn end(&mut self) {
        let mut h = wire::Header::new(wire::END_GRANT, 200_001, EPOCH, 0);
        h.aux = APP as u64;
        self.send(h, &[]);
    }
    /// What init sends when Files has ended.
    fn files_ended(&mut self) {
        let base = volume_core::PER_DOMAIN as u64;
        let mut h = wire::Header::new(wire::END_GRANT, 200_002, EPOCH, base);
        h.aux = wire::FILES as u64;
        let request = wire::encode(&h, &[]);
        let reply = self.service.handle(1, &request, &mut self.disk);
        assert_eq!(wire::header(&reply).status, 0);
    }
    fn on_disk(&self, text: &[u8]) -> bool {
        self.disk.0.iter().any(|sector| sector.starts_with(text))
    }
    /// The held COMMIT reaches the service after all.
    fn deliver(&mut self) -> i32 {
        let (body, app) = (self.held.unwrap(), Binding::Object(APP));
        let reply = self
            .service
            .handle_for_bound(0, 1, app, &body, &mut self.disk);
        wire::header(&reply).status
    }
    fn remove(&mut self, object: u64) {
        for operation in [wire::DELETE, wire::PURGE] {
            let revision = self.service.table().entries[object as usize].revision;
            let mut h = wire::Header::new(operation, 400_000 + revision, EPOCH, object);
            h.revision = revision;
            self.send(h, &[]);
        }
    }
    fn stored(&mut self) -> Vec<u8> {
        let mut files = Client::new(self, EPOCH, 300_000);
        let stat = files.stat(FILE).unwrap();
        let mut out = vec![0; stat.length];
        let sink = |at: usize, part: &[u8]| out[at..at + part.len()].copy_from_slice(part);
        files.read(FILE, stat.revision, stat.length, sink).unwrap();
        out
    }
    fn app_may_read(&mut self) -> bool {
        let stat = wire::encode(&wire::Header::new(wire::STAT, 1, EPOCH, FILE), &[]);
        let app = Binding::Object(APP);
        let reply = self.service.handle_bound(0, app, &stat, &mut self.disk);
        wire::header(&reply).status == 0
    }
    /// A message from the app.
    fn request(&mut self, message: &Outgoing) {
        let message = Message::decode(message.as_bytes()).unwrap();
        let body: [u8; wire::SIZE] = message.data[..wire::SIZE].try_into().unwrap();
        let commit = wire::header(&body).operation == wire::COMMIT;
        let read = wire::header(&body).operation == wire::READ;
        self.sent.push(wire::header(&body).operation);
        if commit && self.lose == Lose::CommitRequest {
            self.held = Some(body);
            return;
        }
        let refusal = match (self.lose, wire::header(&body).operation) {
            (Lose::Refuse(status), wire::BEGIN) => Some(status),
            (Lose::ReadIo, wire::READ) => Some(Status::Io),
            (Lose::ReadDenied, wire::READ) => Some(Status::Access),
            _ => None,
        };
        if let Some(status) = refusal {
            let reply = wire::error_reply(&wire::header(&body), EPOCH, status, 0);
            self.replies
                .push_back(upload::wrap(reply, upload::token(&body)));
            return;
        }
        let app = Binding::Object(APP);
        let reply = self
            .service
            .handle_for_bound(0, 1, app, &body, &mut self.disk);
        let end = wire::header(&body).operation == wire::END_GRANT;
        if !(commit && self.lose == Lose::CommitReply
            || read && self.lose == Lose::ReadReply
            || end && self.lose == Lose::EndReply)
        {
            self.replies.push_back(reply);
        }
    }
    fn sent(&self, operation: u16) -> usize {
        self.sent.iter().filter(|sent| **sent == operation).count()
    }
}

struct Port(Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        with(Heap::Host, || self.0.borrow_mut().request(message));
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let Some(reply) = self.0.borrow_mut().replies.pop_front() else {
            return Err(RuntimeError::Kernel(
                capability_core::Error::Again.code() as i16
            ));
        };
        let mut message = Message::new();
        message.sender_pid = SERVICE;
        message.tag = upload::TAG;
        message.len = wire::SIZE as u32;
        message.data[..wire::SIZE].copy_from_slice(&reply);
        Received::from_bytes(message.encode(), message.len as u64)
    }
    fn yield_now(&mut self) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
        Ok(())
    }
}

type Sheets<'a> = Document<'a, Port>;

fn buffers() -> Buffers<'static> {
    let buffer = || vec![0; MAX_LENGTH].leak();
    Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    }
}

fn channel(host: &Rc<RefCell<Host>>) -> VolumeSession<Port> {
    let handle = |raw: u64| Handle::from_raw((1 << 32) | raw).unwrap();
    let send = SendEndpoint::from_handle(handle(1));
    let receive = ReceiveEndpoint::from_handle(handle(2));
    VolumeSession::new(Port(host.clone()), EPOCH, SERVICE, 0, send, receive, 4).unwrap()
}

/// Files saved `content` and opened it in Sheets, which has not read it yet.
fn granted(content: &[u8], write: bool) -> (Rc<RefCell<Host>>, Sheets<'static>) {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS as usize]);
    table::write_format_marker(&mut disk).unwrap();
    let mut host = Host {
        service: Service::new(EPOCH, Table::EMPTY, false),
        disk,
        replies: VecDeque::new(),
        sent: Vec::new(),
        lose: Lose::Nothing,
        held: None,
    };
    host.save(FILE, content);
    host.grant(FILE, 1, write);
    let host = Rc::new(RefCell::new(host));
    let mut sheets = Document::new(APP, buffers());
    sheets.connect(channel(&host)).unwrap();
    (host, sheets)
}

fn opened(content: &[u8]) -> (Rc<RefCell<Host>>, Sheets<'static>) {
    let (host, mut sheets) = granted(content, true);
    sheets.open(FILE, 1, true);
    assert!(sheets.is_open());
    assert_eq!(sheets.notice(), None);
    (host, sheets)
}

fn press(sheets: &mut Sheets, key: PhysicalKey, modifiers: KeyboardModifiers) {
    let before = sheets.generation();
    for action in [KeyAction::Press, KeyAction::Release] {
        sheets.key(KeyboardEvent {
            key,
            action,
            modifiers,
        });
    }
    assert!(sheets.generation() >= before);
}
fn keys(sheets: &mut Sheets, keys: &[PhysicalKey]) {
    for key in keys {
        press(sheets, *key, KeyboardModifiers::default());
    }
}
fn start_save(sheets: &mut Sheets) {
    let control = KeyboardModifiers {
        left_control: true,
        ..KeyboardModifiers::default()
    };
    press(sheets, PhysicalKey::S, control);
}
fn finish_save(sheets: &mut Sheets) {
    while sheets.is_saving() {
        assert_eq!(sheets.notice(), Some(Notice::Saving));
        sheets.step();
    }
}
/// The title says so at once; the question waits for the person to save.
fn conflict(sheets: &mut Sheets) {
    assert_eq!(sheets.notice(), Some(Notice::Conflict));
    assert_eq!(sheets.ask(), None);
    assert_eq!(sheets.actions(), [Action::Save]);
    start_save(sheets);
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
}
/// Row 2, column 2 becomes "7".
fn edit(sheets: &mut Sheets) {
    use PhysicalKey::*;
    keys(sheets, &[Down, Right, Digit7, Enter]);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
}
const TABLE: &[u8] = b"Item,Qty\nPaper,2\n";
const EDITED: &[u8] = b"Item,Qty\nPaper,7\n";
const FROM_FILES: &[u8] = b"Item,Qty\nPens,10\n";

#[test]
fn without_a_file_sheets_is_empty_and_reads_nothing() {
    let (host, mut sheets) = granted(TABLE, true);
    keys(&mut sheets, &[PhysicalKey::Insert, PhysicalKey::X]);
    start_save(&mut sheets);
    sheets.request_close();
    assert!(!sheets.is_open());
    assert_eq!(sheets.cells().table().rows(), 0);
    assert!(host.borrow().sent.is_empty());
}

#[test]
fn the_person_can_ask_for_a_document() {
    use PhysicalKey::*;
    let control = |left_shift| KeyboardModifiers {
        left_control: true,
        left_shift,
        ..KeyboardModifiers::default()
    };
    // Without the volume service nobody could give one.
    let mut sheets: Sheets = Document::new(APP, buffers());
    press(&mut sheets, O, control(false));
    assert!(!sheets.take_wish() && sheets.actions().is_empty());
    let (host, mut sheets) = granted(TABLE, true);
    assert_eq!(sheets.actions(), [Action::Open]);
    let by: [fn(&mut Sheets); 2] = [
        |sheets| keys(sheets, &[Enter]),
        |sheets| sheets.click(Some(Target::Action(Action::Open)), false),
    ];
    for ask in by {
        ask(&mut sheets);
        assert!(sheets.take_wish());
        assert!(!sheets.take_wish(), "once");
    }
    keys(&mut sheets, &[O]);
    press(&mut sheets, O, control(true));
    sheets.key(KeyboardEvent {
        key: O,
        action: KeyAction::Repeat,
        modifiers: control(false),
    });
    assert!(!sheets.take_wish());
    assert!(host.borrow().sent.is_empty());
    // With a table open only the chord asks, and not over another question.
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.actions(), [Action::Menu]);
    keys(&mut sheets, &[Enter, Escape]);
    assert!(!sheets.take_wish());
    press(&mut sheets, O, control(false));
    assert!(sheets.take_wish() && sheets.is_open());
    edit(&mut sheets);
    sheets.request_close();
    press(&mut sheets, O, control(false));
    assert!(!sheets.take_wish());
}

#[test]
fn a_save_changes_only_the_edited_bytes_and_an_undone_edit_sends_nothing() {
    use PhysicalKey::*;
    let (host, mut sheets) =
        opened("\u{feff}Item,\"Qty\"\nPaper,2\n\"Zoë\",\r\nlast,\"a \"\"b\"\"\"".as_bytes());
    assert_eq!(sheets.name(), Some("Table.csv"));
    edit(&mut sheets);
    keys(&mut sheets, &[Digit2, Enter]);
    start_save(&mut sheets);
    assert!(!sheets.is_saving() && !sheets.is_unsaved());
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    keys(&mut sheets, &[Digit7]);
    // The open cell is saved too.
    assert!(sheets.is_unsaved());
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert!(!sheets.is_unsaved());
    let saved = "\u{feff}Item,\"Qty\"\nPaper,7\n\"Zoë\",\r\nlast,\"a \"\"b\"\"\"";
    assert_eq!(host.borrow_mut().stored(), saved.as_bytes());
}

#[test]
fn cells_changed_during_a_save_are_still_unsaved() {
    use PhysicalKey::*;
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    start_save(&mut sheets);
    keys(&mut sheets, &[Digit8, Enter]);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), EDITED);
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), b"Item,Qty\nPaper,8\n");
}

#[test]
fn a_file_that_is_no_table_is_refused_and_never_written() {
    let long = [b'x'; 257];
    let rows = [b'\n'; 257];
    for (content, notice) in [
        (b"a,b\nc\n".as_slice(), Notice::NoTable),
        (b"a,\"b\n", Notice::NoTable),
        (b"a,\xff\n", Notice::NotText),
        (&long, Notice::TooLarge),
        (&rows, Notice::TooLarge),
    ] {
        let (host, mut sheets) = granted(content, true);
        sheets.open(FILE, 1, true);
        assert_eq!(sheets.notice(), Some(notice));
        assert!(!sheets.is_open());
        keys(&mut sheets, &[PhysicalKey::Insert, PhysicalKey::X]);
        start_save(&mut sheets);
        assert_eq!(sheets.notice(), Some(notice));
        assert_eq!(sheets.cells().table().rows(), 0);
        let mut host = host.borrow_mut();
        assert_eq!(host.sent(wire::BEGIN), 0);
        assert_eq!(host.stored(), content);
        assert!(!host.app_may_read());
    }
}

#[test]
fn only_a_file_with_changed_bytes_on_the_disk_is_called_damaged() {
    let (host, mut sheets) = granted(TABLE, true);
    for sector in &mut host.borrow_mut().disk.0 {
        if sector.starts_with(TABLE) {
            sector[0] ^= 1;
        }
    }
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.notice(), Some(Notice::Damaged));
    assert!(!sheets.is_open());
}

#[test]
fn only_the_granted_revision_is_opened() {
    let (host, mut sheets) = granted(TABLE, true);
    host.borrow_mut().save(FILE, FROM_FILES);
    sheets.open(FILE, 1, true);
    assert!(!sheets.is_open());
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
}

#[test]
fn endpoints_lost_while_opening_are_reported_as_lost() {
    let (host, mut sheets) = granted(TABLE, true);
    host.borrow_mut().lose = Lose::ReadReply;
    sheets.open(FILE, 1, true);
    assert!(!sheets.is_open());
    assert_eq!(sheets.notice(), Some(Notice::Failed(Error::Closed)));
    host.borrow_mut().lose = Lose::Nothing;
    host.borrow_mut().grant(FILE, 1, true);
    sheets.connect(channel(&host)).unwrap();
    sheets.open(FILE, 1, true);
    assert!(sheets.is_open());
    assert_eq!(sheets.notice(), None);
}

#[test]
fn a_conflict_keeps_both_texts_and_asks_which_one() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().save(FILE, FROM_FILES);
    for _ in 0..2 {
        start_save(&mut sheets);
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
        use Action::*;
        assert_eq!(sheets.actions(), [Changes, ReadNew, SaveMine, Keep]);
        assert_eq!(sheets.focus(), Action::Keep);
        keys(&mut sheets, &[PhysicalKey::Enter]);
        assert_eq!(sheets.ask(), None);
        assert_eq!(sheets.notice(), Some(Notice::Conflict));
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(host.borrow_mut().stored(), FROM_FILES);
    }
    start_save(&mut sheets);
    // Over the list to the main button.
    keys(&mut sheets, &[PhysicalKey::Tab; 2]);
    keys(&mut sheets, &[PhysicalKey::Enter]);
    assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
    assert_eq!(sheets.notice(), None);
    assert!(!sheets.is_unsaved());
    keys(&mut sheets, &[PhysicalKey::Digit7, PhysicalKey::Enter]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), b"Item,Qty\nPens,7\n");
}

/// The own table and a newer one, at the question.
fn differing(own: &[u8], newer: &[u8]) -> (Rc<RefCell<Host>>, Sheets<'static>) {
    let (host, mut sheets) = opened(own);
    keys(&mut sheets, &[PhysicalKey::Digit9, PhysicalKey::Enter]);
    assert_eq!(sheets.cells().table().cell(0, 0), Some("9"));
    host.borrow_mut().save(FILE, newer);
    start_save(&mut sheets);
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    (host, sheets)
}
fn content(sheets: &Sheets) -> String {
    String::from_utf8(sheets.cells().table().export().unwrap()).unwrap()
}
const OWN: &[u8] = b"a,b\nc,d\n";
const NEWER: &[u8] = b"a,B\nC,D\n";

#[test]
fn only_the_chosen_cells_change_and_undo_brings_back_exactly_the_own_ones() {
    use PhysicalKey::*;
    let (host, mut sheets) = differing(OWN, NEWER);
    let places = |sheets: &Sheets| {
        let changes = sheets.review().unwrap().changes().unwrap();
        changes
            .iter()
            .map(|c| (c.cell(), c.take))
            .collect::<Vec<_>>()
    };
    let all = [
        ((0, 0), true),
        ((0, 1), true),
        ((1, 0), true),
        ((1, 1), true),
    ];
    assert_eq!(places(&sheets), all);
    // The keyboard leaves out the first, a click the third.
    keys(&mut sheets, &[Tab, Space]);
    assert_eq!(sheets.focus(), Action::Changes);
    sheets.click(Some(Target::Change(2)), false);
    assert_eq!(sheets.review().unwrap().count(), (2, 4));
    assert_eq!(content(&sheets), "9,b\r\nc,d\r\n");
    sheets.choose(Action::ReadNew);
    assert_eq!(content(&sheets), "9,B\r\nc,D\r\n");
    assert!(sheets.is_unsaved() && sheets.ask().is_none());
    assert_eq!(host.borrow_mut().stored(), NEWER);
    keys(&mut sheets, &[X, Enter]);
    let edited = content(&sheets);
    // Back over the newer version to the first change, and forward again.
    for own in [edited.as_str(), "9,B\r\nc,D\r\n", "9,b\r\nc,d\r\n"] {
        assert_eq!(content(&sheets), own);
        assert!(sheets.is_available(Action::Undo) && sheets.is_unsaved());
        undo_keys(&mut sheets, &[UNDO]);
    }
    assert_eq!(content(&sheets), "a,b\r\nc,d\r\n");
    assert!(!sheets.is_available(Action::Undo));
    undo_keys(&mut sheets, &[REDO[0]; 3]);
    assert_eq!(content(&sheets), edited);
    assert!(!sheets.is_available(Action::Redo));
    undo_keys(&mut sheets, &[UNDO; 2]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert_eq!(host.borrow_mut().stored(), b"9,b\nc,d\n");
    // Another change ends the way forward.
    keys(&mut sheets, &[Y, Enter]);
    undo_keys(&mut sheets, &[UNDO]);
    undo_keys(&mut sheets, &[REDO[0]; 2]);
    assert!(content(&sheets).contains('y') && !content(&sheets).contains('B'));
}

#[test]
fn a_file_that_changed_again_replaces_and_saves_nothing_and_asks_again() {
    use PhysicalKey::*;
    for action in [Action::ReadNew, Action::SaveMine] {
        let (host, mut sheets) = differing(OWN, NEWER);
        keys(&mut sheets, &[Tab, Space]);
        let last = b"a,B\nc,d\n";
        host.borrow_mut().save(FILE, last);
        sheets.choose(action);
        assert_eq!(content(&sheets), "9,b\r\nc,d\r\n");
        assert_eq!(host.borrow_mut().stored(), last);
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
        assert_eq!(sheets.focus(), Action::Again);
        let review = sheets.review().unwrap();
        // The earlier choice is not kept.
        assert_eq!(review.count(), (2, 2));
        let replaced = review.again == Some(Again::NothingReplaced);
        assert_eq!(replaced, action == Action::ReadNew);
        // Enter on the words answers nothing.
        keys(&mut sheets, &[Enter, Space]);
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
        sheets.choose(action);
        finish_save(&mut sheets);
        assert_eq!(sheets.ask(), None);
        let own = action == Action::SaveMine;
        let stored = if own { b"9,b\nc,d\n" } else { last };
        assert_eq!(host.borrow_mut().stored(), stored);
        assert!(!sheets.is_unsaved());
    }
}

#[test]
fn nothing_chosen_changes_nothing() {
    use PhysicalKey::*;
    let (_, mut sheets) = differing(OWN, b"A,b\nc,d\n");
    keys(&mut sheets, &[Tab, Space]);
    assert!(!sheets.is_available(Action::ReadNew));
    sheets.choose(Action::ReadNew);
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    keys(&mut sheets, &[Tab]);
    assert_eq!(sheets.focus(), Action::SaveMine);
    sheets.choose(Action::Keep);
    assert_eq!(content(&sheets), "9,b\r\nc,d\r\n");
    assert_eq!(sheets.notice(), Some(Notice::Conflict));
}

#[test]
fn a_table_of_another_size_is_replaced_whole_and_comes_back_whole() {
    let (_, mut sheets) = differing(OWN, b"x,y,z\n");
    use Action::{Keep, Menu, ReadNew, SaveMine, Undo};
    assert!(sheets.review().unwrap().changes().is_none());
    assert_eq!(sheets.actions(), [ReadNew, SaveMine, Keep]);
    sheets.choose(ReadNew);
    assert_eq!(content(&sheets), "x,y,z\r\n");
    assert!(!sheets.is_unsaved());
    sheets.click(Some(Target::Action(Menu)), false);
    sheets.choose(Undo);
    assert_eq!(content(&sheets), "9,b\r\nc,d\r\n");
    assert!(sheets.is_unsaved());
}

#[test]
fn a_newer_version_with_the_same_cells_asks_nothing() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    let same = b"Item,\"Qty\"\r\nPaper,7\r\n";
    host.borrow_mut().save(FILE, same);
    start_save(&mut sheets);
    assert_eq!((sheets.ask(), sheets.notice()), (None, Some(Notice::Saved)));
    assert!(!sheets.is_unsaved());
    assert_eq!(host.borrow_mut().stored(), same);
}

#[test]
fn a_choice_that_does_not_fit_leaves_both_tables_and_the_conflict() {
    let long = "x".repeat(250);
    let own = format!("a,b\n{}", format!("{long},\n").repeat(140));
    let newer = format!("a,b\n{}", format!(",{long}\n").repeat(140));
    let (host, mut sheets) = differing(own.as_bytes(), newer.as_bytes());
    let before = content(&sheets);
    // Every own value stays beside the newer one: together more than a table holds.
    let all = sheets.review().unwrap().count().1;
    for index in 0..all {
        let (_, column) = sheets.review().unwrap().changes().unwrap()[index].cell();
        if column == 0 {
            sheets.click(Some(Target::Change(index)), false);
        }
    }
    sheets.choose(Action::ReadNew);
    assert_eq!(sheets.notice(), Some(Notice::TooLarge));
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    assert_eq!(content(&sheets), before);
    assert_eq!(host.borrow_mut().stored(), newer.as_bytes());
    sheets.choose(Action::Keep);
    assert!(sheets.is_unsaved() && !sheets.can_save());
    // The reason belonged to that choice, not to the next question.
    start_save(&mut sheets);
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    assert_eq!(sheets.notice(), Some(Notice::Conflict));
}

#[test]
fn a_window_that_grows_shows_the_changes_above_as_well() {
    let many = |cell: &str| format!("{cell},{cell}\n").repeat(4);
    let (_, mut sheets) = differing(many("own").as_bytes(), many("new").as_bytes());
    let lines = |sheets: &Sheets, height: u32| {
        let view = View::new(sheets, 640, height, 1);
        let mut found: Vec<usize> = (0..height)
            .filter_map(|y| match view.hit(320, y) {
                Some(Target::Change(line)) => Some(line),
                _ => None,
            })
            .collect();
        found.dedup();
        found
    };
    keys(&mut sheets, &[PhysicalKey::Tab, PhysicalKey::End]);
    let low = lines(&sheets, 400);
    assert!(low.len() < 8 && low.last() == Some(&7), "{low:?}");
    assert_eq!(lines(&sheets, 900), (0..8).collect::<Vec<_>>());
}

#[test]
fn equal_cells_in_other_bytes_need_no_question_and_no_save() {
    let (host, mut sheets) = differing(OWN, NEWER);
    let other = content(&sheets).replace("\r\n", "\n");
    assert_ne!(other, content(&sheets));
    host.borrow_mut().save(FILE, other.as_bytes());
    sheets.choose(Action::ReadNew);
    assert_eq!((sheets.ask(), sheets.is_unsaved()), (None, false));
    assert_eq!(host.borrow_mut().stored(), other.as_bytes());
}

#[test]
fn typing_on_in_a_question_loses_no_cell() {
    use PhysicalKey::*;
    for key in [Down, Up, Digit9, Backspace] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().save(FILE, FROM_FILES);
        start_save(&mut sheets);
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
        keys(&mut sheets, &[Tab, key, Enter]);
        // The arrows stay in the list of what differs.
        let list = matches!(key, Up | Down).then_some(Ask::Conflict);
        assert_eq!(sheets.ask(), list);
        keys(&mut sheets, &[Escape]);
        assert_eq!(sheets.ask(), None);
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        sheets.request_close();
        assert_eq!(sheets.ask(), Some(Ask::Close));
        keys(&mut sheets, &[Tab, key, Enter]);
        assert!(sheets.is_open());
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    }
}

#[test]
fn no_question_comes_up_while_a_person_types() {
    use PhysicalKey::*;
    // Files saves a newer version while Sheets sends its own.
    let (host, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.step();
    host.borrow_mut().save(FILE, FROM_FILES);
    host.borrow_mut().grant(FILE, 2, true);
    finish_save(&mut sheets);
    keys(&mut sheets, &[Tab, Digit9, Enter]);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("9"));
    conflict(&mut sheets);

    // A cell changes during the save that a close waits for.
    let (_, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.request_close();
    keys(&mut sheets, &[Digit8, Enter]);
    finish_save(&mut sheets);
    keys(&mut sheets, &[Tab, Digit9, Enter]);
    assert!(sheets.is_open() && sheets.ask().is_none());
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("9"));
}

#[test]
fn nothing_is_saved_between_new_endpoints_and_the_file() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    // A volume that lost its newest table gives the same revision again.
    let (other, _) = granted(FROM_FILES, true);
    host.swap(&other);
    sheets.connect(channel(&host)).unwrap();
    start_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    sheets.open(FILE, 1, true);
    conflict(&mut sheets);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn a_new_version_that_does_not_open_leaves_the_cells_and_the_conflict() {
    let long = [b'x'; 257];
    for (new, notice) in [
        (b"a,b\nc\n".as_slice(), Notice::NoTable),
        (b"a,\xff\n", Notice::NotText),
        (&long, Notice::TooLarge),
    ] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().save(FILE, new);
        for _ in 0..2 {
            start_save(&mut sheets);
            assert_eq!(sheets.ask(), Some(Ask::Conflict));
            sheets.choose(Action::ReadNew);
            assert_eq!(sheets.notice(), Some(notice));
            assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
            assert!(sheets.is_open() && sheets.is_unsaved() && !sheets.can_save());
        }
        // Not after a new right to that version either.
        host.borrow_mut().grant(FILE, 2, true);
        sheets.connect(channel(&host)).unwrap();
        sheets.open(FILE, 2, true);
        conflict(&mut sheets);
        assert_eq!(host.borrow().sent(wire::BEGIN), 1);
        assert_eq!(host.borrow_mut().stored(), new);
    }
}

#[test]
fn cells_stay_when_the_new_version_cannot_be_read() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().save(FILE, FROM_FILES);
    start_save(&mut sheets);
    host.borrow_mut().end();
    sheets.choose(Action::ReadNew);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert!(sheets.is_open() && sheets.is_unsaved());
    // The next right does not make the old cells the new version.
    host.borrow_mut().grant(FILE, 2, true);
    sheets.open(FILE, 2, true);
    conflict(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn a_cell_that_does_not_fit_stops_the_save_and_stays_open() {
    use PhysicalKey::*;
    // The largest file, with 256 bytes of text less than a table can hold.
    let wide = vec!["x".repeat(256); 15].join(",");
    let content = format!("{wide},{}\n", "x".repeat(256)).repeat(15) + &format!(",{wide}\n");
    assert_eq!(content.len(), MAX_LENGTH);
    let (host, mut sheets) = opened(content.as_bytes());
    keys(&mut sheets, &[Down; 15]);
    keys(&mut sheets, &[Z; 256]);
    // The table holds this text, but a file does not.
    start_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::TooLarge));
    assert_eq!(sheets.cells().draft(), None);
    assert!(sheets.is_unsaved() && !sheets.is_saving());
    // And not one byte more.
    keys(&mut sheets, &[Insert, A, B]);
    start_save(&mut sheets);
    assert_eq!(sheets.cells().draft(), Some("ab"));
    assert!(sheets.is_unsaved() && !sheets.is_saving());
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
}

/// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z.
fn undo_keys(sheets: &mut Sheets, keys: &[(PhysicalKey, bool)]) {
    for (key, left_shift) in keys {
        let modifiers = KeyboardModifiers {
            left_control: true,
            left_shift: *left_shift,
            ..KeyboardModifiers::default()
        };
        press(sheets, *key, modifiers);
    }
}
const UNDO: (PhysicalKey, bool) = (PhysicalKey::Z, false);
const REDO: [(PhysicalKey, bool); 2] = [(PhysicalKey::Y, false), (PhysicalKey::Z, true)];

#[test]
fn an_undo_after_a_save_is_unsaved_and_can_be_saved() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    undo_keys(&mut sheets, &[UNDO]);
    // The file has these bytes already, so nothing is sent.
    assert!(sheets.is_unsaved());
    start_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    undo_keys(&mut sheets, &REDO[..1]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), EDITED);
    assert!(!sheets.is_unsaved());
    undo_keys(&mut sheets, &[UNDO]);
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), TABLE);
}

#[test]
fn undo_does_nothing_in_a_question_or_in_a_file_that_may_only_be_read() {
    let (_host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    sheets.request_close();
    assert_eq!(sheets.ask(), Some(Ask::Close));
    undo_keys(&mut sheets, &[UNDO, REDO[0], REDO[1]]);
    assert_eq!(sheets.ask(), Some(Ask::Close));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    sheets.choose(Action::Keep);
    undo_keys(&mut sheets, &[UNDO]);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("2"));

    // Files gives back only the right to read.
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().end();
    host.borrow_mut().grant(FILE, 1, false);
    sheets.open(FILE, 1, false);
    undo_keys(&mut sheets, &[UNDO]);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));

    let (_host, mut sheets) = granted(TABLE, false);
    sheets.open(FILE, 1, false);
    undo_keys(&mut sheets, &[UNDO, REDO[0], REDO[1]]);
    assert_eq!((sheets.cells().edits(), sheets.is_unsaved()), (0, false));
}

/// The file has changed since Files opened it here: Sheets shows nothing and keeps no right.
#[test]
fn a_table_that_cannot_be_opened_leaves_no_right_behind() {
    let (host, mut sheets) = granted(b"a,b\n1,2\n", true);
    host.borrow_mut().save(FILE, b"a,b\n3,4\n");
    assert!(host.borrow_mut().app_may_read());
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    assert!(!sheets.is_open() && !host.borrow_mut().app_may_read());
}

/// Files opens a second table before Sheets has read that the first one is there.
#[test]
fn a_late_refusal_or_close_leaves_the_right_on_the_next_table() {
    const NEXT: u64 = FILE + 1;
    let (host, mut sheets) = granted(b"a,b\n1,2\n", true);
    let revision = host.borrow_mut().save(NEXT, b"c,d\n3,4\n");
    host.borrow_mut().grant(NEXT, revision, true);
    sheets.open(FILE, 9, true);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    sheets.open(NEXT, revision, true);
    assert!(sheets.is_open());
    assert_eq!(sheets.cells().table().cell(1, 0), Some("3"));

    // The person closes this one while Files already opened it again after a change.
    let changed = host.borrow_mut().save(NEXT, b"c,d\n5,6\n");
    host.borrow_mut().grant(NEXT, changed, true);
    sheets.request_close();
    assert!(!sheets.is_open());
    sheets.open(NEXT, changed, true);
    assert_eq!(sheets.cells().table().cell(1, 0), Some("5"));
    sheets.request_close();
    assert!(!sheets.is_open());
    sheets.open(FILE, 1, true);
    assert!(sheets.is_open());
    // Its own right does end.
    sheets.request_close();
    sheets.open(FILE, 1, true);
    assert!(!sheets.is_open());
}

#[test]
fn another_table_starts_without_a_history() {
    let nothing_left = |sheets: &mut Sheets| {
        let (edits, content) = (
            sheets.cells().edits(),
            sheets.cells().table().export_kept().unwrap(),
        );
        undo_keys(sheets, &[UNDO, REDO[0], REDO[1]]);
        assert_eq!(sheets.cells().edits(), edits);
        assert_eq!(sheets.cells().table().export_kept().unwrap(), content);
    };
    // The same file is read again, with one change to undo and one to do again.
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    keys(&mut sheets, &[PhysicalKey::Digit8, PhysicalKey::Enter]);
    undo_keys(&mut sheets, &[UNDO]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    host.borrow_mut().grant(FILE, 2, true);
    sheets.open(FILE, 2, true);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    nothing_left(&mut sheets);
    // A newer version is read.
    host.borrow_mut().save(FILE, FROM_FILES);
    keys(&mut sheets, &[PhysicalKey::Digit8, PhysicalKey::Enter]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    sheets.choose(Action::ReadNew);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("10"));
    nothing_left(&mut sheets);
    // The file is closed.
    edit(&mut sheets);
    sheets.request_close();
    sheets.choose(Action::Discard);
    assert!(!sheets.is_open());
    nothing_left(&mut sheets);
}

/// Three parts, so that something can happen between two of them.
fn large() -> Vec<u8> {
    let mut content = TABLE.to_vec();
    content.extend(b"0123456789,0123456789\n".repeat(20));
    content
}

#[test]
fn a_right_that_ends_during_a_save_leaves_the_cells_and_the_old_file() {
    let old = large();
    let (host, mut sheets) = opened(&old);
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.step();
    assert!(sheets.is_saving());
    host.borrow_mut().end();
    sheets.step();
    assert!(!sheets.is_saving());
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert!(sheets.is_unsaved() && !sheets.can_save());
    assert_eq!(host.borrow_mut().stored(), old);
    // Files opens it again, or an unlock renews the right.
    host.borrow_mut().grant(FILE, 1, true);
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    let new = [EDITED, &old[TABLE.len()..]].concat();
    assert_eq!(host.borrow_mut().stored(), new);
}

#[test]
fn a_right_that_ends_between_saves_shows_in_the_title() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().end();
    let before = sheets.generation();
    sheets.right_ended();
    assert_ne!(sheets.generation(), before);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    start_save(&mut sheets);
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    // The old revision still decides: Files saved in the meantime.
    host.borrow_mut().save(FILE, FROM_FILES);
    host.borrow_mut().grant(FILE, 2, true);
    sheets.open(FILE, 2, true);
    conflict(&mut sheets);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn a_save_that_files_interrupts_can_be_repeated() {
    let (host, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.step();
    let mut begin = wire::Header::new(wire::BEGIN, 9, EPOCH, FILE);
    begin.revision = 1;
    begin.length = 9;
    begin.name_length = 9;
    host.borrow_mut().send(begin, b"Table.csv");
    sheets.step();
    assert_eq!(sheets.notice(), Some(Notice::Failed(Error::Busy)));
    assert!(sheets.can_save());
    let mut abort = wire::Header::new(wire::ABORT, 9, EPOCH, FILE);
    abort.revision = 1;
    host.borrow_mut().send(abort, &[]);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
}

#[test]
fn renewed_table_retries_a_failed_read_without_another_commit() {
    for (lost, revision, outcome) in [
        (Lose::CommitReply, 2, Notice::Saved),
        (Lose::CommitRequest, 1, Notice::Unsaved),
    ] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().lose = lost;
        start_save(&mut sheets);
        finish_save(&mut sheets);
        let commits = host.borrow().sent(wire::COMMIT);
        sheets.connect(channel(&host)).unwrap();
        host.borrow_mut().grant(FILE, revision, true);
        host.borrow_mut().lose = Lose::ReadIo;
        sheets.open_again(FILE, revision);
        assert_eq!(sheets.notice(), Some(Notice::Uncertain));
        assert!(!sheets.can_save());
        let reads = host.borrow().sent(wire::READ);
        sheets.step();
        assert_eq!(host.borrow().sent(wire::READ), reads);
        host.borrow_mut().lose = Lose::Nothing;
        // The app counts ticks until the read, and may sleep after it.
        for _ in 0..256 {
            assert_eq!(
                sheets.reads_again(),
                host.borrow().sent(wire::READ) == reads
            );
            sheets.step();
        }
        assert!(!sheets.reads_again());
        assert_eq!(sheets.notice(), Some(outcome));
        assert_eq!(sheets.can_save(), outcome == Notice::Unsaved);
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(host.borrow().sent(wire::COMMIT), commits);
        assert_eq!(host.borrow().sent(wire::READ), reads + 1);
    }
}

#[test]
fn renewed_table_stops_retrying_when_the_grant_ends() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().lose = Lose::CommitReply;
    start_save(&mut sheets);
    finish_save(&mut sheets);
    sheets.connect(channel(&host)).unwrap();
    host.borrow_mut().grant(FILE, 2, true);
    host.borrow_mut().lose = Lose::ReadIo;
    sheets.open_again(FILE, 2);
    assert_eq!(sheets.notice(), Some(Notice::Uncertain));
    assert!(sheets.reads_again());
    sheets.right_ended();
    assert!(!sheets.reads_again());
    let sent = host.borrow().sent.len();
    for _ in 0..256 {
        sheets.step();
    }
    assert_eq!(host.borrow().sent.len(), sent);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
}

#[test]
fn an_unknown_save_result_is_read_before_anything_is_said() {
    for (lose, files, notice) in [
        (Lose::CommitReply, None, Notice::Saved),
        (Lose::CommitRequest, None, Notice::Unsaved),
        (Lose::CommitRequest, Some(FROM_FILES), Notice::Conflict),
        (Lose::CommitReply, Some(FROM_FILES), Notice::Conflict),
    ] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().lose = lose;
        start_save(&mut sheets);
        finish_save(&mut sheets);
        assert_eq!(sheets.notice(), Some(Notice::Uncertain));
        assert!(sheets.is_unsaved() && !sheets.can_save());
        host.borrow_mut().lose = Lose::Nothing;
        if let Some(content) = files {
            host.borrow_mut().save(FILE, content);
        }
        let stored = host.borrow_mut().stored();
        sheets.connect(channel(&host)).unwrap();
        assert_eq!(sheets.notice(), Some(Notice::Uncertain));
        sheets.open(FILE, 1, true);
        assert_eq!(sheets.notice(), Some(notice));
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(sheets.can_save(), notice == Notice::Unsaved);
        assert_eq!(host.borrow_mut().stored(), stored);
    }
}

/// Why init renews a right only through a new GRANT of Files.
#[test]
fn a_held_commit_is_refused_after_the_new_grant() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().lose = Lose::CommitRequest;
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Uncertain));
    host.borrow_mut().lose = Lose::Nothing;
    host.borrow_mut().grant(FILE, 1, true);
    assert_eq!(host.borrow_mut().deliver(), Status::Access as i32);
    sheets.connect(channel(&host)).unwrap();
    sheets.open(FILE, 1, true);
    // Sheets said "not saved", and that stays true.
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    assert_eq!(host.borrow_mut().deliver(), Status::Access as i32);
    assert_eq!(host.borrow_mut().stored(), TABLE);
    // Nor does it end a later save early.
    start_save(&mut sheets);
    assert_eq!(host.borrow_mut().deliver(), Status::Access as i32);
    sheets.step();
    assert_eq!(host.borrow_mut().deliver(), Status::Access as i32);
    assert_eq!(host.borrow_mut().stored(), TABLE);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert_eq!(host.borrow_mut().stored(), EDITED);
}

#[test]
fn a_lost_connection_does_not_stop_the_next_file() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().lose = Lose::CommitReply;
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Uncertain));
    sheets.request_close();
    sheets.choose(Action::Discard);
    // Over lost endpoints only init can end the right.
    assert!(!sheets.is_open() && host.borrow_mut().app_may_read());
    host.borrow_mut().lose = Lose::Nothing;
    host.borrow_mut().grant(FILE, 2, true);
    sheets.connect(channel(&host)).unwrap();
    sheets.open(FILE, 2, true);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(sheets.notice(), None);
}

#[test]
fn closing_ends_the_right_and_asks_first_with_unsaved_cells() {
    use PhysicalKey::*;
    let (host, mut sheets) = opened(TABLE);
    sheets.request_close();
    assert!(!sheets.is_open() && !host.borrow_mut().app_may_read());
    assert_eq!(sheets.cells().table().rows(), 0);

    // An open cell counts as unsaved.
    let (host, mut sheets) = opened(TABLE);
    keys(&mut sheets, &[Down, Right, Digit7]);
    sheets.request_close();
    assert_eq!(sheets.ask(), Some(Ask::Close));
    assert_eq!(
        sheets.actions(),
        [Action::Save, Action::Keep, Action::Discard]
    );
    keys(&mut sheets, &[X, Tab, Escape]);
    assert!(sheets.is_open() && sheets.ask().is_none());
    assert_eq!(sheets.cells().draft(), Some("7"));
    assert!(host.borrow_mut().app_may_read());

    sheets.request_close();
    assert_eq!(sheets.focus(), Action::Keep);
    sheets.choose(Action::Save);
    assert!(sheets.is_open());
    finish_save(&mut sheets);
    assert!(!sheets.is_open() && !host.borrow_mut().app_may_read());
    assert_eq!(host.borrow_mut().stored(), EDITED);

    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    sheets.request_close();
    keys(&mut sheets, &[Tab, Space]);
    assert!(!sheets.is_open() && !host.borrow_mut().app_may_read());
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
}

#[test]
fn closing_waits_for_the_save_and_stays_open_when_it_fails() {
    let (host, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.request_close();
    assert!(sheets.is_open() && sheets.ask().is_none());
    host.borrow_mut().end();
    finish_save(&mut sheets);
    assert!(sheets.is_open());
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    sheets.request_close();
    // Saving is not possible, so it is not offered.
    assert_eq!(sheets.actions(), [Action::Keep, Action::Discard]);
    sheets.choose(Action::Keep);
    // The earlier close does not apply to a later save.
    host.borrow_mut().grant(FILE, 1, true);
    sheets.open(FILE, 1, true);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert!(sheets.is_open());
}

#[test]
fn a_save_that_cannot_start_forgets_the_close() {
    let (_, mut sheets) = opened(TABLE);
    keys(&mut sheets, &[PhysicalKey::Down, PhysicalKey::Digit7]);
    sheets.request_close();
    with(Heap::Limited(0), || sheets.choose(Action::Save));
    assert!(sheets.is_open() && !sheets.is_saving());
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert!(sheets.is_open());
}

#[test]
fn new_endpoints_during_a_save_drop_the_close_that_waited_for_it() {
    let (host, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    sheets.step();
    sheets.request_close();
    host.borrow_mut().grant(FILE, 1, true);
    sheets.connect(channel(&host)).unwrap();
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert!(sheets.is_open());
}

/// STAT cannot tell the two files apart by `created`: that stamp belongs to the
/// number and stays. Deleting and saving again only raise the revision.
#[test]
fn a_new_file_with_the_same_number_is_a_conflict() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    let created = host.borrow().service.table().entries[FILE as usize].created;
    host.borrow_mut().remove(FILE);
    let revision = host.borrow_mut().save(FILE, FROM_FILES);
    let entry = host.borrow().service.table().entries[FILE as usize];
    assert_eq!((entry.created, entry.revision), (created, revision));
    host.borrow_mut().grant(FILE, revision, true);
    sheets.connect(channel(&host)).unwrap();
    sheets.open(FILE, revision, true);
    conflict(&mut sheets);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert!(!sheets.can_save());
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn another_file_opens_after_the_unsaved_cells_are_stored() {
    for typed_on in [false, true] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().save(2, FROM_FILES);
        host.borrow_mut().grant(2, 1, true);
        // The person closes Files at once.
        host.borrow_mut().files_ended();
        sheets.open(2, 1, true);
        assert!(sheets.is_saving());
        assert_eq!(sheets.held_object(), Some(FILE));
        if typed_on {
            keys(&mut sheets, &[PhysicalKey::Digit8, PhysicalKey::Enter]);
        }
        while sheets.is_saving() {
            sheets.step();
        }
        assert_eq!(sheets.held_object(), Some(2));
        assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
        assert_eq!((sheets.is_open(), sheets.notice()), (true, None));
        assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
        assert!(host.borrow().on_disk(EDITED));
        assert_eq!(host.borrow().on_disk(b"Item,Qty\nPaper,8\n"), typed_on);
    }
}

#[test]
fn declining_a_renewal_cancels_only_the_matching_queued_grant() {
    for matching in [true, false] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().save(2, TABLE);
        let revision = host.borrow_mut().save(2, FROM_FILES);
        host.borrow_mut().grant(2, revision, true);
        sheets.open(2, revision, true);
        assert!(sheets.is_saving());
        sheets.open_again(2, if matching { revision } else { revision - 1 });
        while sheets.is_saving() {
            sheets.step();
        }
        assert!(host.borrow().on_disk(EDITED));
        assert_eq!(sheets.held_object(), Some(if matching { FILE } else { 2 }));
        assert_eq!(
            sheets.cells().table().cell(1, 0),
            Some(if matching { "Paper" } else { "Pens" })
        );
    }
}

#[test]
fn cells_that_cannot_be_stored_stay_open_with_their_right() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    // Files changed the open file in the meantime.
    host.borrow_mut().save(FILE, FROM_FILES);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    while sheets.is_saving() {
        sheets.step();
    }
    assert_eq!(sheets.notice(), Some(Notice::Conflict));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    // The next file goes back, so Files can open another one.
    assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
    host.borrow_mut().grant(2, 1, true);
    // The right on the first file is still there.
    sheets.choose(Action::Keep);
    sheets.choose(Action::Save);
    sheets.choose(Action::ReadNew);
    assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
}

#[test]
fn closing_during_the_save_opens_no_other_file() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    sheets.request_close();
    while sheets.is_saving() {
        sheets.step();
    }
    assert!(!sheets.is_open());
    assert!(host.borrow_mut().stored().contains(&b'7'));
    assert_eq!(host.borrow().sent(wire::END_GRANT), 2);
}

#[test]
fn a_close_that_was_asked_for_ends_with_the_next_file() {
    // The question is still open, or the close waits for a save.
    for asked in [true, false] {
        let (host, mut sheets) = opened(TABLE);
        host.borrow_mut().save(2, FROM_FILES);
        edit(&mut sheets);
        if !asked {
            start_save(&mut sheets);
        }
        sheets.request_close();
        assert_eq!(sheets.ask(), asked.then_some(Ask::Close));
        host.borrow_mut().grant(2, 1, true);
        sheets.open(2, 1, true);
        sheets.choose(Action::Discard);
        assert!(sheets.is_saving() && sheets.ask().is_none());
        finish_save(&mut sheets);
        assert!(sheets.is_open());
        assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
        assert!(host.borrow().on_disk(EDITED));
        assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
    }
}

#[test]
fn a_file_that_waits_goes_back_during_the_save_when_another_one_is_chosen() {
    let (host, mut sheets) = opened(&large());
    for object in [2, 3] {
        host.borrow_mut().save(object, FROM_FILES);
    }
    edit(&mut sheets);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    sheets.step();
    // The right on the open file ended meanwhile, which makes room for a third one.
    host.borrow_mut().remove(FILE);
    host.borrow_mut().grant(3, 1, true);
    assert!(sheets.is_saving());
    sheets.open(3, 1, true);
    assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
    host.borrow_mut().grant(2, 1, true);
}

#[test]
fn a_connection_lost_during_a_save_ends_the_save_and_keeps_the_cells() {
    let old = large();
    let (host, mut sheets) = opened(&old);
    for object in [2, 3] {
        host.borrow_mut().save(object, FROM_FILES);
    }
    edit(&mut sheets);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    host.borrow_mut().lose = Lose::EndReply;
    sheets.open(3, 1, true);
    assert!(sheets.is_saving());
    sheets.step();
    assert!(!sheets.is_saving() && sheets.is_open() && sheets.is_unsaved());
    assert_eq!(sheets.notice(), Some(Notice::Failed(Error::Closed)));
    assert_eq!(host.borrow_mut().stored(), old);
}

#[test]
fn the_next_file_can_be_changed_and_saved_after_the_automatic_save() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    finish_save(&mut sheets);
    edit(&mut sheets);
    let changed = sheets.cells().table().export_kept().unwrap();
    assert_ne!(changed, FROM_FILES);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
    assert!(host.borrow().on_disk(&changed) && host.borrow().on_disk(EDITED));
}

#[test]
fn a_right_that_comes_again_counts_only_for_the_open_file() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    let revision = host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, revision, true);
    sheets.open_again(2, revision);
    // The other file does not open and its right is over; the cells stay.
    assert!(sheets.is_unsaved() && host.borrow_mut().app_may_read());
    sheets.open_again(FILE, 1);
    assert_eq!(sheets.notice(), Some(Notice::Unsaved));
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(sheets.notice(), Some(Notice::Saved));
}

#[test]
fn a_new_right_on_the_open_file_is_the_one_that_closing_ends() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    let revision = host.borrow_mut().save(FILE, FROM_FILES);
    host.borrow_mut().grant(FILE, revision, true);
    sheets.open(FILE, revision, true);
    assert!(sheets.is_unsaved() && host.borrow_mut().app_may_read());
    sheets.request_close();
    sheets.choose(Action::Discard);
    assert!(!sheets.is_open() && !host.borrow_mut().app_may_read());
}

#[test]
fn new_endpoints_give_back_the_file_that_waited() {
    let (host, mut sheets) = opened(&large());
    edit(&mut sheets);
    start_save(&mut sheets);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    assert_eq!(host.borrow().sent(wire::END_GRANT), 0);
    sheets.connect(channel(&host)).unwrap();
    assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
    assert!(sheets.is_open() && sheets.is_unsaved());
}

#[test]
fn the_same_file_again_goes_before_a_file_that_waits() {
    let old = large();
    let (host, mut sheets) = opened(&old);
    edit(&mut sheets);
    start_save(&mut sheets);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    host.borrow_mut().grant(FILE, 1, true);
    sheets.open(FILE, 1, true);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
}

#[test]
fn the_same_file_opened_during_a_save_leaves_the_old_file_and_the_cells() {
    let old = large();
    {
        let (host, mut sheets) = opened(&old);
        edit(&mut sheets);
        start_save(&mut sheets);
        sheets.step();
        host.borrow_mut().grant(FILE, 1, true);
        sheets.open(FILE, 1, true);
        assert!(!sheets.is_saving() && sheets.is_unsaved());
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(host.borrow_mut().stored(), old);
        assert!(sheets.can_save());
        assert_eq!(host.borrow().sent(wire::END_GRANT), 0);
    }
}

#[test]
fn a_right_to_read_changes_no_cell() {
    use PhysicalKey::*;
    let (host, mut sheets) = granted(TABLE, false);
    sheets.open(FILE, 1, false);
    assert_eq!(sheets.notice(), Some(Notice::ReadOnly));
    keys(&mut sheets, &[Down, Right, Digit7, Enter, Delete, Insert]);
    assert_eq!(sheets.cells().cursor(), (1, 1));
    assert_eq!(sheets.cells().table().export_kept().unwrap(), TABLE);
    start_save(&mut sheets);
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
}

const SIZE: (u32, u32) = (320, 484);

/// The surface drawn in tiles of 16 x 16, as the app does.
fn body(view: &View) -> Vec<u32> {
    let mut out = vec![0; (SIZE.0 * SIZE.1) as usize];
    for top in (0..SIZE.1).step_by(16) {
        for left in (0..SIZE.0).step_by(16) {
            let height = 16.min(SIZE.1 - top);
            let mut tile = vec![0; 16 * height as usize];
            view.tile(left, top, 16, height, &mut tile);
            for (index, row) in tile.chunks(16).enumerate() {
                let at = ((top + index as u32) * SIZE.0 + left) as usize;
                out[at..at + 16].copy_from_slice(row);
            }
        }
    }
    out
}

#[test]
fn the_cells_are_drawn_below_the_title_also_for_the_sample() {
    let sample = Sheets::sample(buffers()).unwrap();
    let (_host, sheets) = opened(TABLE);
    for sheets in [&sample, &sheets] {
        let drawn = body(&View::new(sheets, SIZE.0, SIZE.1, 1));
        let grid = (SIZE.0, SIZE.1 - 52);
        let frame = Frame::new(sheets.cells(), grid.0, grid.1, 1);
        assert!(drawn[(52 * SIZE.0) as usize..] == Picture::of(&frame, grid).pixels);
    }
    // Only the sample says that it is one.
    let title = |sheets: &Sheets| {
        let drawn = body(&View::new(sheets, SIZE.0, SIZE.1, 1));
        drawn[..(52 * SIZE.0) as usize].to_vec()
    };
    assert!(title(&sample) != title(&sheets));
}

#[test]
fn a_read_only_file_opens_a_cell_only_to_read_it() {
    use PhysicalKey::*;
    let (_host, mut sheets) = granted(TABLE, false);
    sheets.open(FILE, 1, false);
    sheets.open_again(FILE, 1);
    assert_eq!(sheets.notice(), Some(Notice::ReadOnly));
    let text = sheets.cells().table().cell(0, 0).unwrap().to_owned();
    for close in [Enter, KeypadEnter, Escape] {
        keys(
            &mut sheets,
            &[F2, A, Space, Backspace, Delete, Home, Delete],
        );
        assert_eq!(sheets.cells().draft(), Some(text.as_str()));
        assert_eq!(sheets.cells().draft_caret(), 0);
        assert_eq!(sheets.notice(), Some(Notice::ReadOnly));
        keys(&mut sheets, &[close]);
        assert_eq!(sheets.cells().draft(), None);
    }
    keys(&mut sheets, &[A, Insert, Delete, Enter]);
    assert_eq!(sheets.cells().draft(), Some(text.as_str()));
    assert_eq!(sheets.cells().edits(), 0);
    sheets.request_close();
    assert!(!sheets.is_open());
}

/// The middle of what the window has for `action`.
fn place(sheets: &Sheets, size: (u32, u32), scale: u32, target: Target) -> Option<(u32, u32)> {
    let view = View::new(sheets, size.0, size.1, scale);
    let hits = |(x, y): &(u32, u32)| view.hit(*x, *y) == Some(target);
    let all = (0..size.0 * size.1).map(|at| (at % size.0, at / size.0));
    let first = all.clone().find(hits)?;
    let last = all.rev().find(hits)?;
    Some(((first.0 + last.0) / 2, (first.1 + last.1) / 2))
}
/// The middle of a cell: below the title, the line and the names of the columns.
fn cell(row: u32, column: u32) -> (u32, u32) {
    let width = pixels::column(1);
    let top = 52 + pixels::LINE + pixels::ROW * (row + 1);
    let left = pixels::gutter(1) + width * column;
    (left + width / 2, top + pixels::ROW / 2)
}
fn click(sheets: &mut Sheets, at: (u32, u32), right: bool) {
    let target = View::new(sheets, SIZE.0, SIZE.1, 1).hit(at.0, at.1);
    sheets.click(target, right);
}

#[test]
fn a_click_selects_a_cell_and_keeps_what_was_typed() {
    use PhysicalKey::*;
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    click(&mut sheets, cell(1, 1), false);
    assert_eq!(sheets.cells().cursor(), (1, 1));
    keys(&mut sheets, &[X]);
    // In the cell itself nothing happens, and neither beside the table.
    for at in [cell(1, 1), cell(1, 2), cell(2, 0), (5, 130)] {
        click(&mut sheets, at, false);
        assert_eq!(sheets.cells().draft(), Some("x"));
    }
    click(&mut sheets, cell(0, 0), false);
    assert_eq!(sheets.cells().cursor(), (0, 0));
    assert_eq!(sheets.cells().draft(), None);
    assert_eq!(sheets.cells().table().cell(1, 1), Some("x"));
    assert!(sheets.can_save());
    // Without the right to write, a click still selects, but nothing changes.
    let (_host, mut sheets) = granted(b"a,b\nc,d\n", false);
    sheets.open(FILE, 1, false);
    keys(&mut sheets, &[F2]);
    click(&mut sheets, cell(1, 0), true);
    assert_eq!((sheets.cells().cursor(), sheets.ask()), ((1, 0), None));
    keys(&mut sheets, &[Menu]);
    assert_eq!((sheets.ask(), sheets.cells().edits()), (None, 0));
}

#[test]
fn the_menu_changes_the_table_by_mouse_and_by_keyboard() {
    use PhysicalKey::*;
    let size = |sheets: &Sheets| {
        let table = sheets.cells().table();
        (table.rows(), table.columns())
    };
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    let cell = cell(1, 0);
    let steps = [
        (Action::InsertRow, (3, 2)),
        (Action::Undo, (2, 2)),
        (Action::Redo, (3, 2)),
        (Action::InsertColumn, (3, 3)),
        (Action::DeleteColumn, (3, 2)),
        (Action::DeleteRow, (2, 2)),
        (Action::Keep, (2, 2)),
    ];
    for (action, after) in steps {
        click(&mut sheets, cell, true);
        assert_eq!(sheets.ask(), Some(Ask::Menu));
        let at = place(&sheets, SIZE, 1, Target::Action(action)).unwrap();
        // The right button chooses nothing, and beside a button is nothing.
        click(&mut sheets, at, true);
        click(&mut sheets, cell, false);
        assert_eq!(sheets.ask(), Some(Ask::Menu));
        click(&mut sheets, at, false);
        assert_eq!((size(&sheets), sheets.ask()), (after, None), "{action:?}");
    }

    // The same with the keys of the menu in Files; the button in the title opens it.
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    let button = place(&sheets, SIZE, 1, Target::Action(Action::Menu)).unwrap();
    click(&mut sheets, cell, false);
    click(&mut sheets, button, false);
    assert_eq!(sheets.focus(), Action::InsertRow);
    // Nothing to undo yet.
    keys(&mut sheets, &[Down, Down, Right]);
    assert_eq!(sheets.focus(), Action::DeleteColumn);
    keys(&mut sheets, &[Tab]);
    assert_eq!(sheets.focus(), Action::Keep);
    sheets.choose(Action::Undo);
    assert_eq!(sheets.ask(), Some(Ask::Menu));
    keys(&mut sheets, &[Up, Left, Enter]);
    assert_eq!((size(&sheets), sheets.ask()), ((1, 2), None));
    keys(&mut sheets, &[X]);
    let shift = KeyboardModifiers {
        left_shift: true,
        ..KeyboardModifiers::default()
    };
    // The open cell is kept first.
    press(&mut sheets, F10, shift);
    assert_eq!(sheets.cells().table().cell(0, 0), Some("x"));
    keys(&mut sheets, &[Escape, Menu]);
    assert_eq!(sheets.ask(), Some(Ask::Menu));
    press(&mut sheets, Tab, shift);
    assert_eq!(sheets.focus(), Action::Keep);
    // A person who types on reaches no choice.
    keys(&mut sheets, &[Tab, A, Enter]);
    assert_eq!((size(&sheets), sheets.ask()), ((1, 2), None));
}

#[test]
fn the_menu_fits_the_smallest_window_and_shows_its_focus() {
    let font = Font::new(Size::Small, Weight::Semibold, false);
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    keys(&mut sheets, &[PhysicalKey::Menu]);
    for scale in [1, 2] {
        let size = (320 * scale, 234 * scale);
        let mut last = Vec::new();
        for action in sheets.actions() {
            let view = View::new(&sheets, size.0, size.1, scale);
            let hits = |x: u32, y: u32| view.hit(x, y) == Some(Target::Action(*action));
            let (x, y) = place(&sheets, size, scale, Target::Action(*action)).unwrap();
            let wide = (0..size.0).filter(|x| hits(*x, y)).count() as u32;
            let high = (0..size.1).filter(|y| hits(x, *y)).count() as u32;
            assert_eq!(high, 36 * scale, "{action:?}");
            assert!(!last.contains(&(x, y)));
            last.push((x, y));
            for labels in [&ENGLISH, &DUTCH] {
                let (symbol, text) = choice(*action, Some(Ask::Menu), labels);
                let used = 2 * 8 + symbol.map_or(0, |_| 18 + 8);
                assert!((font.measure(text) + used) * scale <= wide, "{text}");
            }
        }
    }
    // Every choice that can be reached looks different when it has the focus.
    let mut seen = Vec::new();
    for _ in 0..5 {
        let drawn = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
        assert!(!seen.contains(&drawn));
        seen.push(drawn);
        keys(&mut sheets, &[PhysicalKey::Tab]);
    }
    assert!(seen[0] == body(&View::new(&sheets, SIZE.0, SIZE.1, 1)));
}

#[test]
fn every_state_has_words_that_fit_and_buttons_that_answer() {
    let small = Font::new(Size::Small, Weight::Regular, false);
    let strong = Font::new(Size::Body, Weight::Semibold, false);
    let notices = [
        Notice::ReadOnly,
        Notice::Saving,
        Notice::Saved,
        Notice::Reopen,
        Notice::Conflict,
        Notice::Uncertain,
        Notice::NotText,
        Notice::NoTable,
        Notice::TooLarge,
        Notice::Damaged,
        Notice::Failed(Error::Closed),
        Notice::Failed(Error::Service(Status::Full)),
        Notice::Failed(Error::Service(Status::Quota)),
        Notice::Failed(Error::Service(Status::Io)),
        Notice::Failed(Error::Busy),
    ];
    for labels in [&ENGLISH, &DUTCH] {
        for notice in notices {
            let text = words(notice, labels);
            assert!(small.measure(text) <= SIZE.0 - 48 - 8, "{text}");
        }
        assert!(small.measure(labels.sheets_empty()) <= SIZE.0 - 48 - 8);
        for ask in [Ask::Close, Ask::Conflict] {
            for action in [Action::Save, Action::Keep, Action::Discard, Action::ReadNew] {
                let (symbol, text) = choice(action, Some(ask), labels);
                let used = 2 * 14 + symbol.map_or(0, |_| 18 + 8);
                assert!(strong.measure(text) + used <= SIZE.0 - 64, "{text}");
            }
        }
    }

    let (_host, mut sheets) = opened(TABLE);
    let choices = |sheets: &Sheets, scale: u32| {
        let view = View::new(sheets, SIZE.0 * scale, SIZE.1 * scale, scale);
        let mut found = Vec::new();
        for y in (0..SIZE.1 * scale).step_by(4) {
            for x in (0..SIZE.0 * scale).step_by(4) {
                if let Some(Target::Action(action)) = view.hit(x, y) {
                    if !found.contains(&action) {
                        found.push(action);
                    }
                }
            }
        }
        found
    };
    assert_eq!(choices(&sheets, 1), [Action::Menu]);
    let clean = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
    edit(&mut sheets);
    assert_ne!(body(&View::new(&sheets, SIZE.0, SIZE.1, 1)), clean);
    for scale in [1, 2] {
        assert_eq!(choices(&sheets, scale), [Action::Save, Action::Menu]);
    }
    sheets.request_close();
    for scale in [1, 2] {
        assert_eq!(choices(&sheets, scale), sheets.actions());
    }
    let keep = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
    keys(&mut sheets, &[PhysicalKey::Tab]);
    assert_ne!(body(&View::new(&sheets, SIZE.0, SIZE.1, 1)), keep);
}

const LONG: &str = "A long value that no window shows in one line and ends with ";
/// The question about a newer version in all its forms.
fn newer_states(long: &str) -> Vec<(&'static str, Sheets<'static>)> {
    use PhysicalKey::*;
    let own = format!("a,b\n{long}one,2\n,3\n");
    let newer = format!("a,B\n{long}two,4\n5,\n");
    let mut states = vec![(
        "newer values",
        differing(own.as_bytes(), newer.as_bytes()).1,
    )];
    let (_, mut sheets) = differing(own.as_bytes(), newer.as_bytes());
    keys(&mut sheets, &[Tab, Down, Down, Space]);
    states.push(("one left out", sheets));
    let (_, mut sheets) = differing(OWN, b"a,b\nc,d\n");
    keys(&mut sheets, &[Tab, Space]);
    states.push(("none chosen", sheets));
    states.push(("other size", differing(OWN, b"x,y,z\n").1));
    for (name, action, last) in [
        ("changed before replacing", Action::ReadNew, NEWER),
        ("changed before saving", Action::SaveMine, NEWER),
        ("other size again", Action::ReadNew, b"x\n".as_slice()),
    ] {
        let (host, mut sheets) = differing(OWN, b"x,b\nc,d\n");
        host.borrow_mut().save(FILE, last);
        sheets.choose(action);
        states.push((name, sheets));
    }
    let many = |cell: &str| format!("{cell},{cell}\n").repeat(100);
    let (_, mut sheets) = differing(many("own").as_bytes(), many("new").as_bytes());
    keys(&mut sheets, &[Tab, End]);
    states.push(("many", sheets));
    states.push(("unreadable", differing(OWN, b"a,b\nc\n").1));
    states
}

#[test]
fn undo_brings_the_own_table_back_after_the_right_to_write_ended() {
    let (host, mut sheets) = opened(OWN);
    keys(&mut sheets, &[PhysicalKey::Digit9, PhysicalKey::Enter]);
    let own = content(&sheets);
    host.borrow_mut().end();
    sheets.right_ended();
    host.borrow_mut().save(FILE, NEWER);
    host.borrow_mut().grant(FILE, 2, false);
    sheets.open(FILE, 2, false);
    conflict(&mut sheets);
    assert!(!sheets.actions().contains(&Action::SaveMine));
    sheets.choose(Action::ReadNew);
    assert_eq!(content(&sheets), "a,B\r\nC,D\r\n");
    undo_keys(&mut sheets, &[UNDO]);
    assert_eq!(content(&sheets), own);
    assert!(sheets.is_unsaved());
    // Without the right to write nothing else changes.
    undo_keys(&mut sheets, &[UNDO]);
    assert_eq!(content(&sheets), own);
    undo_keys(&mut sheets, &[REDO[0]]);
    assert_eq!(content(&sheets), "a,B\r\nC,D\r\n");
}

#[test]
fn nothing_is_asked_when_the_file_gets_the_own_cells_meanwhile() {
    for action in [Action::ReadNew, Action::SaveMine] {
        let (host, mut sheets) = differing(OWN, NEWER);
        let own = content(&sheets);
        host.borrow_mut().save(FILE, own.as_bytes());
        sheets.choose(action);
        assert_eq!((sheets.ask(), sheets.review().is_some()), (None, false));
        assert_eq!(sheets.notice(), Some(Notice::Saved), "{action:?}");
        assert_eq!(content(&sheets), own);
        assert!(!sheets.is_unsaved());
    }
}

#[test]
fn a_click_in_the_list_moves_no_line() {
    const WINDOW: (u32, u32) = (640, 460);
    let many = |cell: &str| format!("{cell},{cell}\n").repeat(4);
    let (_, mut sheets) = differing(many("own").as_bytes(), many("new").as_bytes());
    let lines = |sheets: &Sheets| {
        let view = View::new(sheets, WINDOW.0, WINDOW.1, 1);
        let mut found = Vec::new();
        for y in 0..WINDOW.1 {
            if let Some(Target::Change(line)) = view.hit(WINDOW.0 / 2, y) {
                if found.last().is_none_or(|(last, _)| *last != line) {
                    found.push((line, y));
                }
            }
        }
        found
    };
    keys(&mut sheets, &[PhysicalKey::Tab, PhysicalKey::End]);
    let before = lines(&sheets);
    assert!(before.len() > 1 && before.len() < 8, "{before:?}");
    assert_eq!(before.last().unwrap().0, 7);
    for (line, y) in before.clone() {
        let target = View::new(&sheets, WINDOW.0, WINDOW.1, 1).hit(WINDOW.0 / 2, y + 4);
        sheets.click(target, false);
        assert_eq!(sheets.review().unwrap().at(), line);
        assert_eq!(lines(&sheets)[0], before[0], "after a click on {line}");
    }
}

#[test]
fn a_small_window_still_says_what_a_choice_does() {
    for (name, mut sheets) in newer_states(&LONG.repeat(3)) {
        for ((width, height), percent) in [((400, 300), 100), ((640, 460), 100), ((800, 560), 200)]
        {
            sheets.system_text(percent);
            let mut out = vec![0; (width * height) as usize];
            let texts = probe::record(|| {
                View::new(&sheets, width, height, 1).tile(0, 0, width, height, &mut out);
            });
            let shown: String = texts.iter().map(|text| format!("{} ", text.text)).collect();
            let again = match sheets.review().and_then(|review| review.again) {
                Some(Again::NothingReplaced) => "Nothing was replaced.",
                Some(Again::NothingSaved) => "Nothing was saved.",
                None => "",
            };
            let (undo, saved) = match name {
                "unreadable" => ("Yours stays open.", ""),
                "none chosen" => ("Choose at least one change.", "Files keeps the last two."),
                _ => ("Undo brings", "Files keeps the last two."),
            };
            for text in [again, undo, saved] {
                assert!(shown.contains(text), "{name} {width}: {text} in {shown}");
            }
        }
    }
}

/// In every language, because the panel gives way to longer words.
#[test]
fn the_lowest_window_says_that_the_whole_table_goes() {
    const NAME: &str = "the_lowest_window_says_that_the_whole_table_goes";
    if std::env::var_os("OWN_PROCESS").is_none() {
        let mut own = std::process::Command::new(std::env::current_exe().unwrap());
        let own = own.args(["--exact", NAME, "--nocapture"]);
        assert!(own.env("OWN_PROCESS", "1").status().unwrap().success());
        return;
    }
    probe::in_every_language(|tag| {
        let mut states = newer_states("");
        states.retain(|(name, _)| name.starts_with("other size"));
        assert_eq!(states.len(), 2);
        for (name, sheets) in &mut states {
            let shown = |sheets: &Sheets| -> String {
                let mut out = vec![0; 320 * 183];
                let draw = || View::new(sheets, 320, 183, 1).tile(0, 0, 320, 183, &mut out);
                let texts = probe::record(draw);
                texts.iter().map(|text| format!("{} ", text.text)).collect()
            };
            // The warning first, and what replacing does as soon as the focus moves on.
            if sheets.focus() == Action::Again {
                let start = UI.sheets_again_replaced().split(' ').next().unwrap();
                for percent in [100, 150, 200] {
                    sheets.system_text(percent);
                    let first = shown(sheets);
                    assert!(first.contains(start), "{tag} {name} {percent}: {first}");
                }
                keys(sheets, &[PhysicalKey::Tab]);
            }
            for percent in [100, 150, 200] {
                sheets.system_text(percent);
                let text = shown(sheets);
                let says = text.contains(UI.sheets_replaces_all());
                assert!(says, "{tag} {name} {percent}: {text}");
            }
        }
    });
}

#[test]
fn every_choice_about_a_newer_version_is_in_the_window() {
    for (name, mut sheets) in newer_states(&LONG.repeat(3)) {
        for ((width, height), scale) in [((320, 183), 1), ((320, 260), 2), (SIZE, 1), (SIZE, 2)] {
            for percent in [100, 150, 200] {
                sheets.system_text(percent);
                let view = View::new(&sheets, width * scale, height * scale, scale);
                let mut found = std::collections::BTreeMap::new();
                for y in (0..height * scale).step_by(4) {
                    for x in (0..width * scale).step_by(4) {
                        if let Some(target) = view.hit(x, y) {
                            *found.entry(format!("{target:?}")).or_insert(0) += 1;
                        }
                    }
                }
                let at = format!("{name} {width}x{height} {scale} {percent}");
                for action in sheets.actions() {
                    let is_button = !matches!(action, Action::Changes | Action::Again);
                    let seen = found.contains_key(&format!("{:?}", Target::Action(*action)));
                    assert_eq!(
                        seen,
                        is_button && sheets.is_available(*action),
                        "{at} {action:?}"
                    );
                }
                // The line with the keyboard is always one of those in view.
                if let Some(review) = sheets.review().filter(|r| r.changes().is_some()) {
                    let line = format!("{:?}", Target::Change(review.at()));
                    assert!(found.contains_key(&line), "{at} {found:?}");
                }
            }
        }
    }
}

/// The states with words of their own, each with the name for a report.
fn worded_states() -> Vec<(&'static str, Sheets<'static>)> {
    use PhysicalKey::*;
    let mut states = vec![("no file", Document::new(APP, buffers()))];
    let mut read = granted(TABLE, false).1;
    read.open(FILE, 1, false);
    states.push(("read only", read));
    for (name, content) in [
        ("no table", b"a,b\nc\n".as_slice()),
        ("no text", b"a,\xff\n"),
    ] {
        let mut sheets = granted(content, true).1;
        sheets.open(FILE, 1, true);
        states.push((name, sheets));
    }
    states.push(("open", opened(TABLE).1));
    states.push(("empty table", opened(b"").1));
    let edited = || {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        (host, sheets)
    };
    states.push(("unsaved", edited().1));
    let mut close = edited().1;
    close.request_close();
    states.push(("close", close));
    let (host, mut ended) = edited();
    host.borrow_mut().end();
    ended.right_ended();
    states.push(("right ended", ended));
    let (host, mut ended) = edited();
    host.borrow_mut().end();
    ended.right_ended();
    ended.request_close();
    states.push(("close without saving", ended));
    let mut saving = edited().1;
    start_save(&mut saving);
    states.push(("saving", saving));
    let mut saved = edited().1;
    start_save(&mut saved);
    finish_save(&mut saved);
    states.push(("saved", saved));
    let (host, mut unknown) = edited();
    host.borrow_mut().lose = Lose::CommitReply;
    start_save(&mut unknown);
    finish_save(&mut unknown);
    assert_eq!(unknown.notice(), Some(Notice::Uncertain));
    states.push(("uncertain", unknown));
    let (host, mut busy) = edited();
    let mut begin = wire::Header::new(wire::BEGIN, 9, EPOCH, FILE);
    begin.revision = 1;
    begin.length = 9;
    begin.name_length = 9;
    host.borrow_mut().send(begin, b"Table.csv");
    start_save(&mut busy);
    finish_save(&mut busy);
    assert!(matches!(busy.notice(), Some(Notice::Failed(_))));
    assert_eq!(busy.actions(), [Action::Save]);
    states.push(("busy", busy));
    for ask in [false, true] {
        let (host, mut sheets) = edited();
        host.borrow_mut().end();
        sheets.right_ended();
        host.borrow_mut().save(FILE, FROM_FILES);
        host.borrow_mut().grant(FILE, 2, true);
        sheets.open(FILE, 2, true);
        assert_eq!(sheets.notice(), Some(Notice::Conflict));
        if ask {
            conflict(&mut sheets);
        }
        states.push((if ask { "conflict asked" } else { "conflict" }, sheets));
    }
    states.extend(newer_states(""));
    for tabs in 0..6 {
        let mut menu = edited().1;
        keys(&mut menu, &[Menu]);
        keys(&mut menu, &[Tab; 6][..tabs]);
        states.push(("menu", menu));
    }
    let mut refused = opened(b"a\nb\n").1;
    keys(&mut refused, &[Menu]);
    refused.choose(Action::DeleteColumn);
    assert!(refused.cells().refusal().is_some());
    states.push(("refused", refused));
    let mut formula = opened(TABLE).1;
    keys(
        &mut formula,
        &[Down, Right, Equal, Digit1, Slash, Digit0, Enter, Up, Down],
    );
    assert_eq!(formula.cells().table().cell(1, 1), Some("=1/0"));
    states.push(("formula", formula));
    states
}

/// Drawn in a process of its own, because the language holds for the whole program.
#[test]
fn every_text_is_whole_and_readable_in_every_language() {
    const NAME: &str = "every_text_is_whole_and_readable_in_every_language";
    if std::env::var_os("OWN_PROCESS").is_none() {
        let mut own = std::process::Command::new(std::env::current_exe().unwrap());
        let own = own.args(["--exact", NAME, "--nocapture"]);
        assert!(own.env("OWN_PROCESS", "1").status().unwrap().success());
        return;
    }
    let mut states = worded_states();
    let mut wrong = std::collections::BTreeSet::new();
    let small = Font::new(Size::Small, Weight::Regular, false);
    probe::in_every_language(|tag| {
        // The other failures of a save have the same place beside Save.
        let (_, busy) = states.iter().find(|(name, _)| *name == "busy").unwrap();
        let save = Target::Action(Action::Save);
        let view = View::new(busy, SIZE.0, SIZE.1, 1);
        let save = (0..SIZE.0).find(|x| view.hit(*x, 26) == Some(save));
        let room = save.unwrap() - 14 - 8;
        for status in [Status::Full, Status::Quota, Status::Io] {
            let text = words(Notice::Failed(Error::Service(status)), &UI);
            let fits = |part: &str| small.measure(part) <= room;
            let mut breaks = text.match_indices(' ');
            if !fits(text) && !breaks.any(|(at, _)| fits(&text[..at]) && fits(&text[at + 1..])) {
                wrong.insert(format!("{tag} beside Save: {text}"));
            }
        }
        for (name, sheets) in &mut states {
            // The colours do not depend on the language.
            let themes = [(false, false), (false, true), (true, false)];
            for (contrast, light) in &themes[..if tag == "en" { 3 } else { 1 }] {
                sheets.system_theme(*contrast, *light);
                // The size of its window on every screen, and that of the test profile.
                for (width, height) in [(320, 260), SIZE] {
                    // Three combinations for every language, two more for English and German.
                    let steps = [(1, 100), (2, 100), (1, 150), (1, 125), (2, 150)];
                    let two = ["en", "de"].contains(&tag);
                    for (scale, percent) in &steps[..if two { 5 } else { 3 }] {
                        let (scale, percent) = (*scale, *percent);
                        sheets.system_text(percent);
                        let grown =
                            |length: u32| (length * scale * u32::from(percent)).div_ceil(100);
                        let (width, height) = (grown(width), grown(height));
                        let mut out = vec![0; (width * height) as usize];
                        let texts = probe::record(|| {
                            View::new(sheets, width, height, scale)
                                .tile(0, 0, width, height, &mut out);
                        });
                        semantics::matches_the_window(sheets, (width, height), scale, &texts);
                        // A question and the menu lie over the cells.
                        let covered = match sheets.ask() {
                            None => probe::overlaps(&texts),
                            Some(_) => vec![],
                        };
                        for text in covered {
                            wrong.insert(format!("{tag} {name} {width}x{height}: {text}"));
                        }
                        for text in texts {
                            // The mark behind a text that was cut off.
                            if text.lost > 0 || text.contrast < 450 || text.text == "…" {
                                wrong.insert(format!(
                                    "{tag} {name} {width}x{height}: {:?} lost {} contrast {}",
                                    text.text, text.lost, text.contrast
                                ));
                            }
                        }
                    }
                }
            }
        }
    });
    assert!(wrong.is_empty(), "{} {wrong:#?}", wrong.len());
}

/// 256 bytes in each row of 16 cells. The formulas are one chain, so the first
/// one needs all of them.
fn chain(rows: usize, long: bool) -> Vec<u8> {
    // The allocation of a cell doubles, so 17 bytes take the most for their length.
    let (formulas, width, rest) = if long {
        (15 * rows / 16, 256, "")
    } else {
        (14 * rows, 17, "1")
    };
    let mut content = String::new();
    for index in 0..16 * rows {
        if (16..16 + formulas).contains(&index) {
            let next = index + 1;
            let column = char::from(b'A' + (next % 16) as u8);
            let formula = format!("={column}{}+", next / 16 + 1);
            content += &format!("{formula:0<width$}");
        } else {
            content += rest;
        }
        content.push(if index % 16 == 15 { '\n' } else { ',' });
    }
    assert_eq!(content.len(), 256 * rows);
    content.into()
}

#[test]
fn the_largest_files_fit_in_the_memory_of_the_native_app() {
    use PhysicalKey::*;
    assert!(include_str!("../src/app.rs").contains("ARENA_BYTES: usize = 1280 * 1024;"));
    // SAFETY: only here, once, before the first allocation in the arena.
    NATIVE
        .initialize(unsafe { &mut *std::ptr::addr_of_mut!(ARENA) })
        .unwrap();
    let step = |name: &str| {
        let usage = NATIVE.usage();
        let (used, peak) = (usage.engine_used, usage.high_water_engine);
        println!("{name}: {used} used, {} never used", usage.capacity - peak);
        assert_eq!(usage.failed_allocations, 0);
        // The largest export while it grows from 128 to 256 KiB, at any moment.
        let export = 3 * NATIVE_LIMITS.output_bytes;
        assert!(used + export <= usage.capacity, "{name}: {used}");
    };
    // The app window of the native run, and the most the surface protocol allows.
    const LARGEST: (u32, u32) = (1920, 1080);
    for ((rows, long), size) in [(256, true), (256, false), (192, false), (128, false)]
        .into_iter()
        .flat_map(|file| [(file, SIZE), (file, LARGEST)])
    {
        println!("{rows} rows, {long}, {size:?}");
        let content = chain(rows, long);
        let (host, _) = granted(&content, true);
        with(Heap::Native, || {
            let draw = |sheets: &Sheets| drop(View::new(sheets, size.0, size.1, 1));
            let mut memory = vec![0; 3 * MAX_LENGTH];
            let (draft, rest) = memory.split_at_mut(MAX_LENGTH);
            let (original, staging) = rest.split_at_mut(MAX_LENGTH);
            let buffers = Buffers {
                draft,
                original,
                staging,
            };
            let mut sheets = Document::new(APP, buffers);
            sheets.connect(channel(&host)).unwrap();
            sheets.open(FILE, 1, true);
            assert_eq!(sheets.notice(), None);
            step("open");
            draw(&sheets);
            step("draw");
            keys(&mut sheets, &[Down, F2, Backspace, Digit1, Enter]);
            draw(&sheets);
            step("edit");
            // A full history: 128 KiB of old and new text, or more steps than it has.
            for _ in 0..if long { 128 } else { 70 } {
                keys(&mut sheets, &[F2, Backspace, Digit2, Enter]);
                keys(&mut sheets, &[F2, Backspace, Digit1, Enter]);
            }
            step("full history");
            for key in [UNDO, REDO[0]] {
                let edits = sheets.cells().edits();
                undo_keys(&mut sheets, &[key; 128]);
                let steps = sheets.cells().edits() - edits;
                assert_eq!(steps, if long { 50 } else { 128 });
                draw(&sheets);
                step("undo or redo");
            }
            start_save(&mut sheets);
            finish_save(&mut sheets);
            step("save");
            // An app may not store two versions of the largest file.
            let quota = Notice::Failed(Error::Service(Status::Quota));
            let saved = rows <= 192;
            assert_eq!(
                sheets.notice(),
                Some(if saved { Notice::Saved } else { quota })
            );
            let typed = sheets.cells().table().cell(1, 0).unwrap().to_string();
            assert!(typed.starts_with("=B2+0") && typed.ends_with("01"));
            // Another version comes in while the old table is still there.
            with(Heap::Host, || {
                let text = String::from_utf8(content.clone()).unwrap();
                let edited = text.replacen(&typed.replace("01", "00"), &typed, 1);
                assert_ne!(edited, text);
                let stored = host.borrow_mut().stored();
                assert!(stored == if saved { edited } else { text }.as_bytes());
                host.borrow_mut().save(FILE, &content);
            });
            keys(&mut sheets, &[X, Enter]);
            start_save(&mut sheets);
            finish_save(&mut sheets);
            assert_eq!(sheets.ask(), Some(Ask::Conflict));
            draw(&sheets);
            sheets.choose(Action::ReadNew);
            assert_eq!(sheets.notice(), None);
            draw(&sheets);
            step("read again");
            // The table from before is still there, and so is this one after it.
            undo_keys(&mut sheets, &[UNDO, REDO[0]]);
            draw(&sheets);
            step("back and forward");
            // The volume has no room for a third version of the larger files.
            if rows == 128 {
                with(Heap::Host, || {
                    let other = String::from_utf8(content.clone()).unwrap();
                    let other = other.replacen(&typed.replace("01", "00"), &typed, 1);
                    host.borrow_mut().save(FILE, other.as_bytes());
                });
                keys(&mut sheets, &[X, Enter]);
                start_save(&mut sheets);
                finish_save(&mut sheets);
                assert!(sheets.review().is_some());
                draw(&sheets);
                step("a third table");
                sheets.choose(Action::ReadNew);
                assert_eq!(sheets.notice(), None);
            }
            press(
                &mut sheets,
                Home,
                KeyboardModifiers {
                    left_control: true,
                    ..KeyboardModifiers::default()
                },
            );
            // Every reference moves. A full cell has no place for a longer one, and
            // a full table none for a new row.
            let change = |sheets: &mut Sheets, key, modifiers, refused: Option<TableError>| {
                let before = NATIVE.usage().engine_used;
                press(sheets, key, modifiers);
                if refused.is_some() {
                    assert_eq!(NATIVE.usage().engine_used, before);
                }
                let refusal = refused.map(Refusal::Table);
                assert_eq!(sheets.cells().refusal(), refusal);
                draw(sheets);
                step("row or column");
            };
            let shift = KeyboardModifiers {
                left_shift: true,
                ..KeyboardModifiers::default()
            };
            let control = KeyboardModifiers {
                left_control: true,
                ..KeyboardModifiers::default()
            };
            let none = KeyboardModifiers::default();
            let field_limit = long.then_some(TableError::FieldLimit);
            let row_limit = (rows == 256).then_some(TableError::RowLimit);
            change(&mut sheets, Insert, none, field_limit.or(row_limit));
            keys(&mut sheets, &[Down]);
            change(&mut sheets, Delete, control, None);
            change(&mut sheets, Delete, shift, field_limit);
            if !long {
                change(&mut sheets, Insert, none, None);
                change(&mut sheets, Insert, shift, None);
            }
        });
    }
    // References that get longer: too long for the table, a table with no room for
    // the row, and one where it just fits.
    let text_limit = Some(Refusal::Table(TableError::TextLimit));
    let row_limit = Some(Refusal::Table(TableError::RowLimit));
    for (rows, key, left_control, refused) in [
        (140, Delete, true, text_limit),
        (256, Insert, false, row_limit),
        (72, Delete, true, None),
    ] {
        let cell = match key {
            Insert => format!("={}", ["A9"; 5].join("+")),
            _ => format!("={}", ["A2"; 18].join("+")),
        };
        let content = format!("{}\n", [cell.as_str(); 8].join(",")).repeat(rows);
        with(Heap::Native, || {
            let read = |content: &[u8]| {
                let before = NATIVE.usage().engine_used;
                let table = nieuw_os_table_editor::Table::import(content, NATIVE_LIMITS).unwrap();
                let cells = Editor::document(table).unwrap();
                (cells, NATIVE.usage().engine_used - before)
            };
            let (mut cells, opened) = read(content.as_bytes());
            let start = NATIVE.usage().engine_used;
            for (key, left_control) in [(Down, false), (key, left_control)] {
                cells.key(KeyboardEvent {
                    key,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers {
                        left_control,
                        ..KeyboardModifiers::default()
                    },
                });
            }
            let kept = NATIVE.usage().engine_used - start;
            assert_eq!(cells.refusal(), refused);
            let (_again, fresh) = read(&cells.table().export_kept().unwrap());
            println!("{key:?}, {rows} rows: {opened} + {kept}, {fresh} if read again");
            assert!(refused.is_none() || kept == 0);
            // Not more than the same table from a file takes.
            let history = if refused.is_none() { 32 * 1024 } else { 0 };
            assert!(opened + kept <= fresh + history, "{rows}");
        });
    }
    // A table full of quotes gives the largest export, too large for a file.
    let quotes = "\"".repeat(256);
    let stored = format!("\"{}\"", "\"".repeat(512));
    let mut content = format!("{}\n", [stored.as_str(); 16].join(",")).repeat(7);
    content += &format!("{}\n", ",".repeat(15)).repeat(249);
    let (host, _) = granted(content.as_bytes(), true);
    with(Heap::Native, || {
        let mut memory = vec![0; 3 * MAX_LENGTH];
        let (draft, rest) = memory.split_at_mut(MAX_LENGTH);
        let (original, staging) = rest.split_at_mut(MAX_LENGTH);
        let buffers = Buffers {
            draft,
            original,
            staging,
        };
        let mut sheets = Document::new(APP, buffers);
        sheets.connect(channel(&host)).unwrap();
        sheets.open(FILE, 1, true);
        assert_eq!(sheets.notice(), None);
        keys(&mut sheets, &[Down; 7]);
        let shift = KeyboardModifiers {
            left_shift: true,
            ..KeyboardModifiers::default()
        };
        for _ in 0..9 {
            keys(&mut sheets, &[Home]);
            for _ in 0..16 {
                for _ in 0..256 {
                    press(&mut sheets, Quote, shift);
                }
                keys(&mut sheets, &[Enter, Right]);
            }
            keys(&mut sheets, &[Down]);
        }
        assert_eq!(sheets.cells().table().cell(15, 15), Some(&*quotes));
        start_save(&mut sheets);
        assert_eq!(sheets.notice(), Some(Notice::TooLarge));
        assert_eq!(sheets.cells().table().cell(15, 15), Some(&*quotes));
        step("quotes");
    });
    // The most cells with a result in the largest window, all of them quotes, so
    // that the results and the largest export are there together.
    println!("quotes as formulas, {LARGEST:?}");
    let (host, _) = granted(format!("{}\n", ",".repeat(15)).repeat(88).as_bytes(), true);
    with(Heap::Native, || {
        let mut memory = vec![0; 3 * MAX_LENGTH];
        let (draft, rest) = memory.split_at_mut(MAX_LENGTH);
        let (original, staging) = rest.split_at_mut(MAX_LENGTH);
        let buffers = Buffers {
            draft,
            original,
            staging,
        };
        let mut sheets = Document::new(APP, buffers);
        sheets.connect(channel(&host)).unwrap();
        sheets.open(FILE, 1, true);
        let shift = KeyboardModifiers {
            left_shift: true,
            ..KeyboardModifiers::default()
        };
        for _ in 1..88 {
            keys(&mut sheets, &[Down, Home]);
            for _ in 0..16 {
                keys(&mut sheets, &[Equal]);
                for _ in 0..46 {
                    press(&mut sheets, Quote, shift);
                }
                keys(&mut sheets, &[Enter, Right]);
            }
        }
        assert_eq!(sheets.cells().refusal(), None);
        drop(View::new(&sheets, LARGEST.0, LARGEST.1, 1));
        step("draw");
        start_save(&mut sheets);
        assert_eq!(sheets.notice(), Some(Notice::TooLarge));
        step("save");
        drop(View::new(&sheets, LARGEST.0, LARGEST.1, 1));
        step("draw again");
    });
}

#[test]
fn a_lack_of_memory_is_said_and_keeps_the_text() {
    use PhysicalKey::*;
    const OLD: &[u8] = b"Item,Sum\n2,=A2*3\n4,=A3*3\n";
    const NEW: &[u8] = b"Item,Sum\n2,=A2*5\n4,=A3*3\n";
    let grid = |sheets: &Sheets| Picture::of(&Frame::new(sheets.cells(), 320, 484, 1), (320, 484));
    // Each part gets one more allocation until it has enough of them.
    let mut refused = [0; 4];
    for allowed in 0.. {
        let (host, mut sheets) = granted(OLD, true);
        with(Heap::Limited(allowed), || sheets.open(FILE, 1, true));
        assert_eq!(host.borrow_mut().stored(), OLD);
        if sheets.is_open() {
            break;
        }
        assert_eq!(sheets.notice(), Some(Notice::TooLarge));
        refused[0] += 1;
    }
    let reference = grid(&opened(OLD).1);
    for allowed in 0.. {
        let (_, mut sheets) = opened(OLD);
        with(Heap::Limited(allowed), || {
            drop(Frame::new(sheets.cells(), 320, 484, 1))
        });
        // The same for every later part of the frame, until something changes.
        let drawn = grid(&sheets);
        assert_eq!(drawn, grid(&sheets));
        if drawn == reference {
            break;
        }
        refused[1] += 1;
        // The line above the grid says why, and the cells show their formulas.
        let line = |picture: &Picture| picture.part(0, 0, 320, pixels::LINE);
        assert!(line(&drawn) != line(&reference));
        let frame = Frame::new(sheets.cells(), 320, 484, 1);
        let formula = pixels::Text {
            text: "=A2*3".into(),
            cut: false,
            side: pixels::Side::Left,
        };
        assert_eq!(pixels::place(&frame, (320, 484), 1, 1, 1), formula);
        // A change of the table calculates again.
        keys(&mut sheets, &[Down, Right, F2, Backspace, Digit4, Enter]);
        keys(&mut sheets, &[F2, Backspace, Digit3, Enter, Home, Up]);
        assert_eq!(grid(&sheets), reference);
    }
    for allowed in 0.. {
        let (_, mut sheets) = opened(OLD);
        with(Heap::Limited(allowed), || {
            keys(&mut sheets, &[Down, Right, F2, Backspace, Digit5, Enter]);
        });
        if sheets.cells().refusal().is_none() {
            assert_eq!(sheets.cells().table().cell(1, 1), Some("=A2*5"));
            break;
        }
        // The draft is still open, or it never opened.
        assert_eq!(sheets.cells().table().cell(1, 1), Some("=A2*3"));
        assert_eq!(
            sheets.cells().refusal(),
            Some(Refusal::Table(TableError::OutOfMemory))
        );
        refused[2] += 1;
    }
    for allowed in 0.. {
        let (host, mut sheets) = opened(OLD);
        keys(&mut sheets, &[Down, Right, F2, Backspace, Digit5]);
        with(Heap::Limited(allowed), || {
            start_save(&mut sheets);
            finish_save(&mut sheets);
        });
        if sheets.notice() == Some(Notice::Saved) {
            assert_eq!(host.borrow_mut().stored(), NEW);
            break;
        }
        assert!(sheets.is_unsaved());
        assert_eq!(host.borrow_mut().stored(), OLD);
        refused[3] += 1;
        // The text is still there when there is memory again.
        start_save(&mut sheets);
        finish_save(&mut sheets);
        assert_eq!(sheets.notice(), Some(Notice::Saved));
        assert_eq!(host.borrow_mut().stored(), NEW);
    }
    println!("refused: {refused:?}");
    assert!(refused.iter().all(|refused| *refused > 0));
}

#[test]
fn a_refused_save_keeps_the_cells_and_the_old_file_and_closing_asks_again() {
    for status in [Status::Quota, Status::Full] {
        for from_question in [false, true] {
            let (host, mut sheets) = opened(TABLE);
            edit(&mut sheets);
            let clean = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
            host.borrow_mut().lose = Lose::Refuse(status);
            if from_question {
                sheets.request_close();
                keys(
                    &mut sheets,
                    &[PhysicalKey::Tab, PhysicalKey::Tab, PhysicalKey::Enter],
                );
            } else {
                start_save(&mut sheets);
            }
            finish_save(&mut sheets);
            assert_eq!(host.borrow().sent(wire::BEGIN), 1);
            let notice = Notice::Failed(Error::Service(status));
            assert_eq!(sheets.notice(), Some(notice));
            for (labels, words_for_it) in [(&ENGLISH, "not saved"), (&DUTCH, "niet opgeslagen")] {
                let text = words(notice, labels);
                assert!(text.to_lowercase().contains(words_for_it), "{text}");
            }
            // Only the title changed on the screen.
            let refused = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
            let bar = (52 * SIZE.0) as usize;
            assert!(refused[..bar] != clean[..bar] && refused[bar..] == clean[bar..]);
            assert!(sheets.is_open() && sheets.is_unsaved() && sheets.ask().is_none());
            assert_eq!(sheets.cells().table().export_kept().unwrap(), EDITED);
            assert_eq!(host.borrow_mut().stored(), TABLE);
            sheets.request_close();
            assert_eq!(sheets.ask(), Some(Ask::Close));
            assert_eq!(
                sheets.actions(),
                [Action::Save, Action::Keep, Action::Discard]
            );
            sheets.choose(Action::Keep);
            // With room again the save works, and the earlier close is forgotten.
            host.borrow_mut().lose = Lose::Nothing;
            start_save(&mut sheets);
            finish_save(&mut sheets);
            assert_eq!(sheets.notice(), Some(Notice::Saved));
            assert!(sheets.is_open());
            assert_eq!(host.borrow_mut().stored(), EDITED);
        }
    }
}

#[test]
fn a_change_of_the_system_theme_changes_only_the_colours() {
    use nieuw_os_table_editor::render::Look;
    use PhysicalKey::*;
    let (_host, mut sheets) = opened(TABLE);
    let looks = [
        ((true, true), Look::CONTRAST),
        ((false, true), Look::LIGHT),
        ((true, false), Look::CONTRAST),
        ((false, false), Look::DARK),
    ];
    let draw = |sheets: &Sheets| body(&View::new(sheets, SIZE.0, SIZE.1, 1));
    // A cell, a draft with its caret in the middle, the menu and a question.
    let states: [&dyn Fn(&mut Sheets); 4] = [
        &|sheets| keys(sheets, &[Down, Right]),
        &|sheets| keys(sheets, &[F2, X, Y, Left]),
        &|sheets| keys(sheets, &[Enter, Menu, Tab]),
        &|sheets| {
            keys(sheets, &[Escape]);
            sheets.request_close();
        },
    ];
    for state in states {
        state(&mut sheets);
        let before = draw(&sheets);
        let kept = |sheets: &Sheets| {
            let cells = sheets.cells();
            let draft = cells.draft().map(str::to_owned);
            (cells.cursor(), draft, cells.draft_caret(), cells.edits())
        };
        let content = kept(&sheets);
        let mut drawn = Vec::new();
        for ((contrast, light), look) in looks {
            let generation = sheets.generation();
            sheets.system_theme(contrast, light);
            assert_eq!(sheets.look(), look);
            assert_ne!(sheets.generation(), generation, "it is not drawn again");
            // The same theme again is no reason to draw.
            let generation = sheets.generation();
            sheets.system_theme(contrast, light);
            assert_eq!(sheets.generation(), generation);
            assert_eq!(kept(&sheets), content);
            drawn.push(draw(&sheets));
        }
        // Contrast, light, contrast, dark.
        assert!(drawn[0] == drawn[2] && drawn[3] == before);
        assert!(drawn[0] != drawn[1] && drawn[1] != before && drawn[0] != before);
    }
}

type Step<'a> = &'a dyn Fn(&mut Sheets);

#[test]
fn an_accent_that_waits_ends_with_a_click_a_question_a_save_and_a_lost_window() {
    use PhysicalKey::*;
    let accent = KeyboardModifiers {
        right_alt: true,
        ..KeyboardModifiers::default()
    };
    let control = KeyboardModifiers {
        left_control: true,
        ..KeyboardModifiers::default()
    };
    let ends: [(&str, Step); 5] = [
        ("nothing", &|_| {}),
        ("click", &|sheets| sheets.click(None, false)),
        ("window", &|sheets| sheets.cancel_input()),
        ("question", &|sheets| {
            sheets.request_close();
            keys(sheets, &[Escape]);
        }),
        // Of an open cell without a change, so that no Enter is needed for it.
        ("save", &|sheets| press(sheets, S, control)),
    ];
    for (name, end) in ends {
        let (_host, mut sheets) = opened(TABLE);
        if name != "save" {
            edit(&mut sheets);
        }
        keys(&mut sheets, &[F2]);
        press(&mut sheets, Quote, accent);
        end(&mut sheets);
        keys(&mut sheets, &[E]);
        let draft = sheets.cells().draft().unwrap();
        let last = draft[..sheets.cells().draft_caret()].chars().last();
        let expected = if name == "nothing" { '\u{e9}' } else { 'e' };
        assert_eq!(last, Some(expected), "{name}");
    }
}

#[test]
fn a_click_beside_an_open_menu_selects_nothing() {
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    click(&mut sheets, cell(1, 0), true);
    for right in [false, true] {
        for other in [cell(0, 1), cell(1, 1)] {
            let view = View::new(&sheets, SIZE.0, SIZE.1, 1);
            assert!(matches!(view.hit(other.0, other.1), Some(Target::Cell(..))));
            click(&mut sheets, other, right);
            assert_eq!(sheets.cells().cursor(), (1, 0));
            assert_eq!(sheets.ask(), Some(Ask::Menu));
        }
    }
}

#[test]
fn a_menu_does_not_stay_open_over_the_next_file() {
    let (_host, mut sheets) = opened(b"a,b\nc,d\n");
    click(&mut sheets, cell(1, 0), true);
    assert_eq!(sheets.ask(), Some(Ask::Menu));
    sheets.open(FILE, 1, true);
    assert!(sheets.is_open());
    assert_eq!(sheets.ask(), None);
}

#[test]
fn a_click_at_the_edge_of_a_cell_is_in_that_cell_at_both_scales() {
    let (_host, sheets) = opened(b"a,b\nc,d\n");
    for scale in [1, 2] {
        let view = View::new(&sheets, SIZE.0 * scale, SIZE.1 * scale, scale);
        let (width, height) = (pixels::column(scale), pixels::ROW * scale);
        let left = pixels::gutter(scale);
        let top = (52 + pixels::LINE + pixels::ROW) * scale;
        let at = |x, y| match view.hit(x, y) {
            Some(Target::Cell(at, _)) => Some(at),
            _ => None,
        };
        for row in 0..2 {
            for column in 0..2 {
                let (x, y) = (left + column * width, top + row * height);
                let cell = Some((row as usize, column as usize));
                for (x, y) in [(x, y), (x + width - 1, y + height - 1)] {
                    assert_eq!(at(x, y), cell, "{x},{y} {scale}x");
                }
            }
        }
        let (right, bottom) = (left + 2 * width, top + 2 * height);
        for (x, y) in [
            (left - 1, top),
            (left, top - 1),
            (right, top),
            (left, bottom),
        ] {
            assert_eq!(at(x, y), None, "{x},{y} {scale}x");
        }
    }
}

#[test]
fn page_keys_keep_the_column_and_skip_the_pinned_header() {
    use PhysicalKey::*;
    let data = "id,cost\n".to_owned() + &"account,7\n".repeat(90);
    for write in [false, true] {
        let (_host, mut sheets) = granted(data.as_bytes(), write);
        sheets.open(FILE, 1, write);
        keys(&mut sheets, &[Right, Down]);
        for (height, scale, percent, width) in [
            (300, 1, 100, 720),
            (960, 2, 100, 1440),
            (600, 1, 200, 720),
            (600, 1, 200, 400),
            (960, 2, 125, 1440),
        ] {
            sheets.system_text(percent);
            let shown = |sheet: &Sheets| {
                let view = View::new(sheet, width, height, scale);
                let mut rows = std::collections::BTreeSet::new();
                for y in 0..height {
                    if let Some(Target::Cell((row, _), _)) = view.hit(96 * scale, y) {
                        rows.insert(row);
                    }
                }
                rows
            };
            sheets.set_window_size(width, height, scale);
            let send = |s: &mut Sheets, key, action, modifiers| {
                s.key(KeyboardEvent {
                    key,
                    action,
                    modifiers,
                });
            };
            let plain = KeyboardModifiers::default();
            send(&mut sheets, PageDown, KeyAction::Press, plain);
            send(&mut sheets, PageDown, KeyAction::Release, plain);
            let after = shown(&sheets);
            assert!(after.contains(&0) && after.len() > 2);
            let page = after.len() - 1;
            assert_eq!(sheets.cells().cursor(), (1 + page, 1));
            assert_eq!(
                after,
                std::iter::once(0).chain(page + 1..=2 * page).collect()
            );
            send(&mut sheets, PageDown, KeyAction::Repeat, plain);
            assert_eq!(sheets.cells().cursor(), (1 + 2 * page, 1));
            send(
                &mut sheets,
                PageDown,
                KeyAction::Press,
                KeyboardModifiers {
                    left_control: true,
                    ..plain
                },
            );
            for _ in 0..2 {
                send(&mut sheets, PageUp, KeyAction::Press, plain);
            }
            assert_eq!(sheets.cells().cursor(), (1, 1));
            keys(&mut sheets, &[F2]);
            send(&mut sheets, PageDown, KeyAction::Press, plain);
            assert_eq!(sheets.cells().cursor(), (1, 1));
            assert_eq!(sheets.cells().draft(), Some("7"));
            keys(&mut sheets, &[Escape]);
            send(&mut sheets, PageDown, KeyAction::Press, plain);
            press(
                &mut sheets,
                Home,
                KeyboardModifiers {
                    left_control: true,
                    ..plain
                },
            );
            assert_eq!(sheets.cells().cursor(), (0, 0));
            assert_eq!(shown(&sheets), (0..=page).collect());
            keys(&mut sheets, &[Right, Down]);
            assert_eq!(sheets.cells().edits(), 0);
        }
    }
}

#[test]
fn formula_gap_requires_a_writable_document_and_an_explicit_current_choice() {
    let csv = b"N,M,Total\n1,2,=A2+B2\n3,4,8\n5,6,=A4+B4\n7,8,=A5+B5\n";
    let at = Some(Target::Cell((2, 2), (0, 0)));
    let (host, mut sheets) = opened(csv);
    sheets.click(at, false);
    let shown = sheets.formula_gap().unwrap();
    for (width, height) in [(320, 262), (960, 600)] {
        let view = View::new(&sheets, width, height, 1);
        assert!(view.gap_visible(), "{width}");
        for target in [Target::UseGap, Target::LeaveGap] {
            assert!((0..height).step_by(5).any(|y| (0..width)
                .step_by(5)
                .any(|x| view.hit(x, y) == Some(target))));
        }
    }
    let (reader, mut readonly) = granted(csv, false);
    readonly.open(FILE, 1, false);
    readonly.click(at, false);
    assert!(readonly.formula_gap().is_none());
    readonly.answer_gap(&shown, Target::UseGap);
    assert!(!readonly.is_unsaved());
    assert_eq!(reader.borrow().sent(wire::BEGIN), 0);
    sheets.click(Some(Target::Cell((1, 2), (0, 0))), false);
    sheets.answer_gap(&shown, Target::UseGap);
    assert!(!sheets.is_unsaved());
    sheets.click(at, false);
    let current = sheets.formula_gap().unwrap();
    let mut event = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    assert!(!sheets.gap_key(&current, event));
    event.modifiers.left_control = true;
    assert!(sheets.gap_key(&current, event));
    assert!(sheets.is_unsaved());
    assert_eq!(sheets.cells().table().cell(2, 2), Some("=A3+B3"));
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    press(&mut sheets, PhysicalKey::Z, event.modifiers);
    assert_eq!(sheets.cells().table().cell(2, 2), Some("8"));
}

#[test]
fn target_requires_a_presented_change_and_keeps_the_formula() {
    use PhysicalKey::*;
    let csv = b"Units,Rate,Total\n2,3,=A2*B2";
    let (host, mut sheets) = opened(csv);
    sheets.click(Some(Target::Cell((1, 2), (0, 0))), false);
    sheets.choose(Action::Menu);
    assert!(sheets.actions().contains(&Action::Target));
    sheets.choose(Action::Target);
    assert!(!View::new(&sheets, 320, 183, 1).target_visible());
    keys(&mut sheets, &[Period, Period]);
    assert_eq!(sheets.target_refusal(), Some(Refusal::NotANumber));
    assert!(!sheets.actions().contains(&Action::UseTarget));
    keys(&mut sheets, &[Backspace, Backspace, Digit1, Digit2]);
    assert_eq!(sheets.target_refusal(), None);
    assert!(View::new(&sheets, 320, 183, 1).target_visible());
    let first = *sheets.target_proposal().unwrap();
    let tab = KeyboardEvent {
        key: Tab,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    sheets.window_key(tab, false);
    assert_eq!(sheets.focus(), Action::NextTarget);
    sheets.window_key(tab, false);
    assert_eq!(sheets.focus(), Action::Keep);
    sheets.choose(Action::NextTarget);
    assert_ne!(first.cell, sheets.target_proposal().unwrap().cell);
    assert_eq!(sheets.focus(), Action::Keep);
    keys(&mut sheets, &[Escape]);
    assert!(!sheets.is_unsaved());
    sheets.choose(Action::Menu);
    sheets.choose(Action::Target);
    keys(&mut sheets, &[Digit1, Digit2, Tab]);
    assert_eq!(sheets.focus(), Action::UseTarget);
    let enter = KeyboardEvent {
        key: Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    };
    sheets.window_key(enter, false);
    assert!(!sheets.is_unsaved());
    sheets.window_key(enter, true);
    assert!(sheets.is_unsaved());
    assert_eq!(sheets.cells().table().cell(1, 2), Some("=A2*B2"));
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
    press(
        &mut sheets,
        Z,
        KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
    );
    assert_eq!(sheets.cells().table().cell(1, 0), Some("2"));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("3"));
    let (_, mut reader) = granted(csv, false);
    reader.open(FILE, 1, false);
    reader.click(Some(Target::Cell((1, 2), (0, 0))), false);
    reader.choose(Action::Menu);
    reader.choose(Action::Target);
    assert_eq!(reader.ask(), None);
}

#[test]
fn finding_a_row_command_opens_the_menu_without_running_it() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"a,b\nc,d\n");
    keys(&mut sheets, &[Down]);
    let row = if UI.sheets_insert_row() == DUTCH.sheets_insert_row() {
        [R, I, J]
    } else {
        [R, O, W]
    };
    keys(&mut sheets, &[Menu]);
    keys(&mut sheets, &row);
    assert_eq!(sheets.menu_result(), Some(Action::InsertRow));
    keys(&mut sheets, &[Down, Up, Down]);
    assert_eq!(sheets.menu_result(), Some(Action::DeleteRow));
    sheets.choose(Action::DeleteRow);
    assert_eq!(sheets.ask(), Some(Ask::Find));
    keys(&mut sheets, &[Enter]);
    assert_eq!(sheets.ask(), Some(Ask::Menu));
    assert_eq!(sheets.focus(), Action::DeleteRow);
    assert_eq!(sheets.cells().edits(), 0);
    keys(&mut sheets, &[Enter]);
    assert_eq!(sheets.cells().table().rows(), 1);
}

#[test]
fn compact_search_hits_reveal_only_and_never_enable_undo() {
    use PhysicalKey::*;
    for scale in [1, 2] {
        let (_, mut sheets) = opened(b"a,b\nc,d\n");
        keys(&mut sheets, &[Menu]);
        press(
            &mut sheets,
            F,
            KeyboardModifiers {
                left_control: true,
                ..Default::default()
            },
        );
        let size = (320 * scale, 183 * scale);
        let hit = |s: &Sheets, action| {
            let at = place(s, size, scale, Target::Action(action)).unwrap();
            View::new(s, size.0, size.1, scale).hit(at.0, at.1)
        };
        sheets.click(hit(&sheets, Action::NextMatch), false);
        assert_eq!(sheets.menu_result(), Some(Action::InsertColumn));
        sheets.click(hit(&sheets, Action::Menu), false);
        assert_eq!(sheets.focus(), Action::InsertColumn);
        assert_eq!(sheets.cells().edits(), 0);
        keys(&mut sheets, &[Down, Down]);
        press(
            &mut sheets,
            F,
            KeyboardModifiers {
                left_control: true,
                ..Default::default()
            },
        );
        keys(&mut sheets, &[Up, Up]);
        assert_eq!(sheets.menu_result(), Some(Action::Undo));
        sheets.click(hit(&sheets, Action::Menu), false);
        assert_eq!(sheets.focus(), Action::Undo);
        keys(&mut sheets, &[Enter]);
        assert_eq!(sheets.ask(), Some(Ask::Menu));
        assert_eq!(sheets.cells().edits(), 0);
    }
}

#[test]
fn menu_search_keeps_no_query_after_cancellation_or_a_new_grant() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"a,b\nc,d\n");
    keys(&mut sheets, &[Menu, Q, Q, Backspace]);
    assert_eq!(sheets.menu_query(), "q");
    assert_eq!(sheets.actions(), &[Action::Keep]);
    keys(&mut sheets, &[Enter, Menu, R]);
    assert_eq!(sheets.menu_query(), "r");
    sheets.cancel_input();
    assert!(sheets.menu_query().is_empty());
    assert_eq!(sheets.ask(), None);
    keys(&mut sheets, &[Menu, R]);
    sheets.open(FILE, 1, false);
    assert!(sheets.menu_query().is_empty());
    keys(&mut sheets, &[Menu]);
    assert_eq!(sheets.ask(), None);
    assert!(!sheets.is_unsaved());
}

#[test]
fn title_search_respects_space_drafts_and_write_access() {
    use PhysicalKey::*;
    for scale in [1, 2] {
        let (_, mut sheets) = opened(TABLE);
        let size = (320 * scale, 183 * scale);
        let button = place(&sheets, size, scale, Target::Find).unwrap();
        let hit = |s: &Sheets| View::new(s, size.0, size.1, scale).hit(button.0, button.1);
        let menu = place(&sheets, size, scale, Target::Action(Action::Menu)).unwrap();
        assert!(menu.0 > button.0 + 36 * scale);
        sheets.click(hit(&sheets), false);
        assert_eq!(sheets.ask(), Some(Ask::Find));
        assert_eq!(sheets.menu_result(), Some(Action::InsertRow));
        assert_ne!(hit(&sheets), Some(Target::Find));
        keys(&mut sheets, &[Escape]);
        assert_eq!(sheets.ask(), None);
        assert_eq!(hit(&sheets), Some(Target::Find));
        assert!(!sheets.is_unsaved());

        keys(&mut sheets, &[X]);
        assert_ne!(hit(&sheets), Some(Target::Find));
        sheets.click(Some(Target::Find), false);
        assert_eq!(sheets.ask(), None);
        assert_eq!(sheets.cells().draft(), Some("x"));
        keys(&mut sheets, &[Enter]);
        assert_eq!(place(&sheets, size, scale, Target::Find), None);
        assert_eq!(
            place(&sheets, size, scale, Target::Action(Action::Menu)),
            Some(menu)
        );
        assert!(place(&sheets, size, scale, Target::Action(Action::Save)).is_some());
        assert!(place(&sheets, (640 * scale, 240 * scale), scale, Target::Find).is_some());

        let (_, mut read) = granted(TABLE, false);
        read.open(FILE, 1, false);
        assert_eq!(place(&read, size, scale, Target::Find), None);
        read.click(Some(Target::Find), false);
        assert_eq!(read.ask(), None);
    }
}

#[test]
fn command_words_can_be_reversed_without_applying_the_match() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"a,b\nc,d\n");
    keys(&mut sheets, &[Down, Menu]);
    let query = if UI.sheets_insert_row() == DUTCH.sheets_insert_row() {
        [I, N, V, Space, Space, R, I, J, Space]
    } else {
        [R, O, W, Space, Space, I, N, S, Space]
    };
    keys(&mut sheets, &query);
    assert_eq!(sheets.menu_result(), Some(Action::InsertRow));
    assert_eq!(sheets.actions(), &[Action::Menu, Action::Pin, Action::Keep]);
    keys(&mut sheets, &[Down, Up]);
    assert_eq!(sheets.menu_result(), Some(Action::InsertRow));
    keys(&mut sheets, &[X]);
    assert_eq!(sheets.menu_result(), None);
    keys(&mut sheets, &[Backspace, Enter]);
    assert_eq!(sheets.ask(), Some(Ask::Menu));
    assert_eq!(sheets.focus(), Action::InsertRow);
    assert_eq!(sheets.cells().edits(), 0);
    keys(&mut sheets, &[Escape]);
    assert_eq!(sheets.cells().table().rows(), 2);
    assert!(sheets.menu_query().is_empty());
}

#[test]
fn command_words_rank_prefixes_and_keep_short_queries_safe() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"a,b\nc,d\n");
    keys(&mut sheets, &[Down, Menu, R, Space, Space]);
    let first = if UI.sheets_insert_row() == DUTCH.sheets_insert_row() {
        Action::InsertRow
    } else {
        Action::Redo
    };
    assert_eq!(sheets.menu_result(), Some(first));
    assert_eq!(sheets.focus(), Action::Keep);
    keys(&mut sheets, &[Enter]);
    assert_eq!(sheets.ask(), None);
    assert_eq!(sheets.cells().edits(), 0);
    assert!(sheets.menu_query().is_empty());
}

fn find_command(sheets: &mut Sheets, wanted: Action) {
    use PhysicalKey::*;
    keys(sheets, &[Menu]);
    press(
        sheets,
        F,
        KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
    );
    assert_eq!(sheets.ask(), Some(Ask::Find));
    assert!(sheets.menu_query().is_empty());
    let first = sheets.menu_result().unwrap();
    if let Some(&pinned) = sheets.pinned().first() {
        assert_eq!(first, pinned);
    }
    while sheets.menu_result() != Some(wanted) {
        sheets.choose(Action::NextMatch);
        assert_ne!(sheets.menu_result(), Some(first), "missing {wanted:?}");
    }
}

fn toggle_pin(sheets: &mut Sheets, wanted: Action, toggle: Action) {
    find_command(sheets, wanted);
    assert_eq!(
        sheets.actions(),
        &[Action::Menu, Action::NextMatch, toggle, Action::Keep]
    );
    sheets.choose(toggle);
    if sheets.ask().is_some() {
        keys(sheets, &[PhysicalKey::Escape]);
    }
    assert_eq!(sheets.ask(), None);
}

#[test]
fn pinning_and_unpinning_change_no_cells_and_stop_at_three() {
    use Action::{
        DeleteColumn, DeleteRow, InsertColumn, InsertRow, Keep, Menu, NextMatch, Pin, PinsFull,
        Unpin,
    };
    let csv = b"a,b\nc,d\n";
    let (_, mut sheets) = opened(csv);
    keys(&mut sheets, &[PhysicalKey::Down]);
    assert!(sheets.pinned().is_empty());
    for command in [InsertColumn, InsertRow, DeleteRow] {
        toggle_pin(&mut sheets, command, Pin);
        assert!(sheets.pinned().contains(&command));
    }
    let full = sheets.pinned().to_vec();
    assert_eq!(full.len(), 3);
    find_command(&mut sheets, DeleteColumn);
    assert_eq!(sheets.actions(), &[Menu, NextMatch, PinsFull, Keep]);
    assert!(!sheets.is_available(PinsFull));
    for action in [PinsFull, Pin] {
        sheets.choose(action);
        assert_eq!(sheets.pinned(), full.as_slice());
    }
    sheets.choose(Keep);
    toggle_pin(&mut sheets, InsertColumn, Unpin);
    assert_eq!(sheets.pinned().len(), 2);
    assert!(!sheets.pinned().contains(&InsertColumn));
    sheets.click(Some(Target::Pinned(InsertColumn)), false);
    assert_eq!(sheets.ask(), None);
    assert_eq!(sheets.cells().edits(), 0);
    assert!(!sheets.is_unsaved());
    assert_eq!(sheets.cells().table().export_kept().unwrap(), csv);
}

#[test]
fn a_title_pin_uses_the_menu_action_but_never_commits_a_draft() {
    let csv = b"a,b\nc,d\n";
    let (_, mut sheets) = opened(csv);
    let (_, mut menu) = opened(csv);
    toggle_pin(&mut sheets, Action::InsertColumn, Action::Pin);
    let size = (1280, 720);
    let target = Target::Pinned(Action::InsertColumn);
    let (x, y) = place(&sheets, size, 1, target).unwrap();
    let hit = View::new(&sheets, size.0, size.1, 1).hit(x, y);
    assert_eq!(hit, Some(target));
    keys(&mut sheets, &[PhysicalKey::X]);
    sheets.click(hit, false);
    assert_eq!(sheets.cells().draft(), Some("x"));
    assert_eq!(sheets.cells().edits(), 0);
    keys(&mut sheets, &[PhysicalKey::Escape]);
    sheets.click(hit, false);
    keys(&mut menu, &[PhysicalKey::Menu]);
    menu.choose(Action::InsertColumn);
    assert_eq!(sheets.cells().table().columns(), 3);
    assert_eq!(sheets.cells().cursor(), menu.cells().cursor());
    assert_eq!(
        sheets.cells().table().export_kept().unwrap(),
        menu.cells().table().export_kept().unwrap()
    );
}

#[test]
fn a_pin_stays_in_place_after_an_edit_and_ends_with_the_grant() {
    for scale in [1, 2] {
        let (_, mut sheets) = opened(b"a,b\nc,d\n");
        toggle_pin(&mut sheets, Action::InsertColumn, Action::Pin);
        let target = Target::Pinned(Action::InsertColumn);
        let size = (920 * scale, 320 * scale);
        let before = place(&sheets, size, scale, target).unwrap();
        sheets.click(Some(target), false);
        assert!(sheets.is_unsaved());
        assert_eq!(place(&sheets, size, scale, target), Some(before));
        sheets.open(FILE, 2, false);
        assert!(sheets.pinned().is_empty());
    }
}

#[test]
fn only_an_uninterrupted_writable_reopen_of_the_same_revision_keeps_the_cell() {
    enum Case {
        Same,
        Revised,
        Denied,
        Reconnected,
        Ended,
        ReadOnly,
    }
    use Case::*;
    for case in [Same, Revised, Denied, Reconnected, Ended, ReadOnly] {
        let (host, mut sheets) = opened(TABLE);
        keys(&mut sheets, &[PhysicalKey::Down, PhysicalKey::Right]);
        assert_eq!(sheets.cells().cursor(), (1, 1));
        assert!(!sheets.is_unsaved());
        let revision = match case {
            Revised => host.borrow_mut().save(FILE, TABLE),
            Denied => {
                host.borrow_mut().lose = Lose::ReadDenied;
                1
            }
            Reconnected => {
                sheets.connect(channel(&host)).unwrap();
                1
            }
            Ended => {
                toggle_pin(&mut sheets, Action::InsertColumn, Action::Pin);
                assert_eq!(sheets.pinned(), &[Action::InsertColumn]);
                host.borrow_mut().end();
                sheets.right_ended();
                assert!(sheets.pinned().is_empty());
                1
            }
            Same | ReadOnly => 1,
        };
        assert_eq!(revision != 1, matches!(case, Revised));
        let write = !matches!(case, ReadOnly);
        host.borrow_mut().grant(FILE, revision, write);
        let reads = host.borrow().sent(wire::READ);
        sheets.open(FILE, revision, write);
        assert_eq!(host.borrow().sent(wire::READ), reads + 1);
        if matches!(case, Denied) {
            assert!(!sheets.is_open());
            assert_eq!(sheets.notice(), Some(Notice::Reopen));
            assert!(!host.borrow_mut().app_may_read());
            host.borrow_mut().lose = Lose::Nothing;
            host.borrow_mut().grant(FILE, revision, true);
            sheets.open(FILE, revision, true);
        }
        assert!(sheets.is_open());
        let expected = if matches!(case, Same) { (1, 1) } else { (0, 0) };
        assert_eq!(sheets.cells().cursor(), expected);
        assert_eq!(sheets.cells().table().export_kept().unwrap(), TABLE);
        assert_eq!(sheets.cells().edits(), 0);
    }
}

#[test]
fn command_search_never_treats_an_unreleased_shortcut_as_confirmation() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"a,b\nc,d\ne,f\n");
    keys(&mut sheets, &[Down]);
    toggle_pin(&mut sheets, Action::DeleteRow, Action::Pin);
    keys(&mut sheets, &[Menu]);
    let ctrl = KeyboardModifiers {
        left_control: true,
        ..Default::default()
    };
    press(&mut sheets, F, ctrl);
    assert_eq!(sheets.menu_result(), Some(Action::DeleteRow));
    for key in [Enter, KeypadEnter, Space] {
        press(&mut sheets, key, ctrl);
        assert_eq!(sheets.ask(), Some(Ask::Find));
    }
    keys(&mut sheets, &[Enter]);
    assert_eq!(sheets.focus(), Action::DeleteRow);
    for modifier in [
        ctrl,
        KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
        KeyboardModifiers {
            left_shift: true,
            ..Default::default()
        },
        KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    ] {
        for key in [Enter, KeypadEnter, Space] {
            press(&mut sheets, key, modifier);
            assert_eq!(sheets.ask(), Some(Ask::Menu));
            assert_eq!(sheets.cells().edits(), 0);
        }
    }
    keys(&mut sheets, &[Enter]);
    assert_eq!(sheets.cells().table().rows(), 2);
}

/// A key that gives `text` on another layout.
fn typed(sheets: &mut Sheets, key: PhysicalKey, modifiers: KeyboardModifiers, text: &str) {
    let event = KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers,
    };
    sheets.window_text(event, text, true);
}

#[test]
fn menu_search_and_the_wanted_result_take_the_text_of_the_layout() {
    use PhysicalKey::*;
    let plain = KeyboardModifiers::default();
    let shift = KeyboardModifiers {
        left_shift: true,
        ..plain
    };
    let alt_gr = KeyboardModifiers {
        right_alt: true,
        ..plain
    };
    let (_, mut sheets) = opened(b"price,count,total\n2,3,=A2*B2\n");
    keys(&mut sheets, &[Menu]);
    let shortcut = KeyboardModifiers {
        right_super: true,
        ..plain
    };
    typed(&mut sheets, D, shortcut, "d");
    assert!(sheets.menu_query().is_empty());
    typed(&mut sheets, Semicolon, plain, "ö");
    typed(&mut sheets, Q, alt_gr, "@");
    typed(&mut sheets, LeftBracket, plain, "");
    assert_eq!(sheets.menu_query(), "ö@");
    keys(&mut sheets, &[Backspace, Backspace]);
    // The limit counts letters, and refuses a letter as a whole.
    for _ in 0..30 {
        typed(&mut sheets, E, alt_gr, "€");
    }
    assert_eq!(sheets.menu_query(), "€".repeat(24));
    assert_eq!(sheets.menu_result(), None);
    keys(&mut sheets, &[Escape, Right, Right, Down, Menu]);
    sheets.choose(Action::Target);
    assert_eq!(sheets.ask(), Some(Ask::Target));
    typed(&mut sheets, Digit3, shortcut, "3");
    // AZERTY: a digit needs Shift, and the same key without it is a letter.
    typed(&mut sheets, Digit1, shift, "1");
    typed(&mut sheets, Digit2, plain, "é");
    typed(&mut sheets, Digit2, shift, "2");
    assert_eq!(sheets.target_text(), "12");
}

#[test]
fn one_multibyte_letter_does_not_confirm_a_command() {
    use PhysicalKey::*;
    if std::env::var_os("OWN_PROCESS").is_none() {
        assert!(std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "one_multibyte_letter_does_not_confirm_a_command"])
            .env("OWN_PROCESS", "1")
            .status()
            .unwrap()
            .success());
        return;
    }
    let mut checked = false;
    probe::in_every_language(|tag| {
        let first = UI.sheets_insert_row().chars().next().unwrap();
        if first.is_ascii() {
            return;
        }
        let (_, mut sheets) = opened(b"a,b\nc,d\n");
        keys(&mut sheets, &[Down, Menu]);
        typed(
            &mut sheets,
            A,
            KeyboardModifiers::default(),
            &first.to_string(),
        );
        assert!(sheets.menu_result().is_some(), "{tag}");
        assert_eq!(sheets.focus(), Action::Keep, "{tag}");
        keys(&mut sheets, &[Enter]);
        assert_eq!(sheets.ask(), None, "{tag}");
        assert_eq!(sheets.cells().edits(), 0);
        checked = true;
    });
    assert!(checked);
}
