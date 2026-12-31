//! The question about unsaved text, whole in every language at every size.
//! Language selection is process-wide. Keep this check in its own test binary.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::{probe, text::labels::UI};
use nieuw_os_materiaal::{controller::Screen, render::Frame, Scale, Viewport, TILE_PIXELS};

#[test]
fn the_question_fits_every_window_in_every_language() {
    let test = || {
        let host = Host::large();
        host.borrow_mut().seed_named(0, b"Letter", b"Original");
        // The first run ends without a goodbye, the second one asks.
        for asks in [false, true] {
            assert!(host.borrow_mut().start_large());
            let (mut draft, mut original, mut staging) = ([0; 1024], [0; 1024], [0; 1024]);
            let mut ui = controller(
                &host,
                EditMode::ReadWrite,
                Buffers {
                    draft: &mut draft,
                    original: &mut original,
                    staging: &mut staging,
                },
            );
            if !asks {
                ui.open(0).unwrap();
                ui.insert("Mine ").unwrap();
                ui.keep_unsaved(0);
                continue;
            }
            ui.refresh().unwrap();
            let mut faults = Vec::new();
            probe::in_every_language(|tag| {
                for (width, height, scale) in [
                    (320, 240, Scale::Percent100),
                    (640, 480, Scale::Percent200),
                    (880, 510, Scale::Percent100),
                ] {
                    ui.resize(Viewport::new(width, height, scale, 1).unwrap())
                        .unwrap();
                    for (missing, changed) in [(false, false), (false, true), (true, false)] {
                        let mut view = ui.view();
                        assert_eq!(view.screen, Screen::Kept);
                        let mut kept = *view.kept.unwrap();
                        (kept.missing, kept.changed) = (missing, changed);
                        view.kept = Some(&kept);
                        let why = match (missing, changed) {
                            (true, _) => UI.kept_missing(),
                            (_, true) => UI.kept_changed(),
                            _ => UI.kept_why(),
                        };
                        let frame = Frame::new(view);
                        let mut tile = [0; TILE_PIXELS];
                        let drawn = probe::record(|| {
                            for rect in frame.tiles() {
                                frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                            }
                        });
                        let save = frame.layout().modal_save;
                        // The buttons are drawn later, so they would cover a third line.
                        let above = drawn.iter().filter(|t| why.contains(&*t.text)).all(|t| {
                            t.ink.y + t.ink.height as i32 <= (save.y * scale.factor()) as i32
                        });
                        let whole = above && drawn.iter().all(|t| t.lost == 0);
                        let shown: Vec<_> = drawn.into_iter().map(|t| t.text).collect();
                        let shown = shown.join(" ");
                        for text in [
                            UI.kept_title(),
                            "Letter",
                            why,
                            UI.fs_restore(),
                            UI.kept_discard(),
                        ] {
                            if (text == why && !whole)
                                || !text.split(' ').all(|word| shown.contains(word))
                            {
                                faults.push(format!("{tag} {width}x{height} {text}"));
                            }
                        }
                        let discard = frame.layout().modal_discard;
                        assert_eq!((save.x, save.width), (discard.x, discard.width));
                        assert!(save.y + save.height < discard.y);
                    }
                }
            });
            assert!(faults.is_empty(), "{faults:#?}");
        }
    };
    let builder = std::thread::Builder::new().stack_size(16 * 1024 * 1024);
    builder.spawn(test).unwrap().join().unwrap();
}
