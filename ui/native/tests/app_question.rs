//! A question of the system: which document may Sheets have (ADR-APP-QUESTIONS-20261224)?
#[allow(dead_code)]
mod common;

use common::*;
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    controller::{Controller, Focus, InputEnvelope, Screen, Status},
    render::{Frame, SemanticNode},
};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
use volume_core::{
    question::{Kind, Message, BACK, CHANGED, GIVEN, OTHER, REFUSED, THIS},
    wire, Status as VolumeStatus,
};

/// Documents 1 (the older one) and 2 are tables, 0 and 3 are not.
fn scenario(
    mode: EditMode,
    test: impl FnOnce(&Rc<RefCell<Host>>, &mut Controller<'_, Port>) + Send + 'static,
) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let host = Host::new();
            {
                let mut host = host.borrow_mut();
                host.seed(0, b"tekst");
                host.seed_named(1, b"oud.csv", b"a;b\n");
                host.seed_named(2, b"Nieuw.CSV", b"c;d\n");
                host.seed_named(3, b"brief", b"nieuwste");
            }
            let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
            let buffers = Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            };
            let mut ui = controller(&host, mode, buffers);
            ui.offer_sheets();
            ui.refresh().unwrap();
            test(&host, &mut ui);
        })
        .unwrap()
        .join()
        .unwrap();
}
fn grants(host: &Rc<RefCell<Host>>, operation: u16) -> Vec<(u64, u64, u64, u32)> {
    let host = host.borrow();
    let grants = host.requests.iter().filter(|h| h.operation == operation);
    grants
        .map(|h| (h.object, h.revision, h.aux, h.count))
        .collect()
}
fn give(value: u8, object: u64, revision: u64, save: bool) -> Message {
    Message {
        value,
        save,
        object,
        revision,
        ..Message::new(Kind::Give, 7)
    }
}
fn ask(ui: &mut Controller<'_, Port>, m: Message) -> Option<Message> {
    let sent = Message::decode(&m.encode()).expect("init sends this");
    ui.question(sent);
    let answer = ui.take_answer();
    // Init must be able to read every answer.
    answer.inspect(|m| assert_eq!(Message::decode(&m.encode()), Some(*m)))
}
fn names(ui: &Controller<'_, Port>) -> Vec<String> {
    let rows = ui.view().objects.iter();
    rows.map(|row| String::from_utf8_lossy(&row.name[..row.name_length]).into_owned())
        .collect()
}
/// The list is open and was on the screen at time 1000.
fn choosing(ui: &mut Controller<'_, Port>, save: bool) {
    assert_eq!(ask(ui, give(OTHER, 0, 0, save)), None);
    assert!(ui.is_choosing());
    ui.question_shown(1000);
}
struct Keys(u64);
impl Keys {
    fn press(&mut self, ui: &mut Controller<'_, Port>, now: u64, key: PhysicalKey) {
        self.key(ui, now, key, KeyAction::Press);
        self.key(ui, now, key, KeyAction::Release);
    }
    fn key(
        &mut self,
        ui: &mut Controller<'_, Port>,
        now: u64,
        key: PhysicalKey,
        action: KeyAction,
    ) {
        self.modified(ui, now, key, action, KeyboardModifiers::default());
    }
    fn modified(
        &mut self,
        ui: &mut Controller<'_, Port>,
        now: u64,
        key: PhysicalKey,
        action: KeyAction,
        modifiers: KeyboardModifiers,
    ) {
        self.0 += 1;
        ui.question_time(now);
        let _ = ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: self.0,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key,
                action,
                modifiers,
            }),
        });
    }
    /// To the first row, without choosing it.
    fn walk_to_row(&mut self, ui: &mut Controller<'_, Port>, now: u64) {
        for _ in 0..30 {
            if matches!(ui.view().focus, Focus::Object(_)) {
                return;
            }
            self.press(ui, now, PhysicalKey::Tab);
        }
        panic!("no row: {:?}", ui.view().focus);
    }
}

#[test]
fn files_names_the_newest_table_and_opens_nothing() {
    scenario(EditMode::ReadWrite, |host, ui| {
        let before = (ui.view().screen, ui.view().focus, names(ui));
        let m = ask(ui, Message::new(Kind::Propose, 7)).unwrap();
        assert_eq!((m.kind, m.number), (Kind::Proposed, 7));
        assert_eq!((m.object, m.revision, m.name()), (2, 1, &b"Nieuw.CSV"[..]));
        assert_eq!((ui.view().screen, ui.view().focus, names(ui)), before);
        assert!(grants(host, wire::GRANT).is_empty());
        // Another app than Sheets, and a list that cannot be read: no proposal.
        let other = Message {
            app: 1,
            ..Message::new(Kind::Propose, 8)
        };
        assert_eq!(ask(ui, other).unwrap().revision, 0);
        host.borrow_mut().deny_list = true;
        let none = ask(ui, Message::new(Kind::Propose, 9)).unwrap();
        assert_eq!((none.revision, none.name()), (0, &b""[..]));
    });
}

#[test]
fn the_right_is_exactly_what_the_person_saw() {
    for save in [false, true] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            let m = ask(ui, give(THIS, 2, 1, save)).unwrap();
            assert_eq!((m.value, m.object, m.revision), (GIVEN, 2, 1));
            assert_eq!((m.save, m.number), (save, 7));
            assert_eq!(grants(host, wire::GRANT), [(2, 1, 0, u32::from(save))]);
            ui.answered(m, true);
            assert!(grants(host, wire::END_GRANT).is_empty());
            // A new storage service: the app gets the same right again.
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            assert_eq!(grants(&next, wire::GRANT), [(2, 1, 0, u32::from(save))]);
        });
    }
}

#[test]
fn a_right_that_init_did_not_hear_of_ends() {
    scenario(EditMode::ReadWrite, |host, ui| {
        let m = ask(ui, give(THIS, 2, 1, true)).unwrap();
        ui.answered(m, false);
        let ended = grants(host, wire::END_GRANT);
        assert_eq!(ended.len(), 1);
        // END_GRANT names the document plus one in `count`.
        assert_eq!((ended[0].3, ended[0].1), (3, 1));
    });
}

#[test]
fn a_right_that_init_ended_does_not_come_back() {
    for (stopped, again) in [(7, 0), (6, 1), (0, 1)] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            let m = ask(ui, give(THIS, 2, 1, true)).unwrap();
            ui.answered(m, true);
            ui.question_stopped(stopped);
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            assert_eq!(grants(&next, wire::GRANT).len(), again, "{stopped}");
        });
    }
}

#[test]
fn a_changed_gone_or_refused_document_gives_no_right() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(2, b"Nieuw.CSV", b"later\n");
        assert_eq!(ask(ui, give(THIS, 2, 1, true)).unwrap().value, CHANGED);
        for (status, value) in [
            (VolumeStatus::Busy, REFUSED),
            (VolumeStatus::Access, REFUSED),
        ] {
            host.borrow_mut().refuse.extend([(wire::GRANT, 0, status)]);
            assert_eq!(ask(ui, give(THIS, 1, 1, true)).unwrap().value, value);
            host.borrow_mut().refuse.clear();
        }
    });
    // Unsaved text in the same document.
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.open(2).unwrap();
        ui.insert("x").unwrap();
        assert_eq!(ask(ui, give(THIS, 2, 1, true)).unwrap().value, REFUSED);
        // The list would put the text away.
        assert_eq!(ask(ui, give(OTHER, 0, 0, true)).unwrap().value, REFUSED);
        assert_eq!(ui.view().screen, Screen::Editor);
        assert!(ui.view().contents.unwrap().contains('x'));
        assert!(grants(host, wire::GRANT).is_empty());
    });
    // A disk that Files may not write.
    scenario(EditMode::ReadOnly, |host, ui| {
        assert_eq!(ask(ui, give(THIS, 2, 1, true)).unwrap().value, REFUSED);
        assert!(grants(host, wire::GRANT).is_empty());
    });
}

#[test]
fn files_keeps_no_copy_of_a_table_that_sheets_may_change() {
    scenario(EditMode::ReadWrite, |_, ui| {
        for (open, stays) in [(1, true), (2, false)] {
            ui.open(open).unwrap();
            let m = ask(ui, give(THIS, 2, 1, true)).unwrap();
            ui.answered(m, true);
            assert_eq!(ui.view().contents.is_some(), stays);
        }
        assert_eq!(ui.view().screen, Screen::Material);
    });
}

#[test]
fn the_list_has_only_tables_and_nothing_chosen() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.open(0).unwrap();
        choosing(ui, true);
        assert_eq!(ui.view().screen, Screen::Material);
        let mut rows = names(ui);
        rows.sort();
        assert_eq!(rows, ["Nieuw.CSV", "oud.csv"]);
        assert!(!matches!(ui.view().focus, Focus::Object(_)));
        ui.set_search_query("oud").unwrap();
        assert_eq!(names(ui), ["oud.csv"]);
        ui.set_search_query("brief").unwrap();
        assert!(names(ui).is_empty());
        // Init ends it: everything is there again, without an answer.
        ui.set_search_query("").unwrap();
        assert_eq!(ask(ui, Message::new(Kind::Stop, 7)), None);
        assert!(!ui.is_choosing());
        assert_eq!(names(ui).len(), 4);
        assert!(grants(host, wire::GRANT).is_empty());
    });
}

#[test]
fn the_only_action_beside_the_list_gives_the_document() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let buttons = |ui: &Controller<'_, Port>| {
            let mut nodes = [SemanticNode::EMPTY; 128];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            [UI.doc_give(), UI.open_action(), UI.fs_view_versions()]
                .map(|label| nodes[..count].iter().any(|node| node.label == label))
        };
        choosing(ui, true);
        let mut keys = Keys(0);
        keys.walk_to_row(ui, 1000);
        assert_eq!(buttons(ui), [true, false, false]);
        keys.press(ui, 1001, PhysicalKey::Escape);
        ui.take_answer();
        keys.walk_to_row(ui, 1002);
        assert_eq!(buttons(ui), [false, true, true]);
    });
}
#[test]
fn a_choice_gives_only_after_a_quiet_second() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, false);
        let mut keys = Keys(100);
        let enter = PhysicalKey::Enter;
        keys.walk_to_row(ui, 1001);
        let row = match ui.view().focus {
            Focus::Object(at) => ui.view().objects[at],
            other => panic!("{other:?}"),
        };
        // Choosing gives nothing, also after a long time.
        keys.press(ui, 1100 + MONOTONIC_HZ, enter);
        assert_eq!(ui.take_answer(), None);
        // Too soon after that press, and after a held key.
        let now = 1100 + 2 * MONOTONIC_HZ - 1;
        keys.press(ui, now, enter);
        assert_eq!(ui.take_answer(), None);
        for step in 1..40 {
            keys.key(ui, now + step * 5, enter, KeyAction::Repeat);
        }
        // Also when it repeats slowly.
        let now = now + 200 + MONOTONIC_HZ;
        keys.key(ui, now, enter, KeyAction::Repeat);
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty() && ui.view().contents.is_none());
        keys.press(ui, now + MONOTONIC_HZ, enter);
        let m = ui.take_answer().unwrap();
        assert_eq!((m.kind, m.value, m.number), (Kind::Given, GIVEN, 7));
        assert_eq!(
            (m.object, m.revision, m.save),
            (row.object, row.revision, false)
        );
        assert_eq!(
            grants(host, wire::GRANT),
            [(row.object, row.revision, 0, 0)]
        );
        assert!(!ui.is_choosing());
        assert_eq!(names(ui).len(), 4);
    });
}

#[test]
fn nothing_counts_before_the_list_was_on_the_screen() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ask(ui, give(OTHER, 0, 0, true));
        let mut keys = Keys(100);
        keys.walk_to_row(ui, 1000);
        for turn in 1..6 {
            keys.press(ui, 1000 * (turn + 1), PhysicalKey::Enter);
        }
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty());
    });
}

#[test]
fn the_history_shortcut_does_not_give_a_chosen_table() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, true);
        let mut keys = Keys(100);
        keys.walk_to_row(ui, 1100);
        keys.press(ui, 2000, PhysicalKey::Enter);
        let row = ui.view().focus;
        let alt = KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        };
        keys.modified(ui, 3000, PhysicalKey::LeftAlt, KeyAction::Press, alt);
        keys.modified(
            ui,
            3000 + MONOTONIC_HZ,
            PhysicalKey::H,
            KeyAction::Press,
            alt,
        );
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty());
        assert!(ui.is_choosing());
        assert_eq!(ui.view().focus, row);
    });
}

#[test]
fn a_search_ends_the_choice_of_a_row() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, true);
        let mut keys = Keys(100);
        keys.walk_to_row(ui, 1000);
        keys.press(ui, 2000, PhysicalKey::Enter);
        ui.set_search_query("csv").unwrap();
        assert_eq!(ui.view().focus, Focus::Search);
        keys.press(ui, 3000, PhysicalKey::Enter);
        assert_eq!(ui.view().focus, Focus::Object(0));
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty());
        keys.press(ui, 4000, PhysicalKey::Enter);
        assert_eq!(ui.take_answer().unwrap().value, GIVEN);
    });
}

#[test]
fn another_row_is_a_new_choice() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, true);
        let mut keys = Keys(100);
        keys.walk_to_row(ui, 1000);
        let first = ui.view().focus;
        keys.press(ui, 2000, PhysicalKey::Enter);
        keys.press(ui, 2001, PhysicalKey::Down);
        let Focus::Object(at) = ui.view().focus else {
            panic!("no row");
        };
        assert_ne!(ui.view().focus, first);
        let object = ui.view().objects[at].object;
        keys.press(ui, 2001 + MONOTONIC_HZ, PhysicalKey::Enter);
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty());
        keys.press(ui, 2001 + 2 * MONOTONIC_HZ, PhysicalKey::Enter);
        assert_eq!(ui.take_answer().unwrap().object, object);
    });
}

#[test]
fn a_deletion_that_waits_keeps_the_list() {
    scenario(EditMode::ReadWrite, |_, ui| {
        Keys(100).walk_to_row(ui, 1000);
        ui.defer_library_changes(true);
        Keys(200).press(ui, 1000, PhysicalKey::Delete);
        ui.defer_library_changes(false);
        assert!(ui.library_change_pending());
        assert_eq!(ask(ui, give(OTHER, 0, 0, true)).unwrap().value, REFUSED);
        assert!(!ui.is_choosing());
        ui.finish_library_change().unwrap();
        assert_eq!(names(ui).len(), 3);
        choosing(ui, true);
    });
}

#[test]
fn an_answer_of_a_stopped_question_is_not_sent() {
    scenario(EditMode::ReadWrite, |_, ui| {
        ui.question(Message::new(Kind::Propose, 7));
        ui.question(Message::new(Kind::Stop, 7));
        assert_eq!(ui.take_answer(), None);
    });
}

#[test]
fn escape_and_another_page_go_back_to_the_question() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, true);
        let mut keys = Keys(100);
        keys.walk_to_row(ui, 1000);
        keys.press(ui, 1001, PhysicalKey::Escape);
        let back = ui.take_answer().unwrap();
        assert_eq!((back.value, back.number, back.revision), (BACK, 7, 0));
        assert_eq!(names(ui).len(), 4);
        choosing(ui, true);
        ui.create().unwrap();
        assert_eq!(ui.take_answer().unwrap().value, BACK);
        assert!(!ui.is_choosing());
        assert_eq!(ui.take_answer(), None);
        assert!(grants(host, wire::GRANT).is_empty());
        assert_ne!(ui.view().status, Status::OpenedInSheets);
    });
}

#[test]
fn a_full_init_queue_never_replays_a_right_or_strands_the_choice() {
    scenario(EditMode::ReadWrite, |host, ui| {
        choosing(ui, true);
        Keys(0).press(ui, 1000, PhysicalKey::Escape);
        let back = ui.take_answer().unwrap();
        assert_eq!(back.value, BACK);
        ui.answered(back, false);
        assert_eq!(ui.take_answer(), Some(back));
        ui.answered(back, true);
        assert_eq!(ui.take_answer(), None);

        let grant = ask(ui, give(THIS, 2, 1, true)).unwrap();
        assert_eq!(grant.value, GIVEN);
        ui.answered(grant, false);
        let refusal = ui.take_answer().unwrap();
        assert_eq!(
            refusal,
            Message {
                value: REFUSED,
                app: grant.app,
                ..Message::new(Kind::Given, grant.number)
            }
        );
        assert_eq!(Message::decode(&refusal.encode()), Some(refusal));
        ui.answered(refusal, false);
        assert_eq!(ui.take_answer(), Some(refusal));
        ui.answered(refusal, false);
        assert_eq!(ask(ui, Message::new(Kind::Stop, grant.number)), None);
        assert_eq!(grants(host, wire::GRANT).len(), 1);
        assert_eq!(grants(host, wire::END_GRANT).len(), 1);
    });
}
