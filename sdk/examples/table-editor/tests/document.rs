//! The real volume service behind the right of one document app, on a disk in
//! memory. No native run and no proof about a real disk.
use capability_core::Message;
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::{Buffers, Error, VolumeSession};
use nieuw_os_graphics::text::{
    labels::{DUTCH, ENGLISH},
    Font, Size, Weight,
};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};
use nieuw_os_table_editor::{
    document::{Action, Ask, Document, Notice},
    document_view::{choice, words, View},
    editor::Editor,
    render::Frame,
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{
    client::{Client, Transport as CoreTransport},
    service::{Binding, Service},
    table::{self, Table},
    upload, wire, Disk, Status, MAX_LENGTH, SECTOR, VOLUME_SECTORS,
};

const EPOCH: u64 = 17;
const SERVICE: u64 = 2;
const APP: usize = 0;
const FILE: u64 = 1;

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
    ReadReply,
    CommitRequest,
    CommitReply,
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
    fn sent(&self, operation: u16) -> usize {
        self.sent.iter().filter(|sent| **sent == operation).count()
    }
}

struct Port(Rc<RefCell<Host>>);
impl Transport for Port {
    fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
        let message = Message::decode(message.as_bytes()).unwrap();
        let body: [u8; wire::SIZE] = message.data[..wire::SIZE].try_into().unwrap();
        let host = &mut *self.0.borrow_mut();
        let commit = wire::header(&body).operation == wire::COMMIT;
        let read = wire::header(&body).operation == wire::READ;
        host.sent.push(wire::header(&body).operation);
        if commit && host.lose == Lose::CommitRequest {
            host.held = Some(body);
            return Ok(());
        }
        let app = Binding::Object(APP);
        let reply = host
            .service
            .handle_for_bound(0, 1, app, &body, &mut host.disk);
        if !(commit && host.lose == Lose::CommitReply || read && host.lose == Lose::ReadReply) {
            host.replies.push_back(reply);
        }
        Ok(())
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
        let Some(reply) = self.0.borrow_mut().replies.pop_front() else {
            return Err(RuntimeError::Kernel(capability_core::Error::Again.code()));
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

type Sheets = Document<'static, Port>;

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
fn granted(content: &[u8], write: bool) -> (Rc<RefCell<Host>>, Sheets) {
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

fn opened(content: &[u8]) -> (Rc<RefCell<Host>>, Sheets) {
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
    let long = [b'x'; 33];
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
        assert_eq!(sheets.actions(), [Action::Keep, Action::ReadNew]);
        assert_eq!(sheets.focus(), Action::Keep);
        keys(&mut sheets, &[PhysicalKey::Enter]);
        assert_eq!(sheets.ask(), None);
        assert_eq!(sheets.notice(), Some(Notice::Conflict));
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(host.borrow_mut().stored(), FROM_FILES);
    }
    start_save(&mut sheets);
    keys(&mut sheets, &[PhysicalKey::Tab, PhysicalKey::Enter]);
    assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
    assert_eq!(sheets.notice(), None);
    edit(&mut sheets);
    start_save(&mut sheets);
    finish_save(&mut sheets);
    assert_eq!(host.borrow_mut().stored(), b"Item,Qty\nPens,7\n");
}

#[test]
fn typing_on_in_a_question_loses_no_cell() {
    use PhysicalKey::*;
    for arrow in [Down, Up] {
        let (host, mut sheets) = opened(TABLE);
        edit(&mut sheets);
        host.borrow_mut().save(FILE, FROM_FILES);
        start_save(&mut sheets);
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
        keys(&mut sheets, &[arrow, Enter]);
        assert_eq!(sheets.ask(), None);
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        sheets.request_close();
        assert_eq!(sheets.ask(), Some(Ask::Close));
        keys(&mut sheets, &[arrow, Enter]);
        assert!(sheets.is_open());
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    }
}

#[test]
fn a_new_version_that_does_not_open_leaves_the_cells_and_the_conflict() {
    let long = [b'x'; 33];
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
        assert_eq!(sheets.ask(), Some(Ask::Conflict));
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
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn a_cell_that_does_not_fit_stops_the_save_and_stays_open() {
    use PhysicalKey::*;
    // Exactly the 32 KiB of text that a table can hold.
    let wide = "x".repeat(32);
    let mut content = format!("a{}\n", format!(",{wide}").repeat(15));
    content += &format!("{wide}{}\n", format!(",{wide}").repeat(15)).repeat(63);
    content += &format!("{}{}\n", "x".repeat(31), ",".repeat(15));
    let (host, mut sheets) = opened(content.as_bytes());
    keys(&mut sheets, &[B, Enter, Home, Up, A, B]);
    start_save(&mut sheets);
    assert_eq!(sheets.cells().draft(), Some("ab"));
    assert!(sheets.is_unsaved() && !sheets.is_saving());
    assert_eq!(host.borrow().sent(wire::BEGIN), 0);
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
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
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
    assert_eq!(sheets.ask(), Some(Ask::Conflict));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert!(!sheets.can_save());
    assert_eq!(host.borrow_mut().stored(), FROM_FILES);
}

#[test]
fn another_file_does_not_replace_unsaved_cells() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    host.borrow_mut().save(2, FROM_FILES);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    assert_eq!(sheets.notice(), Some(Notice::Reopen));
    assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
    assert_eq!(host.borrow().sent(wire::END_GRANT), 1);
    // Without unsaved cells it does.
    sheets.request_close();
    sheets.choose(Action::Discard);
    host.borrow_mut().grant(2, 1, true);
    sheets.open(2, 1, true);
    assert_eq!(sheets.cells().table().cell(1, 0), Some("Pens"));
}

#[test]
fn a_file_opened_during_a_save_leaves_the_old_file_and_the_cells() {
    let old = large();
    for other in [2, FILE] {
        let (host, mut sheets) = opened(&old);
        edit(&mut sheets);
        start_save(&mut sheets);
        sheets.step();
        if other != FILE {
            host.borrow_mut().save(other, FROM_FILES);
        }
        host.borrow_mut().grant(other, 1, true);
        sheets.open(other, 1, true);
        assert!(!sheets.is_saving() && sheets.is_unsaved());
        assert_eq!(sheets.cells().table().cell(1, 1), Some("7"));
        assert_eq!(host.borrow_mut().stored(), old);
        assert_eq!(sheets.can_save(), other == FILE);
        assert_eq!(host.borrow().sent(wire::END_GRANT), (other != FILE).into());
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
fn the_sample_is_drawn_unchanged_and_a_file_never_has_its_title() {
    let sample = Sheets::sample(buffers()).unwrap();
    let editor = Editor::sample().unwrap();
    let frame = Frame::new(&editor, SIZE.0, SIZE.1, 1);
    let view = View::new(&sample, SIZE.0, SIZE.1, 1);
    let drawn = body(&view);
    let expected = |x: u32, y: u32| frame.pixel(x, y);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            assert_eq!(drawn[(y * SIZE.0 + x) as usize], expected(x, y));
        }
    }
    let (_host, sheets) = opened(TABLE);
    let drawn = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
    let cells = Frame::new(sheets.cells(), SIZE.0, SIZE.1 - 40, 1);
    for y in 52..SIZE.1 {
        for x in 0..SIZE.0 {
            assert_eq!(drawn[(y * SIZE.0 + x) as usize], cells.pixel(x, y - 40));
        }
    }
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
            found.extend(view.hit(SIZE.0 * scale - 48 * scale, y));
        }
        found.dedup();
        found
    };
    assert_eq!(choices(&sheets, 1), []);
    let clean = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
    edit(&mut sheets);
    assert_ne!(body(&View::new(&sheets, SIZE.0, SIZE.1, 1)), clean);
    for scale in [1, 2] {
        assert_eq!(choices(&sheets, scale), [Action::Save]);
    }
    sheets.request_close();
    for scale in [1, 2] {
        assert_eq!(choices(&sheets, scale), sheets.actions());
    }
    let keep = body(&View::new(&sheets, SIZE.0, SIZE.1, 1));
    keys(&mut sheets, &[PhysicalKey::Tab]);
    assert_ne!(body(&View::new(&sheets, SIZE.0, SIZE.1, 1)), keep);
}
