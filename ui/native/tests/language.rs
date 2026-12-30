//! Changing the language while Files has an open document. The language belongs
//! to the whole process, so this file holds one test. Private-RAM host evidence.
#[allow(dead_code)]
mod common;

use common::{controller, Host, Port};
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::text::labels::{next_language, UI};
use nieuw_os_materiaal::{
    controller::{Controller, Screen},
    render::{Frame, SemanticId},
    TILE_PIXELS,
};

fn pixels(ui: &Controller<'_, Port>) -> Vec<u32> {
    let mut image = Vec::new();
    let mut tile = [0; TILE_PIXELS];
    let frame = Frame::new(ui.view());
    for at in frame.tiles() {
        let r = frame.render_tile(at.x, at.y, &mut tile).unwrap();
        image.extend_from_slice(&tile[..(r.width * r.height) as usize]);
    }
    image
}

/// Everything someone could lose, which no language may change.
fn work(ui: &Controller<'_, Port>) -> String {
    let v = ui.view();
    format!(
        "{:?}",
        (
            (v.screen, v.tool, v.focus, v.contents, v.title),
            (v.caret, v.anchor, v.scroll, v.list_scroll, v.can_save),
            (v.document_dirty, v.objects.len(), ui.document().draft()),
        )
    )
}

/// To the other language and back: other words, the same work, no storage.
fn there_and_back(ui: &mut Controller<'_, Port>, host: &std::cell::RefCell<Host>) {
    let (own, other) = (UI.language_tag(), next_language());
    let (before, first) = (work(ui), pixels(ui));
    let (requests, epoch) = (host.borrow().requests.len(), ui.view().viewport.epoch());
    let generation = ui.view().generation;
    assert!(ui.presented(generation, epoch));
    ui.set_language(Some(own)).unwrap();
    assert!(!ui.view().dirty);
    ui.set_language(Some(other)).unwrap();
    assert_eq!(UI.language_tag(), other);
    assert_eq!(ui.view().generation, generation + 1);
    let v = ui.view().viewport;
    for (x, y) in [(0, 0), (v.width() - 1, v.height() - 1)] {
        assert!(ui.paint_damage().intersects(x, y, 1, 1));
    }
    assert_eq!(work(ui), before);
    assert!(pixels(ui) != first);
    ui.set_language(Some(own)).unwrap();
    assert_eq!(work(ui), before);
    assert!(pixels(ui) == first);
    assert_eq!(host.borrow().requests.len(), requests);
}

fn check() {
    let host = Host::new();
    host.borrow_mut().seed(0, "A line.\n".repeat(60).as_bytes());
    let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
    let mut ui = controller(
        &host,
        EditMode::ReadWrite,
        Buffers {
            draft: &mut d,
            original: &mut o,
            staging: &mut s,
        },
    );
    ui.refresh().unwrap();
    there_and_back(&mut ui, &host);

    // The seeded document occupies one 4 KiB block of the 160 KiB quota.
    ui.activate_semantic(SemanticId::Refresh, ui.view().generation)
        .unwrap();
    let requests = host.borrow().requests.len();
    let own = UI.language_tag();
    for tag in [own, next_language(), own] {
        ui.set_language(Some(tag)).unwrap();
        assert_eq!(UI.language_tag(), tag);
        assert_eq!(
            Frame::new(ui.view()).displayed_status_text(),
            format!("{} 4 KiB · {} 156 KiB", UI.space_used(), UI.quota_left())
        );
        assert_eq!(host.borrow().requests.len(), requests);
    }

    ui.open(0).unwrap();
    ui.insert("Not saved yet. ").unwrap();
    assert!(ui.view().document_dirty);
    there_and_back(&mut ui, &host);
    ui.request_back().unwrap();
    there_and_back(&mut ui, &host);

    // The unsaved text can still be saved in the other language.
    ui.set_language(Some(next_language())).unwrap();
    let generation = ui.view().generation;
    ui.activate_semantic(SemanticId::SaveAndBack, generation)
        .unwrap();
    while !ui.advance_save().unwrap() {}
    let saved = String::from_utf8(host.borrow_mut().bytes(0)).unwrap();
    assert!(saved.contains("Not saved yet. "), "{saved}");

    // An open comparison looks as if it was opened in this language.
    ui.open(0).unwrap();
    ui.begin_history().unwrap();
    ui.select_history(1).unwrap();
    there_and_back(&mut ui, &host);
    ui.set_language(Some(next_language())).unwrap();
    let changed = pixels(&ui);
    ui.select_history(1).unwrap();
    assert!(changed == pixels(&ui));

    // So does the choice after a save conflict.
    ui.open(0).unwrap();
    ui.insert("Mine. ").unwrap();
    host.borrow_mut().seed(0, b"Theirs.");
    assert!(ui
        .save()
        .and_then(|()| {
            while !ui.advance_save()? {}
            Ok(())
        })
        .is_err());
    assert_eq!(ui.view().screen, Screen::Conflict);
    there_and_back(&mut ui, &host);
    ui.set_language(Some(next_language())).unwrap();
    let changed = pixels(&ui);
    ui.activate_semantic(SemanticId::FormCancel, ui.view().generation)
        .unwrap();
    // This opens the choice again and reports the conflict once more.
    ui.activate_semantic(SemanticId::Save, ui.view().generation)
        .unwrap_err();
    assert_eq!(ui.view().screen, Screen::Conflict);
    assert!(changed == pixels(&ui));
}

#[test]
fn another_language_keeps_open_and_unsaved_work() {
    let run = std::thread::Builder::new().stack_size(16 << 20);
    run.spawn(check).unwrap().join().unwrap();
}
