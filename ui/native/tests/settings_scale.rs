//! U04 host slice: persisted settings mapped to native presentation, and the
//! 200 % rendering reached through that mapping. Private-RAM host evidence
//! only; no native QEMU run, human test or U04 acceptance.
#[allow(dead_code)]
mod common;
use common::*;
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::{text::labels::UI, Font, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_materiaal::{
    a11y::{
        presentation, scale_for_text_percent, Presentation, MAX_TEXT_SCALE_PERCENT,
        MIN_TEXT_SCALE_PERCENT, PERCENT200_THRESHOLD,
    },
    controller::{Controller, Focus, InputEnvelope, Screen, Status},
    render::{Frame, Role, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Scale, Viewport, TILE_PIXELS,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

#[test]
fn text_scale_boundaries_fail_closed_to_rendered_scales() {
    // Same range as settings-core MIN/MAX_TEXT_SCALE_PERCENT.
    assert_eq!(MIN_TEXT_SCALE_PERCENT, 75);
    assert_eq!(MAX_TEXT_SCALE_PERCENT, 300);
    assert_eq!(PERCENT200_THRESHOLD, 150);
    for (percent, scale) in [
        // Out of range: fail closed to the 100 % default.
        (0, Scale::Percent100),
        (74, Scale::Percent100),
        (301, Scale::Percent100),
        (u16::MAX, Scale::Percent100),
        // In range: nearer rendered step.
        (75, Scale::Percent100),
        (100, Scale::Percent100),
        (125, Scale::Percent100),
        (149, Scale::Percent100),
        (150, Scale::Percent200),
        (200, Scale::Percent200),
        (300, Scale::Percent200),
    ] {
        assert_eq!(scale_for_text_percent(percent), scale, "{percent}");
        assert_eq!(presentation(percent, false).scale, scale, "{percent}");
    }
}

#[test]
fn reduced_motion_passes_through_unchanged() {
    for reduced_motion in [false, true] {
        for percent in [0, 74, 75, 149, 150, 300, 301, u16::MAX] {
            assert_eq!(
                presentation(percent, reduced_motion),
                Presentation {
                    scale: scale_for_text_percent(percent),
                    reduced_motion,
                }
            );
        }
    }
}

fn run(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// Text render.rs draws on a button where it differs from the semantic label
/// (render.rs:496-532, 679-765). `None` for icon-only buttons, whose label is
/// an accessible name only. Mirrors render.rs; update both together.
fn drawn_label<'a>(
    node: &SemanticNode<'a>,
    frame: &Frame<'_>,
    logical_width: u32,
) -> Option<&'a str> {
    let layout = frame.layout();
    let wide = logical_width >= 560;
    match node.id {
        SemanticId::Back => None,
        SemanticId::Refresh if wide => None,
        SemanticId::NewDocument => Some(if wide { UI.new_document() } else { UI.new() }),
        SemanticId::CollectionFilter => Some(UI.projects()),
        SemanticId::DocumentMenu => Some("···"),
        SemanticId::RecentlyDeleted => {
            // Every caller renders at 200 %.
            let font = Font::new(Size::Body, Weight::Semibold, true);
            let width = font.measure(UI.fs_recent()).div_ceil(2);
            Some(if width + 16 <= layout.recently_deleted.width {
                UI.fs_recent()
            } else {
                UI.fs_recent_short()
            })
        }
        SemanticId::Rename => Some(UI.editor_rename()),
        SemanticId::Organize => Some(UI.editor_organize()),
        SemanticId::History => Some(UI.editor_history()),
        // Check the wider action on the narrow tool button.
        SemanticId::DocumentTool if layout.tool.width < 156 => Some(UI.editor_write()),
        _ => Some(node.label),
    }
}

/// Render every tile and check that each workspace button label and the
/// status line fit their drawn bounds, so nothing is elided at 200 %.
fn check_no_clipped_labels(ui: &Controller<'_, Port>, name: &str) {
    let view = ui.view();
    let viewport = view.viewport;
    assert_eq!(viewport.scale(), Scale::Percent200.into());
    let frame = Frame::new(view);
    let mut tile = [0; TILE_PIXELS];
    for rect in frame.tiles() {
        frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
    }
    let factor = viewport.scale().display();
    let button = Font::new(Size::Body, Weight::Semibold, true);
    let small = Font::new(Size::Small, Weight::Regular, true);
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = frame.semantics(&mut nodes).unwrap();
    let mut checked = 0;
    for node in &nodes[..count] {
        let b = node.bounds;
        assert!(
            b.x + b.width <= viewport.width() && b.y + b.height <= viewport.height(),
            "{name}: {:?} outside the viewport",
            node.id
        );
        match node.role {
            // render.rs button(): drawn labels elide beyond width - 16
            // logical px. Measure the text render.rs actually draws.
            Role::Button => {
                let Some(drawn) = drawn_label(node, &frame, viewport.logical_width()) else {
                    continue;
                };
                assert!(
                    button.measure(drawn) <= b.width.saturating_sub(16 * factor),
                    "{name}: {:?} label {drawn:?} clipped in {} px",
                    node.id,
                    b.width
                );
                checked += 1;
            }
            // render.rs status line: elided beyond logical width - 48.
            Role::Status => {
                assert!(
                    small.measure(node.label) <= (viewport.logical_width() - 48) * factor,
                    "{name}: status {:?} clipped",
                    node.label
                );
                checked += 1;
            }
            _ => {}
        }
    }
    assert!(checked > 1, "{name}: nothing checked");
}

#[test]
fn persisted_200_percent_renders_workspace_screens_without_clipped_labels() {
    run(|| {
        for percent in [PERCENT200_THRESHOLD, 200, MAX_TEXT_SCALE_PERCENT] {
            let p = presentation(percent, true);
            let host = Host::new();
            host.borrow_mut().seed_named(0, b"Reis", b"Earlier");
            host.borrow_mut().seed_named(0, b"Reis", b"Current");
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
            ui.resize(Viewport::new(1920, 1080, p.scale, 2).unwrap())
                .unwrap();
            ui.refresh().unwrap();
            check_no_clipped_labels(&ui, &format!("Material at {percent} %"));
            ui.open(0).unwrap();
            check_no_clipped_labels(&ui, &format!("Editor at {percent} %"));
            for (seq, screen) in (1..).zip([Screen::Rename, Screen::Organize, Screen::History]) {
                match screen {
                    Screen::Rename => ui.begin_rename().unwrap(),
                    Screen::Organize => ui.begin_organize().unwrap(),
                    _ => ui.begin_history().unwrap(),
                }
                assert_eq!(ui.view().screen, screen);
                check_no_clipped_labels(&ui, &format!("{screen:?} at {percent} %"));
                ui.deliver(InputEnvelope {
                    epoch: INPUT_EPOCH,
                    sequence: seq,
                    generation: 1,
                    event: Event::Key(KeyboardEvent {
                        key: PhysicalKey::Escape,
                        action: KeyAction::Press,
                        modifiers: KeyboardModifiers::default(),
                    }),
                })
                .unwrap();
                assert_eq!(ui.view().screen, Screen::Editor);
            }
        }
    });
}

#[test]
fn open_history_reflows_both_versions_when_system_text_size_changes() {
    run(|| {
        let host = Host::new();
        let earlier = format!("{}\nOLD", "earlier ".repeat(48));
        let current = format!("{}\nNEW", "current ".repeat(48));
        for text in [&earlier, &current] {
            host.borrow_mut().seed_named(0, b"Trip", text.as_bytes());
        }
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
        ui.resize(Viewport::new(800, 500, Scale::Percent100, 2).unwrap())
            .unwrap();
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        let original = *ui.view().workspace.comparison();
        ui.system_look(false, false, 200).unwrap();
        let enlarged = *ui.view().workspace.comparison();
        assert!(enlarged.total > original.total);
        assert!(enlarged.more());

        let mut seen = [false; 2];
        loop {
            let view = ui.view();
            assert_eq!(view.screen, Screen::History);
            assert_eq!(view.contents, Some(current.as_str()));
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            for node in &nodes[..count] {
                if matches!(node.id, SemanticId::Comparison(_)) {
                    seen[0] |= node.value == Some("OLD");
                    seen[1] |= node.value == Some("NEW");
                }
            }
            let page = view.workspace.comparison();
            if !page.more() {
                break;
            }
            let top = page.top;
            let generation = view.generation;
            ui.activate_semantic(SemanticId::NextPage, generation)
                .unwrap();
            assert!(ui.view().workspace.comparison().top > top);
        }
        assert_eq!(seen, [true, true]);
        ui.system_look(false, false, 100).unwrap();
        let view = ui.view();
        assert_eq!(view.screen, Screen::History);
        assert_eq!(view.workspace.comparison().total, original.total);
        assert_eq!(view.contents, Some(current.as_str()));
    });
}

#[test]
fn files_reflows_the_focused_row_and_search_controls_with_the_text_setting() {
    check_fifth_row(None);
}

#[test]
fn file_actions_keep_their_row_and_cancel_the_press_when_text_grows() {
    for pair in [
        (SemanticId::History, Focus::FileVersions(4)),
        (SemanticId::DocumentTool, Focus::FileRead(4)),
        (SemanticId::OpenDocument, Focus::FileOpen(4)),
    ] {
        check_fifth_row(Some(pair));
    }
}

fn check_fifth_row(action: Option<(SemanticId, Focus)>) {
    run(move || {
        let host = Host::new();
        for index in 0..6 {
            host.borrow_mut().seed_named(
                index,
                format!("Note {index}").as_bytes(),
                format!("Text {index}").as_bytes(),
            );
        }
        let (mut d, mut o, mut s) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut d,
                original: &mut o,
                staging: &mut s,
            },
        );
        ui.resize(Viewport::new(880, 510, Scale::Percent100, 2).unwrap())
            .unwrap();
        ui.refresh().unwrap();
        ui.set_search_query("Note").unwrap();
        for sequence in 1..=5 {
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation: 1,
                event: Event::Key(KeyboardEvent {
                    key: PhysicalKey::Down,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                }),
            })
            .unwrap();
        }
        let mouse = |ui: &mut Controller<'_, Port>, sequence, buttons, x, y| {
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation: 1,
                event: Event::Mouse {
                    x,
                    y,
                    input: MouseEvent {
                        dx: 0,
                        dy: 0,
                        buttons: MouseButtons::checked(buttons).unwrap(),
                        changed: MouseButtons::checked(1).unwrap(),
                        x_overflow: false,
                        y_overflow: false,
                    },
                },
            })
            .unwrap();
        };
        if let Some((action, focus)) = action {
            // Press before the scale change, while the fifth row is still visible.
            assert_eq!(ui.view().list_scroll, 0);
            let requests = host.borrow().requests.len();
            let frame = Frame::new(ui.view());
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = frame.semantics(&mut nodes).unwrap();
            let target = nodes[..count]
                .iter()
                .find(|node| node.id == action)
                .unwrap()
                .bounds;
            mouse(&mut ui, 6, 1, target.x + 8, target.y + 8);
            assert_eq!(ui.view().focus, focus);
            ui.system_look(false, false, 200).unwrap();
            assert_eq!(ui.view().focus, focus);
            let frame = Frame::new(ui.view());
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = frame.semantics(&mut nodes).unwrap();
            let target = nodes[..count].iter().find(|node| node.focused).unwrap();
            assert_eq!(target.id, action);
            assert!(nodes[..count]
                .iter()
                .any(|node| node.id == SemanticId::Object(4)));
            let r = target.bounds;
            mouse(&mut ui, 7, 0, r.x + 8, r.y + 8);
            assert_eq!(ui.view().screen, Screen::Material);
            assert_eq!(host.borrow().requests.len(), requests);
            return;
        }
        let baseline = Frame::new(ui.view()).layout();
        let requests = host.borrow().requests.len();
        for percent in [125, 150, 200, 100] {
            ui.system_look(percent == 150, false, percent).unwrap();
            let view = ui.view();
            let frame = Frame::new(view);
            let layout = frame.layout();
            assert_eq!(layout.search.height > baseline.search.height, percent > 100);
            assert_eq!(
                layout.object(0).height > baseline.object(0).height,
                percent > 100
            );
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = frame.semantics(&mut nodes).unwrap();
            let row = nodes[..count].iter().find(|node| node.focused).unwrap();
            assert_eq!(row.id, SemanticId::Object(4));
            assert_eq!(row.bounds, layout.object(4 - view.list_scroll));
            assert!(row.bounds.y + row.bounds.height <= layout.list_bottom);
            assert_eq!(host.borrow().requests.len(), requests);
        }
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence: 6,
            generation: 1,
            event: Event::Key(KeyboardEvent {
                key: PhysicalKey::Tab,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers::default(),
            }),
        })
        .unwrap();
        assert_eq!(ui.view().focus, Focus::FileOpen(4));
        ui.system_look(false, false, 200).unwrap();
        assert_eq!(ui.view().focus, Focus::FileOpen(4));
        let frame = Frame::new(ui.view());
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = frame.semantics(&mut nodes).unwrap();
        let row = nodes[..count]
            .iter()
            .find(|node| node.focused)
            .unwrap()
            .bounds;
        assert_eq!(host.borrow().requests.len(), requests);
        for (sequence, buttons) in [(7, 1), (8, 0)] {
            mouse(&mut ui, sequence, buttons, row.x + 8, row.y + 8);
        }
        assert_eq!(ui.view().contents, Some("Text 4"));
        ui.system_look(false, false, 100).unwrap();
        let normal = Frame::new(ui.view()).layout();
        for percent in [125, 150, 200] {
            ui.system_look(false, false, percent).unwrap();
            let frame = Frame::new(ui.view());
            let layout = frame.layout();
            assert!(layout.rename.height > normal.rename.height);
            assert!(layout.editor_title().height > normal.editor_title().height);
            assert!(layout.history.y + layout.history.height <= layout.editor_title().y);
            assert!(layout.editor_title().y + layout.editor_title().height < layout.editor.y);
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = frame.semantics(&mut nodes).unwrap();
            let rename = nodes[..count]
                .iter()
                .find(|node| node.id == SemanticId::Rename)
                .unwrap();
            assert_eq!(rename.bounds, layout.rename);
        }
        for (sequence, expected) in
            (9..).zip([Focus::Back, Focus::Tool, Focus::Save, Focus::Rename])
        {
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation: 1,
                event: Event::Key(KeyboardEvent {
                    key: PhysicalKey::Tab,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                }),
            })
            .unwrap();
            assert_eq!(ui.view().focus, expected);
        }
        let row = Frame::new(ui.view()).layout().rename;
        mouse(&mut ui, 13, 1, row.x + 8, row.y + row.height - 4);
        mouse(&mut ui, 14, 0, row.x + 8, row.y + row.height - 4);
        assert_eq!(ui.view().screen, Screen::Rename);
        for sequence in [15, 16] {
            // Out of Rename, then out of the document.
            assert_eq!(ui.view().contents, Some("Text 4"));
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation: 1,
                event: Event::Key(KeyboardEvent {
                    key: PhysicalKey::Escape,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                }),
            })
            .unwrap();
        }
        assert_eq!(ui.view().status, Status::Opened);
        ui.set_search_query("missing").unwrap();
        let view = ui.view();
        assert_eq!(view.focus, Focus::Search);
        assert!(view.objects.is_empty());
        assert_eq!(view.status, Status::Ready);
    });
}
