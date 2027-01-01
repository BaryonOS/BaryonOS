#[allow(dead_code)]
mod common;

use common::*;
use nieuw_os_document_session::{volume::Buffers, EditMode};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_input_core::{CancelReason, Event};
use nieuw_os_materiaal::controller::View;
use nieuw_os_materiaal::{
    controller::{Controller, DocumentTool, Error, Focus, InputEnvelope, Screen, Status},
    render::{Frame, Layout, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    Rect, Scale, Viewport, TILE_PIXELS,
};
use std::{cell::RefCell, rc::Rc};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};
use volume_core::{notice::Notice, wire, Status as VolumeStatus, PER_DOMAIN};

fn scenario(
    mode: EditMode,
    test: impl FnOnce(&Rc<RefCell<Host>>, &mut Controller<'_, Port>) + Send + 'static,
) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let host = Host::new();
            host.borrow_mut()
                .seed(0, b"Een echt document\nTweede regel");
            let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
            let mut ui = controller(
                &host,
                mode,
                Buffers {
                    draft: &mut d,
                    original: &mut o,
                    staging: &mut s,
                },
            );
            ui.open(0).unwrap();
            test(&host, &mut ui);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn key(key: PhysicalKey, shift: bool, control: bool) -> Event {
    Event::Key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_shift: shift,
            left_control: control,
            ..Default::default()
        },
    })
}

fn send(ui: &mut Controller<'_, Port>, sequence: &mut u64, event: Event) {
    *sequence += 1;
    ui.deliver(InputEnvelope {
        epoch: INPUT_EPOCH,
        sequence: *sequence,
        generation: 1,
        event,
    })
    .unwrap();
}

fn mouse(x: u32, y: u32, buttons: u8, changed: u8) -> Event {
    Event::Mouse {
        x,
        y,
        input: MouseEvent {
            dx: 0,
            dy: 0,
            buttons: MouseButtons::checked(buttons).unwrap(),
            changed: MouseButtons::checked(changed).unwrap(),
            x_overflow: false,
            y_overflow: false,
        },
    }
}

fn click(ui: &mut Controller<'_, Port>, sequence: &mut u64, rect: Rect) {
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    send(ui, sequence, mouse(x, y, 1, 1));
    send(ui, sequence, mouse(x, y, 0, 1));
}

fn state(ui: &Controller<'_, Port>) -> (String, usize, usize, usize, Status, bool, u64) {
    let v = ui.view();
    (
        v.contents.unwrap().to_owned(),
        v.caret,
        v.anchor,
        v.scroll,
        v.status,
        v.document_dirty,
        ui.document().draft().unwrap().object,
    )
}

fn activate(ui: &mut Controller<'_, Port>, id: SemanticId) {
    ui.activate_semantic(id, ui.view().generation).unwrap();
}

#[test]
fn greek_menu_initials_move_focus_without_activation() {
    // Language selection is process-wide. Keep other menu tests in their default locale.
    use std::process::Command;
    if std::env::var_os("MENU_GREEK_CHILD").is_none() {
        assert!(Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "greek_menu_initials_move_focus_without_activation"
            ])
            .env("MENU_GREEK_CHILD", "1")
            .status()
            .unwrap()
            .success());
        return;
    }
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("menu-{}.bnlr", std::process::id()));
    assert!(Command::new("python3")
        .arg("-B")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/language_resource.py"
        ))
        .arg(&file)
        .status()
        .unwrap()
        .success());
    nieuw_os_graphics::text::labels::open_languages(std::fs::read(&file).unwrap().leak()).unwrap();
    std::fs::remove_file(file).unwrap();
    scenario(EditMode::ReadWrite, |host, ui| {
        use PhysicalKey::*;
        ui.set_language(Some("el")).unwrap();
        assert!(UI.editor_select_all().starts_with('Ε'));
        ui.insert("Draft").unwrap();
        let before = state(ui);
        let sends = host.borrow().sends;
        let mut sequence = 0;
        for (code, selected) in [
            (Menu, 0),
            (End, 3),
            (E, 0),
            (A, 1),
            (A, 2),
            (Down, 5),
            (D, 4),
        ] {
            send(ui, &mut sequence, key(code, false, false));
            send(ui, &mut sequence, key_action(code, KeyAction::Release));
            assert_eq!(
                ui.view().document_menu.unwrap().selected,
                selected,
                "{code:?}"
            );
            assert_eq!(state(ui), before);
            assert_eq!(host.borrow().sends, sends);
        }
    });
}

#[test]
fn menu_boundaries_and_localized_initials_only_move_focus() {
    use PhysicalKey::*;
    for (mode, writable) in [(EditMode::ReadWrite, true), (EditMode::ReadOnly, false)] {
        scenario(mode, move |host, ui| {
            let mut sequence = 0;
            if writable {
                ui.insert("Draft").unwrap();
                send(ui, &mut sequence, key(Left, true, false));
                assert_ne!(ui.view().caret, ui.view().anchor);
            }
            let before = state(ui);
            let sends = host.borrow().sends;
            let mut check = |code, control, selected| {
                send(ui, &mut sequence, key(code, false, control));
                send(ui, &mut sequence, key_action(code, KeyAction::Release));
                assert_eq!(
                    ui.view().document_menu.unwrap().selected,
                    selected,
                    "{code:?}"
                );
                assert_eq!(state(ui), before);
                assert_eq!(host.borrow().sends, sends);
            };
            check(Menu, false, 0);
            check(End, false, 3);
            check(Home, false, 0);
            check(D, true, 0);
            check(D, false, if writable { 5 } else { 0 });
            if UI.editor_select_all().starts_with('A') {
                // Alles selecteren and Annuleren share an initial, even when read-only.
                check(Home, false, 0);
                check(A, false, 3);
                check(A, false, 0);
                check(O, false, if writable { 2 } else { 0 });
            } else {
                // Select all and Save share an initial. Skip Save when disabled.
                check(Home, false, 0);
                check(S, false, if writable { 2 } else { 0 });
                check(S, false, 0);
            }
        });
    }
}

#[test]
fn genuine_menu_keys_pointer_and_named_button_open_without_storage_or_selection_changes() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("Mijn draft. ").unwrap();
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Left, true, false));
        let before = state(ui);
        let requests = host.borrow().requests.len();
        for trigger in [
            key(PhysicalKey::Menu, false, false),
            key(PhysicalKey::F10, true, false),
        ] {
            send(ui, &mut sequence, trigger);
            assert!(ui.view().document_menu.is_some());
            assert_eq!(state(ui), before);
            send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
            assert_eq!(state(ui), before);
        }
        send(ui, &mut sequence, key(PhysicalKey::F10, false, false));
        assert!(ui.view().document_menu.is_none());
        for action in [KeyAction::Release, KeyAction::Repeat] {
            send(
                ui,
                &mut sequence,
                Event::Key(KeyboardEvent {
                    key: PhysicalKey::Menu,
                    action,
                    modifiers: Default::default(),
                }),
            );
            assert!(ui.view().document_menu.is_none());
        }
        let editor = Layout::for_screen(ui.view().viewport, Screen::Editor).editor;
        send(ui, &mut sequence, mouse(editor.x + 70, editor.y + 20, 2, 2));
        send(ui, &mut sequence, mouse(editor.x + 70, editor.y + 20, 0, 2));
        let menu = ui.view().document_menu.unwrap();
        assert_eq!(
            (menu.bounds.x, menu.bounds.y),
            (editor.x + 70, editor.y + 20)
        );
        assert_eq!(state(ui), before);
        activate(ui, SemanticId::CancelDocumentMenu);
        for (w, h, scale) in [
            (320, 240, Scale::Percent100),
            (480, 260, Scale::Percent100),
            (880, 510, Scale::Percent100),
            (1120, 660, Scale::Percent200),
        ] {
            ui.resize(Viewport::new(w, h, scale, 2).unwrap()).unwrap();
            let layout = Layout::new(ui.view().viewport);
            let painted = Layout::for_screen(ui.view().viewport, Screen::Editor).editor;
            for other in [
                layout.back,
                layout.tool,
                layout.save,
                layout.editor,
                painted,
            ] {
                assert!(!layout.context_menu.intersects(other));
            }
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            let button = nodes[..count]
                .iter()
                .find(|n| n.id == SemanticId::DocumentMenu)
                .unwrap();
            assert_eq!(button.label, UI.editor_open_actions());
            click(ui, &mut sequence, button.bounds);
            assert!(ui.view().document_menu.is_some());
            let menu = ui.view().document_menu.unwrap();
            assert!(menu.bounds.x >= 8 && menu.bounds.y >= 8);
            assert!(menu.bounds.x + menu.bounds.width + 8 <= w / scale.factor());
            assert!(menu.bounds.y + menu.bounds.height + 8 <= h / scale.factor());
            let bounds = menu.bounds.physical(scale);
            let items = [0, 1, 2, 3, 4].map(|i| menu.item(i).physical(scale));
            for (i, item) in items.iter().enumerate() {
                assert!(item.width > 0 && item.height > 0);
                assert!(bounds.contains(item.x, item.y));
                assert!(bounds.contains(item.x + item.width - 1, item.y + item.height - 1));
                assert!(items[..i].iter().all(|other| !item.intersects(*other)));
            }
            let left = items[4];
            let right = items[3];
            assert_eq!(left.y, right.y);
            assert_eq!(left.height, right.height);
            assert!(left.x + left.width <= right.x);
            activate(ui, SemanticId::CancelDocumentMenu);
        }
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn modal_keys_do_not_edit_save_switch_or_authorize_clipboard() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("draft ").unwrap();
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::A, false, true));
        let before = state(ui);
        let requests = host.borrow().requests.len();
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        for event in [
            key(PhysicalKey::B, false, false),
            key(PhysicalKey::Backspace, false, false),
            key(PhysicalKey::Delete, false, false),
            key(PhysicalKey::F4, false, false),
            key(PhysicalKey::S, false, true),
            key(PhysicalKey::C, false, true),
            key(PhysicalKey::V, false, true),
            key(PhysicalKey::A, false, true),
        ] {
            send(ui, &mut sequence, event);
        }
        assert!(ui.clipboard_selection().is_none());
        ui.paste_clipboard("geen recht").unwrap();
        ui.clipboard_feedback(Status::ClipboardCopied).unwrap();
        assert_eq!(ui.insert("geen edit"), Err(Error::InvalidInput));
        assert_eq!(state(ui), before);
        assert_eq!(ui.view().tool, DocumentTool::Write);
        assert_eq!(host.borrow().requests.len(), requests);
        send(ui, &mut sequence, key(PhysicalKey::Tab, true, false));
        assert_eq!(ui.view().document_menu.unwrap().selected, 3);
        send(ui, &mut sequence, key(PhysicalKey::Enter, false, false));
        assert!(ui.view().document_menu.is_none());
        assert_eq!(ui.clipboard_selection(), Some(before.0.as_str()));
        assert_eq!(state(ui), before);
    });
}

#[test]
fn select_all_and_switch_use_the_same_real_document_without_rpc() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("echt ").unwrap();
        let requests = host.borrow().requests.len();
        let before = state(ui);
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::Enter, false, false));
        assert_eq!(ui.clipboard_selection(), Some(before.0.as_str()));
        let selected = state(ui);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::Down, false, false));
        send(ui, &mut sequence, key(PhysicalKey::Enter, false, false));
        assert_eq!(ui.view().tool, DocumentTool::Read);
        assert_eq!(state(ui), selected);
        assert_eq!(ui.insert("nee"), Err(Error::InvalidInput));
        ui.paste_clipboard("nee").unwrap();
        send(ui, &mut sequence, key(PhysicalKey::F10, true, false));
        activate(ui, SemanticId::DocumentTool);
        assert_eq!(ui.view().tool, DocumentTool::Write);
        assert_eq!(state(ui), selected);
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn menu_semantics_are_modal_generation_bound_and_readonly_save_stays_disabled() {
    scenario(EditMode::ReadOnly, |host, ui| {
        let mut sequence = 0;
        let old_generation = ui.view().generation;
        let requests = host.borrow().requests.len();
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        assert_eq!(
            ui.activate_semantic(SemanticId::DocumentTool, old_generation),
            Err(Error::StaleInput)
        );
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        assert_eq!(count, 9);
        assert_eq!(nodes[..count].iter().filter(|n| n.focused).count(), 1);
        for id in [
            SemanticId::Back,
            SemanticId::Document,
            SemanticId::DocumentMenu,
        ] {
            assert!(!nodes[..count].iter().any(|n| n.id == id));
        }
        assert!(nodes[..count]
            .iter()
            .all(|n| !n.actions.set_value && n.value.is_none()));
        let save = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::Save)
            .unwrap();
        assert!(!save.enabled && !save.actions.activate);
        // A read-only grant never offers the FR-O03 delete action either.
        let delete = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::DeleteDocument)
            .unwrap();
        assert!(!delete.enabled && !delete.actions.activate);
        for id in [
            SemanticId::Back,
            SemanticId::Document,
            SemanticId::DocumentMenu,
        ] {
            assert_eq!(
                ui.activate_semantic(id, ui.view().generation),
                Err(Error::InvalidInput)
            );
        }
        assert_eq!(
            ui.activate_semantic(SemanticId::Save, ui.view().generation),
            Err(Error::InvalidInput)
        );
        assert_eq!(
            ui.set_semantic_value(SemanticId::Document, ui.view().generation, "nee"),
            Err(Error::InvalidInput)
        );
        send(ui, &mut sequence, key(PhysicalKey::Tab, false, false));
        assert_eq!(ui.view().document_menu.unwrap().selected, 1);
        send(ui, &mut sequence, key(PhysicalKey::Right, false, false));
        assert_eq!(ui.view().document_menu.unwrap().selected, 3);
        send(ui, &mut sequence, key(PhysicalKey::Up, false, false));
        assert_eq!(ui.view().document_menu.unwrap().selected, 1);
        activate(ui, SemanticId::DocumentTool);
        assert!(!ui.view().editable && !ui.view().can_save);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        activate(ui, SemanticId::DocumentTool);
        assert_eq!(ui.view().tool, DocumentTool::Write);
        assert!(!ui.view().editable && !ui.view().can_save);
        assert_eq!(host.borrow().requests.len(), requests);
    });
}

#[test]
fn real_menu_save_commits_and_is_not_available_during_save_or_close_confirmation() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("Bewaar ").unwrap();
        let expected = ui.view().contents.unwrap().as_bytes().to_vec();
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        activate(ui, SemanticId::Save);
        assert!(ui.view().saving && ui.view().document_menu.is_none());
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::F10, true, false));
        assert!(ui.view().document_menu.is_none());
        while !ui.advance_save().unwrap() {}
        assert!(matches!(ui.view().status, Status::Saved { .. }));
        assert_eq!(host.borrow_mut().bytes(0), expected);
        ui.insert("nieuw ").unwrap();
        ui.request_back().unwrap();
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::F10, true, false));
        assert!(ui.view().document_menu.is_none());
    });
}

#[test]
fn pointer_press_release_must_match_and_outside_click_never_reaches_editor_or_save() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("draft ").unwrap();
        let before = state(ui);
        let requests = host.borrow().requests.len();
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let menu = ui.view().document_menu.unwrap();
        let first = menu.item(0);
        let second = menu.item(1);
        send(ui, &mut sequence, mouse(first.x + 12, first.y + 12, 1, 1));
        send(ui, &mut sequence, mouse(second.x + 12, second.y + 12, 0, 1));
        assert!(ui.view().document_menu.is_some());
        assert_eq!(state(ui), before);
        let save = Layout::new(ui.view().viewport).save;
        click(ui, &mut sequence, save);
        assert!(ui.view().document_menu.is_none());
        assert_eq!(state(ui), before);
        assert_eq!(host.borrow().requests.len(), requests);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let menu = ui.view().document_menu.unwrap();
        let cancel = menu.item(3);
        click(ui, &mut sequence, cancel);
        assert!(ui.view().document_menu.is_none());
        assert_eq!(state(ui), before);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let menu = ui.view().document_menu.unwrap();
        let item = menu.item(1);
        send(ui, &mut sequence, mouse(item.x + 12, item.y + 12, 1, 1));
        ui.cancel_pointer().unwrap();
        send(ui, &mut sequence, mouse(item.x + 12, item.y + 12, 0, 1));
        assert!(ui.view().document_menu.is_some());
        assert_eq!(ui.view().tool, DocumentTool::Write);
        assert_eq!(state(ui), before);
    });
}

#[test]
fn resize_cancel_rebind_and_new_focus_generation_cancel_pending_menu_clicks() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        for cancellation in 0..4 {
            let v = ui.view().viewport;
            let generation = match cancellation {
                0 | 1 => 1,
                2 => 2,
                _ => 3,
            };
            sequence += 1;
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation,
                event: key(PhysicalKey::Menu, false, false),
            })
            .unwrap();
            let item = ui.view().document_menu.unwrap().item(1).physical(v.scale());
            sequence += 1;
            ui.deliver(InputEnvelope {
                epoch: INPUT_EPOCH,
                sequence,
                generation,
                event: mouse(item.x + 10, item.y + 10, 1, 1),
            })
            .unwrap();
            let before = state(ui);
            match cancellation {
                0 => ui
                    .resize(Viewport::new(880, 510, Scale::Percent100, 2).unwrap())
                    .unwrap(),
                1 => {
                    sequence += 1;
                    ui.deliver(InputEnvelope {
                        epoch: INPUT_EPOCH,
                        sequence,
                        generation,
                        event: Event::Cancel(CancelReason::FocusLost),
                    })
                    .unwrap();
                }
                2 => {
                    sequence += 1;
                    ui.deliver(InputEnvelope {
                        epoch: INPUT_EPOCH,
                        sequence,
                        generation: 3,
                        event: mouse(item.x + 10, item.y + 10, 0, 1),
                    })
                    .unwrap();
                }
                _ => ui.rebind_input(INPUT_EPOCH + 1).unwrap(),
            }
            assert!(ui.view().document_menu.is_none());
            let after = state(ui);
            assert_eq!(
                (&after.0, after.1, after.2, after.3, after.5, after.6),
                (&before.0, before.1, before.2, before.3, before.5, before.6)
            );
            assert_eq!(ui.view().tool, DocumentTool::Write);
            if cancellation == 1 {
                // A window switch keeps the status; it is not an input failure (#541).
                assert_eq!(after.4, before.4);
                // The next input generation must be newer than the cancellation.
                sequence += 1;
                ui.deliver(InputEnvelope {
                    epoch: INPUT_EPOCH,
                    sequence,
                    generation: 2,
                    event: key(PhysicalKey::Space, false, true),
                })
                .unwrap();
            }
            if cancellation == 3 {
                let old = InputEnvelope {
                    epoch: INPUT_EPOCH,
                    sequence: sequence + 1,
                    generation: 3,
                    event: mouse(item.x + 10, item.y + 10, 0, 1),
                };
                assert_eq!(ui.deliver(old), Err(Error::InputEpoch));
                ui.deliver(InputEnvelope {
                    epoch: INPUT_EPOCH + 1,
                    sequence: 1,
                    generation: 1,
                    ..old
                })
                .unwrap();
                assert!(ui.view().document_menu.is_none());
                assert_eq!(ui.view().tool, DocumentTool::Write);
            }
        }
    });
}

fn snapshot(ui: &Controller<'_, Port>) -> Vec<Vec<u32>> {
    let frame = Frame::new(ui.view());
    frame
        .tiles()
        .map(|rect| {
            let mut pixels = [0x1234_5678; TILE_PIXELS + 3];
            let r = frame.render_tile(rect.x, rect.y, &mut pixels).unwrap();
            let count = (r.width * r.height) as usize;
            assert!(pixels[count..].iter().all(|p| *p == 0x1234_5678));
            pixels[..count].to_vec()
        })
        .collect()
}

#[test]
fn full_repaint_covers_menu_shadow_and_restores_every_pixel_at_both_native_scales() {
    scenario(EditMode::ReadWrite, |_, ui| {
        ui.set_compositor_cursor(true).unwrap();
        let mut sequence = 0;
        for (width, height, scale) in [
            (320, 240, Scale::Percent100),
            (480, 260, Scale::Percent100),
            (880, 510, Scale::Percent100),
            (1120, 660, Scale::Percent200),
        ] {
            ui.resize(Viewport::new(width, height, scale, 2).unwrap())
                .unwrap();
            let before = snapshot(ui);
            assert!(ui.presented(ui.view().generation, ui.view().viewport.epoch()));
            let original = state(ui);
            send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
            let open = snapshot(ui);
            assert_ne!(before, open);
            let menu = ui.view().document_menu.unwrap().bounds;
            let shadow = Rect {
                x: menu.x - 8,
                y: menu.y - 8,
                width: menu.width + 16,
                height: menu.height + 16,
            }
            .physical(scale);
            for tile in Frame::new(ui.view())
                .tiles()
                .filter(|t| t.intersects(shadow))
            {
                assert!(ui
                    .paint_damage()
                    .intersects(tile.x, tile.y, tile.width, tile.height));
            }
            assert!(ui.presented(ui.view().generation, ui.view().viewport.epoch()));
            send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
            for tile in Frame::new(ui.view())
                .tiles()
                .filter(|t| t.intersects(shadow))
            {
                assert!(ui
                    .paint_damage()
                    .intersects(tile.x, tile.y, tile.width, tile.height));
            }
            assert_eq!(
                snapshot(ui),
                before,
                "dismiss must repaint all former shadow pixels"
            );
            assert_eq!(state(ui), original);
        }
    });
}

#[test]
fn menu_geometry_and_named_actions_are_stable_for_native_integration() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        for (width, height, scale, button, keyboard_menu, button_menu) in [
            (
                880,
                510,
                Scale::Percent100,
                Rect {
                    x: 820,
                    y: 68,
                    width: 36,
                    height: 36,
                },
                // The menu button is a board `.btn` icon square (36); its menu
                // opens below it. Keyboard menu follows the editor, which sits one control row
                // lower at widths >= 700 (Rename/Organize/History row, U04).
                Rect {
                    x: 44,
                    y: 256,
                    width: 248,
                    height: 208,
                },
                Rect {
                    x: 624,
                    y: 104,
                    width: 248,
                    height: 208,
                },
            ),
            (
                1120,
                660,
                Scale::Percent200,
                Rect {
                    x: 1000,
                    y: 136,
                    width: 72,
                    height: 72,
                },
                Rect {
                    x: 88,
                    y: 228,
                    width: 496,
                    height: 416,
                },
                Rect {
                    x: 608,
                    y: 208,
                    width: 496,
                    height: 416,
                },
            ),
        ] {
            ui.resize(Viewport::new(width, height, scale, 2).unwrap())
                .unwrap();
            assert_eq!(
                Layout::new(ui.view().viewport).context_menu.physical(scale),
                button
            );
            send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
            assert_eq!(
                ui.view().document_menu.unwrap().bounds.physical(scale),
                keyboard_menu
            );
            activate(ui, SemanticId::CancelDocumentMenu);
            click(ui, &mut sequence, button);
            assert_eq!(
                ui.view().document_menu.unwrap().bounds.physical(scale),
                button_menu
            );
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            // FR-O03: the last row holds Verwijderen (left) and Annuleren
            // (right) as two half-width items, as Opslaan and Dupliceren do, so
            // the menu keeps 208 px.
            for (index, id, label, x, width) in [
                (0, SemanticId::SelectAll, UI.editor_select_all(), 10, 228),
                (1, SemanticId::DocumentTool, UI.editor_read(), 10, 228),
                (2, SemanticId::Save, UI.editor_save(), 10, 110),
                (
                    2,
                    SemanticId::DuplicateDocument,
                    UI.fs_duplicate(),
                    128,
                    110,
                ),
                (3, SemanticId::DeleteDocument, UI.fs_delete(), 10, 110),
                (
                    3,
                    SemanticId::CancelDocumentMenu,
                    UI.editor_cancel(),
                    128,
                    110,
                ),
            ] {
                let node = nodes[..count].iter().find(|n| n.id == id).unwrap();
                assert_eq!(node.label, label);
                assert_eq!(
                    node.bounds,
                    Rect {
                        x: button_menu.x + x * scale.factor(),
                        y: button_menu.y + (10 + 48 * index) * scale.factor(),
                        width: width * scale.factor(),
                        height: 44 * scale.factor(),
                    }
                );
            }
            activate(ui, SemanticId::CancelDocumentMenu);
        }
    });
}

#[test]
fn long_titles_never_paint_over_the_context_button_or_its_focus_ring() {
    scenario(EditMode::ReadWrite, |_, ui| {
        for (width, height, scale) in [
            (320, 240, Scale::Percent100),
            (480, 260, Scale::Percent100),
            (880, 510, Scale::Percent100),
            (1120, 660, Scale::Percent200),
        ] {
            ui.resize(Viewport::new(width, height, scale, 2).unwrap())
                .unwrap();
            let mut empty = ui.view();
            empty.title = b"";
            let mut long = empty;
            long.title = b"WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW";
            let button = Layout::new(empty.viewport).context_menu.physical(scale);
            let clear = Frame::new(empty);
            let titled = Frame::new(long);
            for tile in clear.tiles().filter(|t| t.intersects(button)) {
                let (mut a, mut b) = ([0; TILE_PIXELS], [0; TILE_PIXELS]);
                let r = clear.render_tile(tile.x, tile.y, &mut a).unwrap();
                titled.render_tile(tile.x, tile.y, &mut b).unwrap();
                for y in r.y..r.y + r.height {
                    for x in r.x..r.x + r.width {
                        if button.contains(x, y) {
                            let index = ((y - r.y) * r.width + x - r.x) as usize;
                            assert_eq!(a[index], b[index]);
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn desktop_overlay_and_close_never_leave_live_menu_actions() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        ui.enable_vm_desktop().unwrap();
        assert!(ui.view().document_menu.is_none());
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::F10, true, false));
        assert!(ui.view().document_menu.is_none());
        assert_eq!(
            ui.activate_semantic(SemanticId::SelectAll, ui.view().generation),
            Err(Error::InvalidInput)
        );
    });
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let generation = ui.view().generation;
        ui.close_clean().unwrap();
        assert!(ui.view().document_menu.is_none());
        assert_eq!(
            ui.activate_semantic(SemanticId::DocumentTool, generation),
            Err(Error::StaleInput)
        );
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        assert!(ui.view().document_menu.is_none());
    });
}

#[test]
fn scrolled_selection_survives_menu_dismissal_and_resync_never_replays_a_press() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let lines = "Een lange echte regel\n".repeat(90);
        ui.set_semantic_value(SemanticId::Document, ui.view().generation, &lines)
            .unwrap();
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Left, true, false));
        assert!(ui.view().scroll > 0);
        let before = state(ui);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
        assert_eq!(state(ui), before);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let item = ui.view().document_menu.unwrap().item(1);
        send(ui, &mut sequence, mouse(item.x + 10, item.y + 10, 1, 1));
        send(ui, &mut sequence, Event::Cancel(CancelReason::Resync));
        assert!(ui.view().document_menu.is_none());
        sequence += 1;
        ui.deliver(InputEnvelope {
            epoch: INPUT_EPOCH,
            sequence,
            generation: 2,
            event: mouse(item.x + 10, item.y + 10, 0, 1),
        })
        .unwrap();
        assert_eq!(ui.view().tool, DocumentTool::Write);
        let after = state(ui);
        assert_eq!(
            (&after.0, after.1, after.2, after.3, after.5, after.6),
            (&before.0, before.1, before.2, before.3, before.5, before.6)
        );
        // A compositor resync is not an input failure (#541).
        assert_eq!(after.4, before.4);
    });
}

fn key_action(key: PhysicalKey, action: KeyAction) -> Event {
    Event::Key(KeyboardEvent {
        key,
        action,
        modifiers: KeyboardModifiers::default(),
    })
}

#[test]
fn held_enter_on_select_all_does_not_replace_the_draft_through_repeat_and_release() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        let before = state(ui);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        assert_eq!(ui.view().document_menu.unwrap().selected, 0);
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Enter, KeyAction::Press),
        );
        assert!(ui.view().document_menu.is_none());
        for _ in 0..3 {
            send(
                ui,
                &mut sequence,
                key_action(PhysicalKey::Enter, KeyAction::Repeat),
            );
        }
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Enter, KeyAction::Release),
        );
        let after = state(ui);
        assert_eq!(after.0, before.0, "the draft text is preserved");
        assert!(!after.5, "the draft stays clean");
        // After release a genuine new Enter press edits again.
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Enter, KeyAction::Press),
        );
        assert_eq!(state(ui).0, "\n");
    });
}

#[test]
fn backspace_held_through_menu_dismissal_does_not_delete_until_a_new_press() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::End, false, true));
        let before = state(ui);
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Backspace, KeyAction::Press),
        );
        send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
        assert!(ui.view().document_menu.is_none());
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Backspace, KeyAction::Repeat),
        );
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Backspace, KeyAction::Repeat),
        );
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Backspace, KeyAction::Release),
        );
        let after = state(ui);
        assert_eq!(
            (&after.0, after.1, after.5),
            (&before.0, before.1, before.5)
        );
        send(
            ui,
            &mut sequence,
            key_action(PhysicalKey::Backspace, KeyAction::Press),
        );
        assert_eq!(state(ui).0.len(), before.0.len() - 1);
    });
}

/// A file with `name` is open, in an image that has Sheets.
fn table(host: &Rc<RefCell<Host>>, ui: &mut Controller<'_, Port>, name: &[u8]) {
    host.borrow_mut().seed_named(1, name, b"a;b\n1;2\n");
    ui.offer_sheets();
    ui.refresh().unwrap();
    ui.open(1).unwrap();
}
/// Whether the menu offers Sheets, and whether that works.
fn entry(view: View<'_>) -> Option<bool> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(view).semantics(&mut nodes).unwrap();
    let found = nodes[..count]
        .iter()
        .find(|n| n.id == SemanticId::OpenInSheets);
    found.map(|n| n.enabled)
}
fn grants(host: &Rc<RefCell<Host>>) -> Vec<(u64, u64, u64, u32)> {
    let host = host.borrow();
    let grants = host.requests.iter().filter(|h| h.operation == wire::GRANT);
    grants
        .map(|h| (h.object, h.revision, h.aux, h.count))
        .collect()
}

#[test]
fn a_table_goes_to_sheets_and_files_returns_to_the_list() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"Cijfers.CSV");
        activate(ui, SemanticId::DocumentMenu);
        let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
        let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
        let entry = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::OpenInSheets)
            .unwrap();
        assert_eq!((entry.label, entry.enabled), (UI.open_in_sheets(), true));
        activate(ui, SemanticId::OpenInSheets);
        assert_eq!(grants(host), [(1, 1, 0, 1)]);
        // Nothing is said before the notice went out.
        assert_ne!(ui.view().status, Status::OpenedInSheets);
        let notice = Notice {
            app: 0,
            object: 1,
            revision: 1,
            again: false,
        };
        assert_eq!(ui.take_handover(), Some(notice));
        assert_eq!(ui.take_handover(), None);
        ui.handed_over(notice, true).unwrap();
        assert_eq!(ui.view().screen, Screen::Material);
        assert_eq!(ui.view().status, Status::OpenedInSheets);
        // Files keeps no copy of a document that Sheets may change now.
        assert!(ui.view().contents.is_none());
    });
}

#[test]
fn search_after_sheets_lists_the_updated_table_before_opening() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        let notice = ui.take_handover().unwrap();
        ui.handed_over(notice, true).unwrap();
        ui.set_search_query("cijfers").unwrap();
        assert_eq!(ui.view().objects[0].revision, 1);
        host.borrow_mut()
            .seed_named(1, b"cijfers.csv", b"a;b\n1;8\n");
        let mut seq = 0;
        send(ui, &mut seq, key(PhysicalKey::F, false, true));
        assert_eq!(ui.view().objects[0].revision, 2);
        send(ui, &mut seq, key(PhysicalKey::Enter, false, false));
        assert_eq!(ui.view().contents, Some("a;b\n1;8\n"));
    });
}

#[test]
fn a_new_storage_service_gives_sheets_its_document_again() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        let first = ui.take_handover().unwrap();
        ui.handed_over(first, true).unwrap();
        let next = common::replacement(host);
        ui.replace_volume(common::volume(&next)).unwrap();
        assert_eq!(grants(&next), [(1, 1, 0, 1)]);
        let again = ui.take_handover().unwrap();
        assert_eq!(
            again,
            Notice {
                again: true,
                ..first
            }
        );
        let status = ui.view().status;
        ui.handed_over(again, true).unwrap();
        assert_eq!(ui.view().status, status);
    });
}

#[test]
fn renewal_waits_for_edits_to_the_same_table_only() {
    for (object, save) in [(1, true), (1, false), (2, false)] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            host.borrow_mut().seed_named(2, b"other.csv", b"a;b\n3;4\n");
            table(host, ui, b"first.csv");
            activate(ui, SemanticId::DocumentMenu);
            activate(ui, SemanticId::OpenInSheets);
            let first = ui.take_handover().unwrap();
            ui.handed_over(first, true).unwrap();
            ui.open(object).unwrap();
            ui.insert("x").unwrap();
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            if object == first.object {
                assert!(!ui.hands_over());
                assert!(ui.take_handover().is_none());
                assert!(grants(&next).is_empty());
                if save {
                    ui.save().unwrap();
                    assert!(ui.take_handover().is_none());
                    finish(ui).unwrap();
                } else {
                    ui.request_back().unwrap();
                    activate(ui, SemanticId::Discard);
                }
            }
            assert!(ui.hands_over());
            let notice = ui.take_handover().unwrap();
            assert!(notice.again);
            assert_eq!(notice.object, first.object);
            assert_eq!(notice.revision, if save { 2 } else { 1 });
            ui.handed_over(notice, true).unwrap();
            assert!(ui.take_handover().is_none());
            assert_eq!(grants(&next), [(1, notice.revision, 0, 1)]);
        });
    }
}

#[test]
fn losing_storage_stops_an_upload_without_losing_or_resending_the_draft() {
    use nieuw_os_document_session::volume::Error as StorageError;
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("x").unwrap();
        let draft = ui.document().draft().unwrap().contents.to_vec();
        ui.save().unwrap();
        assert!(ui.view().saving);
        let sent = host.borrow().requests.len();
        ui.volume_ended();
        assert!(ui.document().is_closed());
        assert!(!ui.view().saving && ui.view().document_dirty);
        assert_eq!(
            ui.view().status,
            Status::Failed(Error::Storage(StorageError::Closed))
        );
        assert!(ui.save().is_err());
        assert_eq!(host.borrow().requests.len(), sent);
        let next = common::replacement(host);
        ui.replace_volume(common::volume(&next)).unwrap();
        assert_eq!(ui.document().draft().unwrap().contents, draft);
        assert!(ui.view().document_dirty);
        assert!(next.borrow().requests.is_empty());
        ui.save().unwrap();
        assert!(ui.view().saving);
    });
}

#[test]
fn sheets_recovers_the_open_table_during_a_handover() {
    for held in [1, 2] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            host.borrow_mut().seed_named(2, b"next.csv", b"a;b\n3;4\n");
            table(host, ui, b"first.csv");
            for object in [1, 2] {
                if object == 2 {
                    ui.open(object).unwrap();
                }
                activate(ui, SemanticId::DocumentMenu);
                activate(ui, SemanticId::OpenInSheets);
                let notice = ui.take_handover().unwrap();
                ui.handed_over(notice, true).unwrap();
            }
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            ui.sheets_holds(0, common::EPOCH);
            ui.sheets_holds(3 - held, common::EPOCH - 1);
            assert!(grants(&next).is_empty());
            ui.sheets_holds(held, common::EPOCH);
            ui.sheets_holds(held, common::EPOCH);
            assert_eq!(grants(&next), [(held, 1, 0, 1)]);
            assert_eq!(ui.take_handover().unwrap().object, held);
        });
    }
}

#[test]
fn deleting_the_first_table_keeps_the_second_eligible_during_another_handover() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut()
            .seed_named(2, b"second.csv", b"a;b\n3;4\n");
        host.borrow_mut().seed_named(3, b"third.csv", b"a;b\n5;6\n");
        table(host, ui, b"first.csv");
        for object in [1, 2, 3] {
            if object == 3 {
                ui.open(1).unwrap();
                activate(ui, SemanticId::DocumentMenu);
                activate(ui, SemanticId::DeleteDocument);
                assert_eq!(ui.view().status, Status::Deleted);
            }
            if object != 1 {
                ui.open(object).unwrap();
            }
            activate(ui, SemanticId::DocumentMenu);
            activate(ui, SemanticId::OpenInSheets);
            let notice = ui.take_handover().unwrap();
            ui.handed_over(notice, true).unwrap();
        }
        let next = common::replacement(host);
        ui.replace_volume(common::volume(&next)).unwrap();
        ui.sheets_holds(1, common::EPOCH);
        assert!(grants(&next).is_empty());
        ui.sheets_holds(2, common::EPOCH);
        assert_eq!(grants(&next), [(2, 1, 0, 1)]);
    });
}

#[test]
fn sheets_renewal_depends_on_the_result_of_deletion() {
    use nieuw_os_document_session::volume::Error as StorageError;
    for from_list in [true, false] {
        for failure in [
            None,
            Some(VolumeStatus::Stale),
            Some(VolumeStatus::Busy),
            Some(VolumeStatus::Unknown),
            Some(VolumeStatus::NotFound),
        ] {
            scenario(EditMode::ReadWrite, move |host, ui| {
                table(host, ui, b"cijfers.csv");
                activate(ui, SemanticId::DocumentMenu);
                activate(ui, SemanticId::OpenInSheets);
                let first = ui.take_handover().unwrap();
                ui.handed_over(first, true).unwrap();
                let mut sequence = 0;
                if from_list {
                    ui.refresh().unwrap();
                    let row = ui
                        .view()
                        .objects
                        .iter()
                        .position(|o| o.object == 1)
                        .unwrap();
                    while ui.view().focus != Focus::Object(row) {
                        send(ui, &mut sequence, key(PhysicalKey::Tab, false, false));
                    }
                } else {
                    ui.open(1).unwrap();
                    activate(ui, SemanticId::DocumentMenu);
                }
                if let Some(reason) = failure {
                    if reason == VolumeStatus::Stale {
                        host.borrow_mut()
                            .seed_named(1, b"cijfers.csv", b"a;b\n3;4\n");
                    } else if reason == VolumeStatus::NotFound {
                        host.borrow_mut().delete(1);
                    } else {
                        host.borrow_mut().refuse.push((wire::DELETE, 0, reason));
                    }
                }
                let result = if from_list {
                    ui.deliver(InputEnvelope {
                        epoch: INPUT_EPOCH,
                        sequence: sequence + 1,
                        generation: 1,
                        event: key(PhysicalKey::Delete, false, false),
                    })
                } else {
                    ui.activate_semantic(SemanticId::DeleteDocument, ui.view().generation)
                };
                match failure {
                    None => {
                        result.unwrap();
                        assert_eq!(ui.view().status, Status::Deleted);
                    }
                    Some(VolumeStatus::Stale) => {
                        assert_eq!(result, Err(Error::Storage(StorageError::Conflict)));
                        if from_list {
                            assert!(!host
                                .borrow()
                                .requests
                                .iter()
                                .any(|h| h.operation == wire::DELETE));
                        }
                    }
                    Some(VolumeStatus::NotFound) => {
                        assert!(
                            matches!(
                                result,
                                Err(Error::Storage(StorageError::NotFound { object: 1, .. }))
                            ),
                            "{result:?}"
                        );
                    }
                    Some(reason) => {
                        assert_eq!(result, Err(Error::Storage(StorageError::Service(reason))))
                    }
                }
                if failure == Some(VolumeStatus::Unknown) {
                    host.borrow_mut().delete(1);
                }
                let removed = matches!(
                    failure,
                    None | Some(VolumeStatus::Unknown | VolumeStatus::NotFound)
                );
                if removed {
                    host.borrow_mut().reuse(1, b"dagboek.txt", b"private");
                }
                let next = common::replacement(host);
                ui.replace_volume(common::volume(&next)).unwrap();
                if removed {
                    assert_eq!(grants(&next), []);
                    assert_eq!(ui.take_handover(), None);
                } else {
                    let revision = if failure == Some(VolumeStatus::Stale) {
                        2
                    } else {
                        1
                    };
                    assert_eq!(grants(&next), [(1, revision, 0, 1)]);
                    assert_eq!(
                        ui.take_handover(),
                        Some(Notice {
                            again: true,
                            revision,
                            ..first
                        })
                    );
                }
            });
        }
    }
}

#[test]
fn a_notice_that_is_not_sent_ends_the_right_and_a_busy_app_gets_none() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        let notice = ui.take_handover().unwrap();
        ui.handed_over(notice, false).unwrap();
        assert_eq!(ui.view().status, Status::SheetsClosed);
        assert!(ui.view().sheets && ui.view().contents.is_some());
        let last = *host.borrow().requests.last().unwrap();
        assert_eq!(
            (last.operation, last.count, last.revision),
            (wire::END_GRANT, 2, 1)
        );
    });
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        {
            let host = &mut *host.borrow_mut();
            for object in [2, 3] {
                host.seed(object, b"other");
                host.service.grant(0, object as usize, 1, true).unwrap();
            }
        }
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        assert_eq!(ui.view().status, Status::SheetsSaving);
        assert_eq!(ui.take_handover(), None);
        assert!(ui.view().sheets && ui.view().contents.is_some());
    });
}

#[test]
fn unsaved_text_and_an_ended_app_give_no_notice_and_files_keeps_its_library() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        ui.insert("3").unwrap();
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        assert_eq!(ui.view().status, Status::NeedsSave);
        assert!(grants(host).is_empty() && ui.view().document_dirty);
    });
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        {
            let host = &mut *host.borrow_mut();
            // Init tells the service that Sheets ended.
            let end = wire::Header::new(wire::END_GRANT, 1, EPOCH, PER_DOMAIN as u64);
            let end = wire::encode(&end, &[]);
            let answer = host.service.handle(1, &end, &mut host.disk);
            assert_eq!(wire::header(&answer).status, VolumeStatus::Ok as i32);
        }
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        assert_eq!(ui.view().status, Status::SheetsClosed);
        assert!(ui.view().sheets, "it can be opened again");
        assert_eq!(ui.take_handover(), None);
        assert!(ui.view().list_loaded && ui.view().contents.is_some());
    });
}

#[test]
fn another_file_a_read_only_one_and_an_image_without_sheets() {
    scenario(EditMode::ReadWrite, |host, ui| {
        for (name, offered) in [
            (&b"cijfers.txt"[..], false),
            (b".csv", false),
            ("\u{e9}csv".as_bytes(), false),
            (b"a.csv", true),
        ] {
            table(host, ui, name);
            activate(ui, SemanticId::DocumentMenu);
            let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
            let has = |id| nodes[..count].iter().any(|n| n.id == id);
            assert_eq!(has(SemanticId::OpenInSheets), offered);
            assert_eq!(has(SemanticId::DocumentTool), !offered);
            activate(ui, SemanticId::CancelDocumentMenu);
            ui.request_back().unwrap();
        }
    });
    scenario(EditMode::ReadOnly, |host, ui| {
        table(host, ui, b"cijfers.csv");
        activate(ui, SemanticId::DocumentMenu);
        assert!(entry(ui.view()).is_none());
    });
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"cijfers.csv");
        activate(ui, SemanticId::DocumentMenu);
        assert_eq!(entry(ui.view()), Some(true));
        let protected = View {
            protected: true,
            ..ui.view()
        };
        assert!(entry(protected).is_none());
        // Without a saved version there is nothing to open.
        let unsaved = View {
            revision: 0,
            ..ui.view()
        };
        assert_eq!(entry(unsaved), Some(false));
    });
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(1, b"cijfers.csv", b"1");
        ui.refresh().unwrap();
        ui.open(1).unwrap();
        activate(ui, SemanticId::DocumentMenu);
        assert!(ui
            .activate_semantic(SemanticId::OpenInSheets, ui.view().generation)
            .is_err());
    });
}

/// What must be the same after a copy that could not be made.
fn opened(ui: &Controller<'_, Port>) -> (Vec<u8>, String, u64, bool, Screen, usize) {
    let v = ui.view();
    let text = v.contents.unwrap().into();
    (
        v.title.into(),
        text,
        v.revision,
        v.document_dirty,
        v.screen,
        v.caret,
    )
}
fn finish(ui: &mut Controller<'_, Port>) -> Result<(), Error> {
    while ui.view().saving {
        ui.advance_save()?;
    }
    Ok(())
}
fn duplicate(ui: &mut Controller<'_, Port>) -> Result<(), Error> {
    activate(ui, SemanticId::DocumentMenu);
    ui.activate_semantic(SemanticId::DuplicateDocument, ui.view().generation)?;
    finish(ui)
}
fn stat(host: &Rc<RefCell<Host>>, object: usize) -> volume_core::table::Entry {
    host.borrow_mut().recover().entries[object]
}

#[test]
fn a_duplicate_has_the_text_name_and_groups_and_leaves_the_first_alone() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.begin_organize().unwrap();
        ui.set_form_value("Reizen").unwrap();
        ui.confirm_form().unwrap();
        let before = stat(host, 0);
        assert_eq!(before.collection, 1);
        // Down from Save, by the keyboard alone.
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        for _ in 0..3 {
            send(ui, &mut sequence, key(PhysicalKey::Down, false, false));
        }
        assert_eq!(ui.view().document_menu.unwrap().selected, 5);
        send(ui, &mut sequence, key(PhysicalKey::Enter, false, false));
        assert!(ui.view().saving);
        finish(ui).unwrap();
        let name = format!("Document{}", UI.conflict_copy());
        assert_eq!(ui.view().title, name.as_bytes());
        assert!(matches!(ui.view().status, Status::Saved { .. }));
        assert!(!ui.view().document_dirty);
        let copy = stat(host, 1);
        assert_eq!((copy.collection, copy.present), (1, true));
        assert_eq!(ui.view().revision, copy.current.revision.max(copy.revision));
        assert!(stat(host, 0) == before);
        let first = host.borrow_mut().bytes(0);
        assert_eq!(host.borrow_mut().bytes(1), first);

        // The copy is an ordinary file, and the pointer makes another one.
        ui.insert("x").unwrap();
        ui.save().unwrap();
        finish(ui).unwrap();
        send(ui, &mut sequence, key(PhysicalKey::Menu, false, false));
        let item = ui.view().document_menu.unwrap().item(5);
        click(ui, &mut sequence, item);
        finish(ui).unwrap();
        let second = host.borrow_mut().bytes(1);
        assert_eq!(host.borrow_mut().bytes(2), second);
    });
}

#[test]
fn a_duplicate_waits_for_unsaved_text_and_needs_a_stored_file() {
    scenario(EditMode::ReadWrite, |host, ui| {
        ui.insert("x").unwrap();
        let before = opened(ui);
        let requests = host.borrow().requests.len();
        duplicate(ui).unwrap();
        assert_eq!(ui.view().status, Status::NeedsSave);
        assert_eq!(opened(ui), before);
        assert_eq!(host.borrow().requests.len(), requests);
    });
    scenario(EditMode::ReadWrite, |_, ui| {
        ui.create().unwrap();
        assert_eq!(duplicate(ui), Err(Error::InvalidInput));
    });
    scenario(EditMode::ReadOnly, |_, ui| {
        assert_eq!(duplicate(ui), Err(Error::InvalidInput));
    });
}

#[test]
fn a_copy_without_room_leaves_the_open_file_as_it_was() {
    use nieuw_os_document_session::volume::Error as StorageError;
    use volume_core::{wire, Status as V};
    type Prepare = fn(&mut Host);
    let cases: [(Prepare, Error); 5] = [
        (
            |host| (1..8).for_each(|object| host.seed(object, b"vol")),
            Error::NoFreeObject,
        ),
        (
            // The 40 chunks of this domain, with the one of the open file.
            |host| {
                host.seed(1, &[b'a'; 65_536]);
                host.seed(2, &[b'a'; 65_536]);
                host.seed(3, &[b'a'; 7 * 4096]);
            },
            Error::Storage(StorageError::Service(V::Quota)),
        ),
        (
            |host| host.refuse.push((wire::BEGIN, 0, V::Full)),
            Error::Storage(StorageError::Service(V::Full)),
        ),
        (
            |host| host.refuse.push((wire::APPEND, 0, V::Full)),
            Error::Storage(StorageError::Service(V::Full)),
        ),
        (
            |host| host.refuse.push((wire::COMMIT, 0, V::Stale)),
            Error::Storage(StorageError::Conflict),
        ),
    ];
    for (prepare, error) in cases {
        scenario(EditMode::ReadWrite, move |host, ui| {
            send(ui, &mut 0, key(PhysicalKey::End, false, false));
            prepare(&mut host.borrow_mut());
            let before = opened(ui);
            let table = host.borrow_mut().recover();
            assert_eq!(duplicate(ui), Err(error));
            assert_eq!(ui.view().status, Status::Failed(error));
            assert_eq!(opened(ui), before);
            // On the text, or where the menu was opened if no save started.
            let focus = ui.view().focus;
            assert!(matches!(focus, Focus::Document | Focus::ContextMenu));
            assert!(host.borrow_mut().recover().entries == table.entries);
            // It is still a file that can be changed and saved.
            host.borrow_mut().refuse.clear();
            ui.insert(
                "
",
            )
            .unwrap();
            assert!(ui.view().can_save && ui.view().document_dirty);
        });
    }
}

#[test]
fn a_cancelled_copy_leaves_the_open_file_as_it_was() {
    scenario(EditMode::ReadWrite, |host, ui| {
        let before = opened(ui);
        send(ui, &mut 0, key(PhysicalKey::Menu, false, false));
        activate(ui, SemanticId::DuplicateDocument);
        assert!(ui.view().saving);
        activate(ui, SemanticId::Save);
        assert_eq!(ui.view().status, Status::Cancelled);
        assert_eq!(opened(ui), before);
        assert!(!stat(host, 1).present);
        ui.insert("x").unwrap();
        ui.save().unwrap();
        finish(ui).unwrap();
        assert_eq!(host.borrow_mut().bytes(0)[0], b'x');
    });
}

#[test]
fn a_copy_with_a_lost_answer_stays_an_unsaved_draft() {
    use nieuw_os_document_session::volume::Error as StorageError;
    scenario(EditMode::ReadWrite, |host, ui| {
        let first = stat(host, 0);
        let text = ui.view().contents.unwrap().to_owned();
        host.borrow_mut().drop_commit = true;
        assert!(duplicate(ui).is_err());
        assert_eq!(
            ui.view().status,
            Status::Failed(Error::Storage(StorageError::Uncertain))
        );
        let name = format!("Document{}", UI.conflict_copy());
        assert_eq!(ui.view().title, name.as_bytes());
        assert_eq!(ui.view().contents, Some(text.as_str()));
        assert!(ui.view().document_dirty && !ui.view().can_save);
        assert!(stat(host, 0) == first);
        // Nothing more is asked of the storage in this session.
        let requests = host.borrow().requests.len();
        assert!(ui.save().is_err() && ui.cancel_save().is_err());
        assert_eq!(ui.view().title, name.as_bytes());
        // Closing asks first, as for every text that may not be stored.
        ui.request_app_close().unwrap();
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
        assert!(!ui.app_close_ready());
        activate(ui, SemanticId::KeepEditing);
        assert!(!ui.app_close_ready());
        assert_eq!(ui.view().title, name.as_bytes());
        ui.request_app_close().unwrap();
        activate(ui, SemanticId::Discard);
        assert!(ui.app_close_ready());
        assert_eq!(host.borrow().requests.len(), requests);
        assert!(stat(host, 0) == first);
    });
}

#[test]
fn edits_to_a_recovered_copy_survive_a_later_save_failure() {
    use nieuw_os_document_session::volume::Error as StorageError;
    for committed in [true, false] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            let first = stat(host, 0);
            if committed {
                host.borrow_mut().drop_commit = true;
                assert!(duplicate(ui).is_err());
            } else {
                activate(ui, SemanticId::DocumentMenu);
                activate(ui, SemanticId::DuplicateDocument);
                assert!(ui.view().saving);
                ui.volume_ended();
            }
            let next = common::replacement(host);
            ui.replace_volume(common::volume(&next)).unwrap();
            assert_eq!(stat(&next, 1).present, committed);
            assert_eq!(ui.view().document_dirty, !committed);
            ui.insert("new").unwrap();
            let edited = opened(ui);
            assert!(ui.view().document_dirty);
            next.borrow_mut()
                .refuse
                .push((wire::BEGIN, 0, VolumeStatus::Full));
            assert_eq!(
                ui.save(),
                Err(Error::Storage(StorageError::Service(VolumeStatus::Full)))
            );
            assert_eq!(opened(ui), edited);
            next.borrow_mut().refuse.clear();
            ui.save().unwrap();
            finish(ui).unwrap();
            assert_eq!(next.borrow_mut().bytes(1), edited.1.as_bytes());
            assert!(stat(&next, 0) == first);
        });
    }
}

#[test]
fn a_stored_copy_without_its_groups_is_called_saved() {
    use nieuw_os_document_session::volume::Error as StorageError;
    for lost in [false, true] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            ui.begin_organize().unwrap();
            ui.set_form_value("Reizen").unwrap();
            ui.confirm_form().unwrap();
            let first = stat(host, 0);
            if lost {
                host.borrow_mut().drop_meta = true;
            } else {
                let refused = (wire::META, 0, VolumeStatus::Io);
                host.borrow_mut().refuse.push(refused);
            }
            duplicate(ui).unwrap();
            assert_eq!(ui.view().status, Status::CopySavedAssignmentFailed);
            let name = format!("Document{}", UI.conflict_copy());
            assert_eq!(ui.view().title, name.as_bytes());
            assert!(!ui.view().document_dirty && !ui.view().saving);
            assert!(stat(host, 0) == first);
            assert!(stat(host, 1).present);
            // Without an answer the change can have been made.
            assert_eq!(stat(host, 1).collection, u8::from(lost));
            let text = host.borrow_mut().bytes(0);
            assert_eq!(host.borrow_mut().bytes(1), text);
            if !lost {
                ui.request_app_close().unwrap();
                assert!(ui.app_close_ready());
                return;
            }
            // The copy stays stored, whatever the person does next.
            assert!(ui.save().is_err());
            assert_eq!(ui.view().status, Status::CopySavedAssignmentFailed);
            let closed = Status::Failed(Error::Storage(StorageError::Closed));
            ui.insert("x").unwrap();
            assert_eq!(ui.view().status, closed);
            assert!(ui.save().is_err());
            assert_eq!(ui.view().status, closed);
            send(ui, &mut 0, key(PhysicalKey::Backspace, false, false));
            assert_eq!(ui.view().status, Status::CopySavedAssignmentFailed);
            ui.request_app_close().unwrap();
            assert_eq!(ui.view().screen, Screen::ConfirmClose);
            assert_eq!(ui.view().status, Status::CopySavedAssignmentFailed);
            assert!(!ui.app_close_ready());
            activate(ui, SemanticId::Discard);
            assert!(ui.app_close_ready());
        });
    }
}

#[test]
fn the_mark_of_a_copy_stands_before_the_extension_and_counts_on() {
    // The mark, and the mark with a number.
    fn mark(number: u32) -> String {
        match number {
            1 => UI.conflict_copy().into(),
            _ => format!(
                "{} {number})",
                UI.conflict_copy().strip_suffix(')').unwrap()
            ),
        }
    }
    let long = "\u{20ac}".repeat(9) + "x.csv";
    assert_eq!(long.len(), volume_core::NAME);
    // Only whole characters before the mark go.
    let cut = |number| {
        let room = volume_core::NAME - ".csv".len() - mark(number).len();
        "\u{20ac}".repeat(room / 3)
    };
    let cases = [
        ("budget.csv", ["budget".to_owned(), "budget".into()], ".csv"),
        ("budget", ["budget".into(), "budget".into()], ""),
        (".profile", [".profile".into(), ".profile".into()], ""),
        ("Mr. Smith", ["Mr. Smith".into(), "Mr. Smith".into()], ""),
        ("End.", ["End.".into(), "End.".into()], ""),
        (&long, [cut(1), cut(2)], ".csv"),
    ];
    for (name, stems, extension) in cases {
        let (name, extension) = (name.to_owned(), extension.to_owned());
        scenario(EditMode::ReadWrite, move |host, ui| {
            host.borrow_mut().seed_named(1, name.as_bytes(), b"a;b");
            for (stem, number) in stems.iter().zip(1..) {
                ui.open(1).unwrap();
                duplicate(ui).unwrap();
                let copy = format!("{stem}{}{extension}", mark(number));
                assert_eq!(std::str::from_utf8(ui.view().title), Ok(copy.as_str()));
            }
        });
    }
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(1, b"budget.csv", b"a;b");
        for number in 1..=6 {
            ui.open(1).unwrap();
            duplicate(ui).unwrap();
            let copy = format!("budget{}.csv", mark(number));
            assert_eq!(ui.view().title, copy.as_bytes());
        }
    });
    // A copy of a copy counts on; what only looks like a mark stays.
    let marked = |number| format!("budget{}.csv", mark(number));
    let bare = UI.conflict_copy().trim_start();
    let open = UI.conflict_copy().strip_suffix(')').unwrap();
    let one = mark(1);
    for (name, copy) in [
        (marked(1), marked(2)),
        (marked(2), marked(1)),
        (marked(12), marked(1)),
        (format!("Trip{one}"), format!("Trip{}", mark(2))),
        (format!("{bare} list.txt"), format!("{bare} list{one}.txt")),
        (format!("a{bare}.txt"), format!("a{bare}{one}.txt")),
        (format!("{one}.txt"), format!("{one}{one}.txt")),
        (format!("a{open} x).txt"), format!("a{open} x){one}.txt")),
        (format!("a{open}2).txt"), format!("a{open}2){one}.txt")),
        (format!("a{open} ).txt"), format!("a{open} ){one}.txt")),
    ] {
        scenario(EditMode::ReadWrite, move |host, ui| {
            host.borrow_mut().seed_named(1, name.as_bytes(), b"a;b");
            ui.open(1).unwrap();
            duplicate(ui).unwrap();
            assert_eq!(std::str::from_utf8(ui.view().title), Ok(copy.as_str()));
        });
    }
}

#[test]
fn a_copy_of_a_table_opens_in_sheets_too() {
    scenario(EditMode::ReadWrite, |host, ui| {
        table(host, ui, b"budget.csv");
        duplicate(ui).unwrap();
        activate(ui, SemanticId::DocumentMenu);
        assert_eq!(entry(ui.view()), Some(true));
        activate(ui, SemanticId::OpenInSheets);
        let notice = ui.take_handover().unwrap();
        ui.handed_over(notice, true).unwrap();
        assert_eq!(ui.view().status, Status::OpenedInSheets);
        assert_eq!(grants(host)[0].0, 2);
    });
}

#[test]
fn modified_enter_does_not_confirm_the_selected_delete_action() {
    use PhysicalKey::*;
    scenario(EditMode::ReadWrite, |host, ui| {
        let mut sequence = 0;
        for code in [Menu, End, Up] {
            send(ui, &mut sequence, key(code, false, false));
        }
        let before = state(ui);
        let sends = host.borrow().sends;
        assert_eq!(ui.view().document_menu.unwrap().selected, 4);
        for code in [Enter, KeypadEnter] {
            for modifiers in [
                KeyboardModifiers {
                    left_control: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    left_shift: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    left_alt: true,
                    ..Default::default()
                },
                KeyboardModifiers {
                    left_super: true,
                    ..Default::default()
                },
            ] {
                send(
                    ui,
                    &mut sequence,
                    Event::Key(KeyboardEvent {
                        key: code,
                        action: KeyAction::Press,
                        modifiers,
                    }),
                );
                send(ui, &mut sequence, key_action(code, KeyAction::Release));
                assert_eq!(host.borrow().sends, sends);
                assert_eq!(state(ui), before);
                assert_eq!(ui.view().document_menu.unwrap().selected, 4);
            }
        }
        send(ui, &mut sequence, key(Enter, false, false));
        assert!(ui.view().document_menu.is_none());
        assert!(host.borrow().sends > sends);
    });
}

#[test]
fn releasing_a_table_leaves_the_next_table_reachable_from_the_list_start() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(0, b"first.csv", b"a;b\n1;2\n");
        host.borrow_mut().seed_named(1, b"next.csv", b"a;b\n3;4\n");
        ui.offer_sheets();
        ui.refresh().unwrap();
        ui.open(0).unwrap();
        activate(ui, SemanticId::DocumentMenu);
        activate(ui, SemanticId::OpenInSheets);
        let notice = ui.take_handover().unwrap();
        ui.handed_over(notice, true).unwrap();
        assert_eq!(ui.view().focus, Focus::New);
        let mut seq = 0;
        for _ in 0..5 {
            send(ui, &mut seq, key(PhysicalKey::Tab, false, false));
        }
        assert_eq!(ui.view().focus, Focus::Object(1));
        send(ui, &mut seq, key(PhysicalKey::Enter, false, false));
        assert_eq!(ui.document().draft().unwrap().object, 1);
        assert_eq!(ui.view().contents, Some("a;b\n3;4\n"));
        assert!(!ui.view().document_dirty);
    });
}

fn node(ui: &Controller<'_, Port>, id: SemanticId) -> Option<Rect> {
    let mut nodes = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let count = Frame::new(ui.view()).semantics(&mut nodes).unwrap();
    nodes[..count]
        .iter()
        .find(|node| node.id == id)
        .map(|node| node.bounds)
}

#[test]
fn a_click_hits_the_enlarged_controls_where_they_are_drawn() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed(0, b"Een ander document");
        let mut sequence = 0;
        /// The stop for the current version, after the two the storage keeps.
        const CURRENT: usize = 3;
        let mut least = 0;
        for (width, height) in [(640, 480), (890, 510), (1280, 676)] {
            ui.resize(Viewport::new(width, height, Scale::Percent100, 2).unwrap())
                .unwrap();
            for percent in [100, 125, 150, 200] {
                ui.system_look(false, false, percent).unwrap();
                ui.open(0).unwrap();
                ui.begin_history().unwrap();
                let at = format!("{width}x{height} {percent}%");
                assert_eq!(ui.view().workspace.selected_history(), 1, "{at}");
                let current = node(ui, SemanticId::HistoryVersion(CURRENT)).unwrap();
                click(ui, &mut sequence, current);
                assert_eq!(ui.view().workspace.selected_history(), CURRENT, "{at}");
                let back = node(ui, SemanticId::FormCancel).unwrap();
                if percent == 100 {
                    least = back.height;
                }
                assert_eq!(back.height > least, percent > 100, "{at}");
                click(ui, &mut sequence, back);
                assert_eq!(ui.view().screen, Screen::Editor, "{at}");
            }
        }
    });
}

#[test]
fn a_document_without_a_project_never_renames_one_that_exists() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed(1, b"Tweede document");
        ui.begin_organize().unwrap();
        assert!(node(ui, SemanticId::CollectionSlot(0)).is_some());
        assert_eq!(node(ui, SemanticId::CollectionSlot(1)), None);
        assert_eq!(ui.select_collection(1), Err(Error::InvalidInput));
        ui.set_form_value("Reis").unwrap();
        ui.confirm_form().unwrap();

        ui.open(1).unwrap();
        ui.begin_organize().unwrap();
        assert_eq!(ui.view().workspace.selected_collection(), 1);
        assert_eq!(node(ui, SemanticId::CollectionSlot(2)), None);
        let mut sequence = 0;
        // Up and Down pass over the places that are not offered.
        for expected in [0, 1, 0] {
            send(ui, &mut sequence, key(PhysicalKey::Down, false, false));
            assert_eq!(ui.view().workspace.selected_collection(), expected);
        }
        ui.select_collection(1).unwrap();
        ui.set_form_value("Werk").unwrap();
        ui.confirm_form().unwrap();
        let table = host.borrow_mut().recover();
        assert_eq!(table.collections.iter().filter(|c| c.present).count(), 2);
        assert_eq!(table.collections[0].name(), b"Reis");
        assert_eq!(
            (table.entries[0].collection, table.entries[1].collection),
            (1, 2)
        );
    });
}

#[test]
fn with_every_project_in_use_a_choice_comes_before_a_name() {
    scenario(EditMode::ReadWrite, |host, ui| {
        for (at, name) in ["Een", "Twee", "Drie", "Vier"].into_iter().enumerate() {
            host.borrow_mut().seed(at as u64 + 1, b"Tekst");
            ui.open(at as u64).unwrap();
            ui.begin_organize().unwrap();
            assert_eq!(ui.view().focus, Focus::FormInput);
            ui.set_form_value(name).unwrap();
            ui.confirm_form().unwrap();
        }
        ui.open(4).unwrap();
        ui.begin_organize().unwrap();
        assert_eq!(ui.view().focus, Focus::CollectionSlot(0));
        let enabled = |ui: &Controller<'_, Port>, control| {
            let mut found = None;
            ui.workspace_controls(|focus, _, enabled| {
                if focus == control {
                    found = Some(enabled);
                }
            });
            found
        };
        // No project is chosen, so there is no name to change and nothing to save.
        assert_eq!(ui.view().workspace.form(), "");
        assert_eq!(enabled(ui, Focus::FormInput), Some(false));
        assert_eq!(enabled(ui, Focus::FormConfirm), Some(false));
        let mut sequence = 0;
        for _ in 0..12 {
            send(ui, &mut sequence, key(PhysicalKey::Tab, false, false));
            assert_ne!(ui.view().focus, Focus::FormInput);
        }
        assert!(ui.confirm_form().is_err());
        ui.set_form_value("Vijf").unwrap();
        assert!(ui.confirm_form().is_err());
        activate(ui, SemanticId::CollectionSlot(1));
        assert_eq!(ui.view().workspace.form(), "Twee");
        assert_eq!(enabled(ui, Focus::FormInput), Some(true));
        ui.confirm_form().unwrap();
        assert_eq!(ui.view().screen, Screen::Editor);
    });
}

#[test]
fn alt_h_on_a_row_shows_its_versions_in_half_a_screen_too() {
    for width in [640, 1280] {
        scenario(EditMode::ReadWrite, move |_, ui| {
            ui.request_back().unwrap();
            ui.resize(Viewport::new(width, 676, Scale::Percent100, 2).unwrap())
                .unwrap();
            let mut sequence = 0;
            for _ in 0..8 {
                if ui.view().focus == Focus::Object(0) {
                    break;
                }
                send(ui, &mut sequence, key(PhysicalKey::Tab, false, false));
            }
            send(
                ui,
                &mut sequence,
                Event::Key(KeyboardEvent {
                    key: PhysicalKey::H,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers {
                        left_alt: true,
                        ..Default::default()
                    },
                }),
            );
            assert_eq!(ui.view().screen, Screen::History, "{width}");
        });
    }
}

#[test]
fn a_new_name_that_is_not_saved_is_why_no_project_can_be_chosen() {
    scenario(EditMode::ReadWrite, |_, ui| {
        let mut sequence = 0;
        ui.begin_rename().unwrap();
        ui.set_form_value("Nieuwe naam").unwrap();
        ui.confirm_form().unwrap();
        send(ui, &mut sequence, key(PhysicalKey::G, false, true));
        let view = ui.view();
        assert_eq!(
            (view.screen, view.status),
            (Screen::Editor, Status::NeedsSave)
        );
        assert!(Frame::new(view).displayed_status_text().starts_with("Save"));
    });
}

#[test]
fn larger_text_behind_another_page_keeps_the_caret_in_view() {
    scenario(EditMode::ReadWrite, |host, ui| {
        let lines = "Een lange echte regel met nog veel meer woorden erin\n".repeat(60);
        host.borrow_mut().seed(0, lines.as_bytes());
        ui.refresh().unwrap();
        ui.open(0).unwrap();
        let mut sequence = 0;
        for (width, height) in [(640, 480), (890, 510), (1280, 676)] {
            for percent in [125, 150, 200] {
                ui.resize(Viewport::new(width, height, Scale::Percent100, 2).unwrap())
                    .unwrap();
                ui.system_look(false, false, 100).unwrap();
                send(ui, &mut sequence, key(PhysicalKey::End, false, true));
                ui.begin_rename().unwrap();
                ui.system_look(false, false, percent).unwrap();
                send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
                let view = ui.view();
                assert_eq!((view.screen, view.caret), (Screen::Editor, lines.len()));
                let layout = Layout::for_screen(view.viewport, Screen::Editor);
                let row = layout.text_metrics().position(&lines, view.caret).row;
                assert!(
                    (view.scroll..view.scroll + layout.rows()).contains(&row),
                    "{width}x{height} {percent}%: {row} from {}",
                    view.scroll
                );
            }
        }
    });
}

fn offered(ui: &mut Controller<'_, Port>) -> Vec<String> {
    let mut names = Vec::new();
    ui.offer_names(&mut |name| {
        // As the list for the desktop does.
        let taken = names.len() < 6 && name != "nee";
        if taken {
            names.push(name.to_string());
        }
        taken
    });
    names
}

#[test]
fn the_desktop_gets_the_last_changed_names_and_no_project_or_unreadable_document() {
    scenario(EditMode::ReadWrite, |host, ui| {
        {
            let mut host = host.borrow_mut();
            host.seed_named(0, b"nul", b"x");
            for (object, name) in [(3, "drie"), (1, "een"), (2, "nee"), (4, "vier")] {
                host.seed_named(object, name.as_bytes(), b"tekst");
            }
            host.seed_named(5, b"project", b"BYUF\r\n\x1a\nrest");
            host.seed_named(6, b"leeg", b"");
            host.seed_named(3, b"drie", b"weer");
        }
        assert_eq!(offered(ui), ["drie", "leeg", "vier", "een", "nul"]);
        // The first two reads of a start fail: only those documents are left out.
        host.borrow_mut()
            .refuse
            .extend([(wire::READ, 0, VolumeStatus::Io); 1]);
        assert!(offered(ui).is_empty(), "every read fails");
        host.borrow_mut().refuse.clear();
        host.borrow_mut().deny_list = true;
        assert!(offered(ui).is_empty());
        assert_eq!(ui.open_offered(1), None);
    });
}

#[test]
fn a_name_on_the_desktop_opens_that_document_and_never_another_one() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(1, b"een", b"eerste");
        host.borrow_mut().seed_named(2, b"twee", b"tweede");
        assert_eq!(ui.open_offered(1), None, "nothing was offered yet");
        assert_eq!(offered(ui), ["twee", "een", "Document"]);
        for line in [0, 4, 9, usize::MAX] {
            assert_eq!(ui.open_offered(line), None);
        }
        assert_eq!(ui.open_offered(2), Some(true));
        assert_eq!(ui.view().contents, Some("eerste"));
        // A newer version is still the same document.
        host.borrow_mut().seed_named(2, b"twee", b"nieuwer");
        ui.begin_history().unwrap();
        assert_eq!(ui.open_offered(1), Some(true));
        let view = ui.view();
        assert_eq!(
            (view.screen, view.contents),
            (Screen::Editor, Some("nieuwer"))
        );
        // Another document in its place is not.
        host.borrow_mut().delete(1);
        assert_eq!(ui.open_offered(2), None);
        host.borrow_mut().reuse(1, b"ander", b"geheim");
        assert_eq!(ui.open_offered(2), None);
        assert_eq!(ui.view().contents, Some("nieuwer"));
    });
}

#[test]
fn unsaved_text_and_an_open_question_come_before_a_name_on_the_desktop() {
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed_named(1, b"een", b"eerste");
        assert_eq!(offered(ui), ["een", "Document"]);
        ui.begin_rename().unwrap();
        ui.set_form_value("half").unwrap();
        assert_eq!(ui.open_offered(1), Some(false));
        assert_eq!(
            (ui.view().screen, ui.view().workspace.form()),
            (Screen::Rename, "half")
        );
        let mut sequence = 0;
        send(ui, &mut sequence, key(PhysicalKey::Escape, false, false));
        ui.insert("mijn ").unwrap();
        assert_eq!(ui.open_offered(1), Some(false));
        let view = ui.view();
        assert_eq!(
            (view.screen, view.status),
            (Screen::Editor, Status::NeedsSave)
        );
        assert!(view.document_dirty && view.contents.unwrap().contains("mijn "));
        ui.request_back().unwrap();
        assert_eq!(ui.open_offered(1), Some(false));
        assert_eq!(ui.view().screen, Screen::ConfirmClose);
    });
}

#[test]
fn both_lines_below_a_text_follow_the_text_size() {
    use nieuw_os_graphics::{probe, Font, Size, Weight};
    scenario(EditMode::ReadWrite, |host, ui| {
        host.borrow_mut().seed(0, b"ab\ncd");
        for (width, height, scale) in [
            (890, 510, Scale::Percent100),
            (1280, 676, Scale::Percent100),
            (1920, 1032, Scale::Percent200),
        ] {
            ui.resize(Viewport::new(width, height, scale, 2).unwrap())
                .unwrap();
            for percent in [100, 125, 150, 200] {
                ui.system_look(false, false, percent).unwrap();
                ui.open(0).unwrap();
                let at = format!("{width}x{height} {percent}%");
                let frame = Frame::for_files(ui.view());
                let mut tile = [0; TILE_PIXELS];
                let texts = probe::record(|| {
                    for rect in frame.tiles() {
                        frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                    }
                });
                let find = |part: &str| texts.iter().find(|t| t.text.contains(part)).unwrap();
                let message = find(frame.displayed_status_text());
                // Without room for both, the message alone is large.
                let place = texts.iter().find(|t| t.text.contains(UI.editor_column()));
                assert_eq!(place.is_some(), percent < 200 || width == 1280, "{at}");
                assert!(place.is_none_or(|place| !message.ink.intersects(place.ink)));
                for (text, size) in [(Some(message), Size::Body), (place, Size::Small)] {
                    let Some(text) = text else { continue };
                    assert_eq!(text.lost, 0, "{at}");
                    let font = Font::new(size, Weight::Regular, scale.factor() == 2);
                    assert_eq!(text.font.em(), font.percent(percent).em(), "{at}");
                }
            }
        }
    });
}
