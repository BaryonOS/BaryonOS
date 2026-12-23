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

#[test]
fn another_language_changes_the_words_and_keeps_the_work() {
    set_language(Some("en"));
    let buffer = || vec![0u8; volume_core::MAX_LENGTH].leak();
    let buffers = Buffers {
        draft: buffer(),
        original: buffer(),
        staging: buffer(),
    };
    let mut sheets = Document::<Nobody>::sample(buffers).unwrap();
    for key in [
        PhysicalKey::Down,
        PhysicalKey::F2,
        PhysicalKey::X,
        PhysicalKey::Enter,
        PhysicalKey::Menu,
    ] {
        sheets.key(KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers: KeyboardModifiers::default(),
        });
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
        assert_eq!(UI.language_tag, tag);
        assert_eq!(sheets.generation() != generation, redrawn);
        assert_eq!(kept(&sheets), work);
        assert_eq!(draw(&sheets) == english, tag == "en");
    }
}
