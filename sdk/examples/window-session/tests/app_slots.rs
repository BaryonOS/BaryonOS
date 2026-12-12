//! Host contracts for manifest-driven native app records and owned surfaces.
//! These tests do not claim that an app's native service workflow is complete.
use nieuw_os_graphics::Rect;
use nieuw_os_surface_protocol::Rectangle;
use nieuw_os_window_session::{
    apps::MAX_APPS,
    boot::{AppEnd, Bootstrap},
    scene::{sem1, Damage, Invalid, Scene, MAX_PIXELS},
};
use ui_core::{
    semantics::{Node, Role, States},
    KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey,
};

const DISPLAYS: [(u32, u32, u32); 5] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
    (1920, 1080, 2),
];

fn startup(count: usize, legacy: bool) -> [u64; 128] {
    let mut words = [0; 128];
    for (offset, value) in [
        (32, u64::from_le_bytes(*b"WINCOMP1")),
        (40, 1),
        (80, 1),
        (88, 1),
        (120, 2),
        (128, 3),
        (136, 1),
        (144, if legacy { 0 } else { count as u64 }),
    ] {
        words[offset / 8] = value;
    }
    for (index, offset) in [48, 56, 64, 72, 96, 104, 112].into_iter().enumerate() {
        words[offset / 8] = (1 << 32) | (index as u64 + 1);
    }
    for index in 0..count {
        let at = (160 + index * 64) / 8;
        words[at..at + 6].copy_from_slice(&[
            index as u64 + 10,
            (1 << 32) | (index as u64 * 2 + 8),
            (1 << 32) | (index as u64 * 2 + 9),
            index as u64 + 100,
            index as u64 + 200,
            index as u64 + 1,
        ]);
    }
    words
}

#[test]
fn startup_decodes_the_legacy_page_and_every_bounded_active_record() {
    let legacy = Bootstrap::decode(&startup(2, true)).unwrap();
    assert_eq!(legacy.app_count, 2);
    assert_eq!(legacy.active_apps().len(), 2);
    for count in 2..=MAX_APPS {
        let boot = Bootstrap::decode(&startup(count, false)).unwrap();
        assert_eq!(boot.app_count, count);
        assert_eq!(boot.active_apps().len(), count);
        for (index, app) in boot.active_apps().iter().enumerate() {
            assert_eq!(app.pid, index as u64 + 10);
            assert_eq!(app.client, index as u64 + 1);
            assert_eq!(app.surface_epoch, index as u64 + 100);
            assert_eq!(app.input_epoch, index as u64 + 200);
        }
        assert!(boot.ready(1).is_ok());
        assert!(boot.ready(0).is_err());
    }
}

#[test]
fn replacement_boot_accepts_recorded_app_ends_without_reply_authority() {
    for count in 2..=MAX_APPS {
        for kind in [1, 2] {
            let mut words = startup(count, false);
            words[40 / 8] = 2;
            for index in 0..count {
                let at = (160 + index * 64) / 8;
                words[at + 1] = 0;
                words[at + 2] = 0;
                words[at + 6] = kind;
                let boot = Bootstrap::decode(&words).expect("recorded ended prefix");
                assert_eq!(boot.app_count, count);
                assert_eq!(boot.apps[index].pid, index as u64 + 10);
                assert_eq!(
                    boot.apps[index].ended,
                    Some(if kind == 1 {
                        AppEnd::Clean
                    } else {
                        AppEnd::Abnormal
                    })
                );
                for ended in &boot.apps[..=index] {
                    assert!(ended.surface_reply.is_none());
                    assert!(ended.input_reply.is_none());
                }
                for live in &boot.apps[index + 1..count] {
                    assert!(live.surface_reply.is_some());
                    assert!(live.input_reply.is_some());
                    assert!(live.ended.is_none());
                }
                assert!(boot.ready(1).is_ok());
            }
        }
    }
}

#[test]
fn ended_boot_records_reject_live_handles_invalid_kinds_and_first_boot() {
    let mut valid = startup(3, false);
    valid[40 / 8] = 2;
    valid[168 / 8] = 0;
    valid[176 / 8] = 0;
    valid[208 / 8] = 1;
    for (offset, value) in [
        (40, 1),
        (168, (1 << 32) | 8),
        (176, (1 << 32) | 9),
        (208, 0),
        (208, 3),
        (208, u64::MAX),
        (216, 1),
    ] {
        let mut words = valid;
        words[offset / 8] = value;
        assert!(Bootstrap::decode(&words).is_err(), "{offset}/{value}");
    }
    // Ended slots keep their immutable identity; they may not alias a peer.
    valid[224 / 8] = valid[160 / 8];
    assert!(Bootstrap::decode(&valid).is_err());
}

#[test]
fn startup_refuses_unbounded_counts_duplicate_authority_and_nonzero_reserved_words() {
    for count in [1, 9, u64::MAX] {
        let mut words = startup(2, false);
        words[144 / 8] = count;
        assert!(Bootstrap::decode(&words).is_err());
    }
    for count in 2..=MAX_APPS {
        let valid = startup(count, false);
        for offset in [152, 160 + count * 64, 1016] {
            let mut words = valid;
            words[offset / 8] = 1;
            assert!(
                Bootstrap::decode(&words).is_err(),
                "reserved {count}/{offset}"
            );
        }
        for index in 0..count {
            let at = 160 + index * 64;
            for (offset, value) in [
                (0, 0),
                (0, valid[128 / 8]),
                (8, 0),
                (8, (1 << 32) | 256),
                (8, valid[48 / 8]),
                (16, valid[(at + 8) / 8]),
                (24, 0),
                (32, 0),
                (40, 0),
                (48, 1),
                (56, 1),
            ] {
                let mut words = valid;
                words[(at + offset) / 8] = value;
                assert!(
                    Bootstrap::decode(&words).is_err(),
                    "record {index}, field {offset}"
                );
            }
            if index > 0 {
                for offset in [0, 8, 16, 40] {
                    let mut words = valid;
                    words[(at + offset) / 8] = valid[(160 + offset) / 8];
                    assert!(
                        Bootstrap::decode(&words).is_err(),
                        "duplicate {index}/{offset}"
                    );
                }
            }
        }
    }
    let mut legacy = startup(3, false);
    legacy[144 / 8] = 0;
    assert!(
        Bootstrap::decode(&legacy).is_err(),
        "legacy never accepts a hidden third record"
    );
}

fn key(physical: PhysicalKey, shift: bool) -> KeyboardEvent {
    KeyboardEvent {
        key: physical,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_alt: true,
            left_shift: shift,
            ..Default::default()
        },
    }
}

#[test]
fn three_apps_have_distinct_owned_backing_at_every_supported_viewport() {
    for (width, height, scale) in DISPLAYS {
        let mut scene = Scene::with_apps(width, height, scale, &[11, 12, 13]).unwrap();
        assert_eq!(scene.active_count(), 3);
        assert_eq!(scene.shell.active_count(), 3);
        assert_eq!(scene.stacking_order(), &[1, 2, 0]);
        scene.pointer = (0, 0);
        let mut backing = vec![0; MAX_PIXELS];
        let mut end = 0;
        for index in 0..scene.active_count() {
            let window = scene.windows[index];
            window.geometry.validate().unwrap();
            assert_eq!(window.offset, end);
            end += (window.body.width * window.body.height) as usize;
            let frame = scene.frame(index);
            assert!(frame.x >= 0 && frame.y >= (44 * scale) as i32);
            assert!(frame.x as u32 + frame.width <= width);
            assert!(frame.y as u32 + frame.height <= height - 64 * scale);
            let color = 0x112200 + index as u32;
            let mut tile = [0; 16];
            for pixel in tile.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&color.to_le_bytes());
            }
            let bounds = scene
                .copy_tile(
                    index,
                    Rectangle {
                        x: 8,
                        y: 8,
                        width: 2,
                        height: 2,
                    },
                    &tile,
                    &mut backing,
                )
                .unwrap();
            scene.select(index).unwrap();
            let mut pixels = [0; 4];
            scene.render(bounds, &mut pixels, &backing).unwrap();
            assert_eq!(pixels, [color; 4]);
            let mut reference = [0; 4];
            scene
                .render_reference(bounds, &mut reference, &backing)
                .unwrap();
            assert_eq!(pixels, reference);
        }
        assert!(scene.refresh_frost(&mut backing).unwrap());
        assert!(scene.frost_backdrop(&backing).is_some());
        for index in scene.active_count()..MAX_APPS {
            assert!(!scene.visible(index));
            assert_eq!(scene.window_state(index), None);
            assert!(scene.is_retired(index));
            assert_eq!(scene.frame(index), Rect::default());
            assert_eq!(scene.task_button(index), Rect::default());
            assert_eq!(scene.switcher_card(index), Rect::default());
            assert_eq!(scene.select(index), Err(Invalid));
            assert!(scene
                .copy_tile(
                    index,
                    Rectangle {
                        x: 0,
                        y: 0,
                        width: 1,
                        height: 1
                    },
                    &[0; 4],
                    &mut backing
                )
                .is_err());
        }
    }
}

#[test]
fn scene_refuses_unknown_apps_zero_epochs_and_overbudget_surfaces() {
    for epochs in [&[][..], &[1][..], &[1, 0, 3][..], &[1; 7][..], &[1; 9][..]] {
        assert!(Scene::with_apps(1280, 720, 1, epochs).is_err());
    }
    for (width, height, scale) in DISPLAYS {
        let six = Scene::with_apps(width, height, scale, &[1, 2, 3, 4, 5, 6]);
        if scale == 1 {
            let scene = six.unwrap();
            let last = scene.windows[5];
            assert!(last.offset + (last.body.width * last.body.height) as usize <= MAX_PIXELS);
        } else {
            assert!(
                six.is_err(),
                "fail closed instead of exceeding native image backing"
            );
        }
    }
    assert!(Scene::with_apps(1920, 1080, 2, &[1, 2, 3, 4]).is_err());
    assert!(Scene::with_apps(1920, 1080, 2, &[1, 2, 3]).is_ok());
}

#[test]
fn third_app_owns_focus_search_switcher_and_semantics_without_inactive_slots() {
    for (width, height, scale) in DISPLAYS {
        let mut scene = Scene::with_apps(width, height, scale, &[1, 2, 3]).unwrap();
        let mut damage = Damage::new(width, height).unwrap();
        for expected in [1, 2, 0] {
            scene.cycle().unwrap();
            assert_eq!(scene.focused, expected);
        }
        scene.select(2).unwrap();
        let body = scene.windows[2].body;
        assert_eq!(
            scene.mouse(body.x as u32 + 16, body.y as u32 + 16, true, true),
            Ok(Some(2))
        );
        assert_eq!(scene.stacking_order().last(), Some(&2));
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = scene.sem1_nodes(&mut nodes).unwrap();
        assert_eq!(
            nodes[..count]
                .iter()
                .filter(|node| node.role == Role::Window)
                .count(),
            4
        );
        assert_eq!(
            nodes[..count]
                .iter()
                .find(|node| node.id == sem1::FRAME + 2)
                .unwrap()
                .label,
            "Afbeeldingen"
        );
        assert!(!nodes[..count]
            .iter()
            .find(|node| node.id == sem1::DOCK_ITEM + 2)
            .unwrap()
            .states
            .contains(States::SELECTED));
        assert!(scene.palette_open());
        for byte in b"afbeeld" {
            assert!(scene.palette_insert(*byte));
        }
        assert_eq!(scene.palette_selected(), Some(2));
        scene.palette_close();
        assert!(scene.palette_open());
        for byte in b"downloads" {
            assert!(scene.palette_insert(*byte));
        }
        assert_eq!(
            scene.palette_selected(),
            None,
            "inactive metadata is not an app in this image"
        );
        scene.palette_close();
        scene.select(0).unwrap();
        scene
            .switcher_key(key(PhysicalKey::Tab, true), &mut damage)
            .unwrap();
        assert_eq!(scene.switcher_selected(), Some(2));
        scene
            .switcher_key(key(PhysicalKey::Right, false), &mut damage)
            .unwrap();
        assert_eq!(scene.switcher_selected(), Some(0));
        scene
            .switcher_key(key(PhysicalKey::Right, false), &mut damage)
            .unwrap();
        assert_eq!(scene.switcher_selected(), Some(1));
        let bounds = scene.switcher_bounds();
        for index in 0..3 {
            let card = scene.switcher_card(index);
            let preview = scene.switcher_preview(index).unwrap();
            assert!(bounds.contains(card.x, card.y));
            assert!(bounds.contains(
                card.x + card.width as i32 - 1,
                card.y + card.height as i32 - 1
            ));
            assert!(card.contains(preview.x, preview.y));
            assert!(card.contains(
                preview.x + preview.width as i32 - 1,
                preview.y + preview.height as i32 - 1
            ));
        }
        scene.cancel_palette_input(&mut damage);
        scene.close_leaf(1, &mut damage).unwrap();
        scene.select(0).unwrap();
        scene.cycle().unwrap();
        assert_eq!(scene.focused, 2);
        scene.retire_leaf(2, &mut damage).unwrap();
        assert_eq!(scene.focused, 0);
        scene.cycle().unwrap();
        assert_eq!(scene.focused, 0);
        assert!(
            !scene.finish_unlock(false, [Some(1), Some(1)]),
            "legacy frame list cannot reveal a third app"
        );
    }
}

#[test]
fn six_app_palette_and_switcher_cards_stay_inside_the_smallest_viewport() {
    let mut scene = Scene::with_apps(800, 500, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
    let mut damage = Damage::new(800, 500).unwrap();
    let mut backing = vec![0; MAX_PIXELS];
    let mut frame = vec![0; 800 * 500];
    assert!(scene.palette_open());
    for _ in 0..6 {
        let index = scene.palette_selected().unwrap();
        assert!(index < scene.active_count());
        assert!(scene.palette_next(false));
    }
    scene
        .render(Rect::new(0, 0, 800, 500), &mut frame, &backing)
        .unwrap();
    let panel = scene.palette_bounds();
    assert!(panel.y >= 44 && panel.y as u32 + panel.height <= 500 - 64);
    scene.palette_close();
    scene
        .switcher_key(key(PhysicalKey::Tab, false), &mut damage)
        .unwrap();
    let panel = scene.switcher_bounds();
    for index in 0..6 {
        let card = scene.switcher_card(index);
        assert!(panel.contains(card.x, card.y));
        assert!(panel.contains(
            card.x + card.width as i32 - 1,
            card.y + card.height as i32 - 1
        ));
        scene.switcher_preview(index).unwrap();
    }
    assert!(scene.refresh_frost(&mut backing).unwrap());
    scene
        .render(Rect::new(0, 0, 800, 500), &mut frame, &backing)
        .unwrap();
}
