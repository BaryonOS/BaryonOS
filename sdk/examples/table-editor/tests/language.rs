//! The language holds for the whole program, so this is the only test of its file.
use nieuw_os_catalog_client::Transport;
use nieuw_os_document_session::volume::Buffers;
use nieuw_os_graphics::text::labels::{set_language, UI};
use nieuw_os_sdk_runtime::{Error, Handle, Outgoing, ReceiveEndpoint, Received, SendEndpoint};
use nieuw_os_table_editor::{document::Document, document_view::View};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

/// The sample needs no service.
struct Nobody;
impl Transport for Nobody {
    fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), Error> {
        unreachable!()
    }
    fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, Error> {
        unreachable!()
    }
    fn yield_now(&mut self) -> Result<(), Error> {
        unreachable!()
    }
    fn close(&mut self, _: Handle) -> Result<(), Error> {
        unreachable!()
    }
}

fn sample() -> Document<'static, Nobody> {
    let buffer = || vec![0u8; volume_core::MAX_LENGTH].leak();
    Document::sample(Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    })
    .unwrap()
}
fn press(sheets: &mut Document<'_, Nobody>, key: PhysicalKey) {
    sheets.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    });
}

#[test]
fn another_language_changes_the_words_and_keeps_the_work() {
    set_language(Some("en"));
    let mut sheets = sample();
    for key in [
        PhysicalKey::Down,
        PhysicalKey::F2,
        PhysicalKey::X,
        PhysicalKey::Enter,
        PhysicalKey::Menu,
    ] {
        press(&mut sheets, key);
    }
    let draw = |sheets: &Document<'_, Nobody>| {
        let mut pixels = vec![0; 640 * 484];
        View::new(sheets, 640, 484, 1).tile(0, 0, 640, 484, &mut pixels);
        pixels
    };
    let kept = |sheets: &Document<'_, Nobody>| {
        let cells = sheets.cells();
        let draft = cells.draft().map(str::to_owned);
        (cells.cursor(), draft, cells.draft_caret(), cells.edits())
    };
    let (work, english) = (kept(&sheets), draw(&sheets));
    assert_eq!(work.3, 1);
    for (tag, redrawn) in [("en", false), ("nl", true), ("nl", false), ("en", true)] {
        let generation = sheets.generation();
        sheets.system_language(Some(tag));
        assert_eq!(UI.language_tag(), tag);
        assert_eq!(sheets.generation() != generation, redrawn);
        assert_eq!(kept(&sheets), work);
        assert_eq!(draw(&sheets) == english, tag == "en");
    }

    // The word for a formula that fails is part of the kept results.
    let mut sheets = sample();
    for key in [
        PhysicalKey::Down,
        PhysicalKey::Right,
        PhysicalKey::Equal,
        PhysicalKey::Digit1,
        PhysicalKey::Slash,
        PhysicalKey::Digit0,
        PhysicalKey::Enter,
    ] {
        press(&mut sheets, key);
    }
    let cells = |sheets: &Document<'_, Nobody>| {
        let mut pixels = vec![0; 640 * 100];
        View::new(sheets, 640, 484, 1).tile(0, 120, 640, 100, &mut pixels);
        pixels
    };
    assert_eq!(sheets.cells().table().cell(1, 1), Some("=1/0"));
    let english = cells(&sheets);
    for tag in ["nl", "en"] {
        sheets.system_language(Some(tag));
        assert_eq!(cells(&sheets) == english, tag == "en");
    }

    // The reasons of a formula that fails.
    use nieuw_os_spreadsheet::CellError::*;
    let reasons = [
        Cycle,
        UnknownName,
        InvalidReference,
        Gone,
        AmbiguousComma,
        Text,
        NoNumbers,
        TooMuchWork,
        Arithmetic(nieuw_os_spreadsheet::decimal::Kind::DivideByZero),
    ];
    let words = || reasons.map(|reason| reason.to_string());
    let english = words();
    set_language(Some("nl"));
    for (dutch, english) in words().iter().zip(&english) {
        assert_ne!(dutch, english);
    }
}
