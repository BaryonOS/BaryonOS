//! Every page of the shell in every theme and size: each text is drawn whole and
//! can be read. Host evidence: no image is built and nobody judges the design.
use byuf_client::wire::{ask, op, Header, TAG};
use nieuw_os_graphics::{probe, text::labels::UI, Rect};
use nieuw_os_window_session::{
    clipboard::Notice,
    network::{NetworkStatus, State},
    scene::{Damage, Scene, MAX_PIXELS},
    settings::{self, Theme},
    shell::{Page, Shell},
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const SIZES: [(u32, u32, u32); 5] = [
    (800, 500, 1),
    (1280, 720, 1),
    (1920, 1080, 1),
    (1600, 1000, 2),
    (1920, 1080, 2),
];
const PAGES: [Page; 15] = [
    Page::Launcher,
    Page::Lock,
    Page::Users,
    Page::Auth,
    Page::Unlocking,
    Page::Search,
    Page::Session,
    Page::Capability,
    Page::Desktop,
    Page::Welcome,
    Page::Language,
    Page::ProfileName,
    Page::Password,
    Page::Storage,
    Page::Summary,
];

/// Presses the first of `labels` that is on the page.
fn click(scene: &mut Scene, labels: &[&str]) {
    let (w, h, s) = (scene.width, scene.height, scene.scale);
    let controls = scene.shell.controls(w, h, s);
    let found = |label| controls.iter().flatten().find(|c| c.label == label);
    let b = labels
        .iter()
        .find_map(|l| found(*l))
        .expect(labels[0])
        .bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    scene.shell.mouse(p, true, true, w, h, s);
    scene.shell.mouse(p, false, false, w, h, s);
}

fn inside(ink: Rect, area: Rect) -> bool {
    let within = |at: i32, long: u32, from: i32, room: u32| {
        at >= from && at + long as i32 <= from + room as i32
    };
    within(ink.x, ink.width, area.x, area.width) && within(ink.y, ink.height, area.y, area.height)
}
fn drawn(scene: &Scene) -> Vec<probe::Drawn> {
    let mut frame = vec![0; (scene.width * scene.height) as usize];
    let backing = vec![0; MAX_PIXELS];
    probe::record(|| {
        let all = Rect::new(0, 0, scene.width, scene.height);
        scene.render(all, &mut frame, &backing).unwrap();
    })
}

#[test]
fn every_text_is_whole_and_readable() {
    let backing = vec![0; MAX_PIXELS];
    let mut wrong = std::collections::BTreeMap::<String, Vec<String>>::new();
    for (w, h, s) in SIZES {
        // The colours do not depend on the size of the text.
        let looks = [
            (Theme::Dark, 100),
            (Theme::Light, 100),
            (Theme::Contrast, 100),
            (Theme::Dark, 125),
            (Theme::Dark, 150),
            (Theme::Dark, 200),
        ];
        let backing = &backing;
        let look_at = move |theme, percent| {
            let mut wrong = std::collections::BTreeMap::<String, Vec<String>>::new();
            let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
            // Only the preview shell opens the setup pages.
            scene.shell = Shell::new(true);
            appearance(&mut scene, theme, percent);
            let mut frame = vec![0; (w * h) as usize];
            let mut look = |scene: &Scene, name: &str| {
                let mut texts = probe::record(|| {
                    let all = Rect::new(0, 0, w, h);
                    scene.render(all, &mut frame, backing).unwrap();
                });
                if scene.shell.shows_desktop() {
                    // The dimmed desktop comes first: window titles, the bar, then Orbit.
                    // A system to try and a trial have their notice in the place of the name.
                    let first = [
                        UI.product(),
                        UI.try_nothing_kept(),
                        UI.try_nothing_kept_short(),
                        UI.trial_notice(),
                        UI.trial_notice_short(),
                    ];
                    let bar = texts
                        .iter()
                        .position(|t| first.contains(&t.text.as_str()))
                        .unwrap();
                    texts.drain(..bar);
                    let orbit = texts[3..]
                        .iter()
                        .take_while(|t| inside(t.ink, scene.dock()))
                        .count();
                    texts.drain(3..3 + orbit);
                }
                assert!(!texts.is_empty(), "{name} draws no text");
                let mut note = |what| {
                    let place = format!("{w}x{h}@{s} {theme:?} {percent}");
                    wrong.entry(what).or_default().push(place);
                };
                if percent > 100 {
                    for what in probe::overlaps(&texts) {
                        note(format!("{name}: {what}"));
                    }
                    let controls = scene.shell.controls(w, h, s);
                    if matches!(
                        scene.shell.page(),
                        Page::Summary | Page::Question | Page::Capability
                    ) {
                        let panel = scene.shell.panel(w, h, s);
                        for (i, c) in controls.iter().flatten().enumerate() {
                            assert!(
                                inside(c.bounds, panel),
                                "{name} {w} {percent} {:?}",
                                c.bounds
                            );
                            assert!(controls
                                .iter()
                                .flatten()
                                .take(i)
                                .all(|other| !other.bounds.intersects(c.bounds)));
                        }
                    }
                    for control in controls.iter().flatten() {
                        let b = control.bounds;
                        for t in texts.iter().filter(|t| t.ink.intersects(b)) {
                            if !inside(t.ink, b) {
                                note(format!("{name}: {:?} past {:?}", t.text, control.label));
                            }
                        }
                    }
                }
                for t in texts {
                    if t.lost > 0 || t.contrast < 450 {
                        let what = format!(
                            "{name}: {:?} lost {} contrast {}",
                            t.text, t.lost, t.contrast
                        );
                        note(what);
                    }
                }
            };
            scene.shell.open(Page::Desktop);
            for hidden in [true, false] {
                for action in [KeyAction::Press, KeyAction::Release] {
                    scene.shell.key(
                        KeyboardEvent {
                            key: PhysicalKey::D,
                            action,
                            modifiers: KeyboardModifiers {
                                left_super: true,
                                ..Default::default()
                            },
                        },
                        w,
                        h,
                        s,
                    );
                }
                assert_eq!(scene.visible(0), !hidden);
                if hidden {
                    look(&scene, "Desktop actions");
                }
            }
            for (label, _) in settings::categories(&UI) {
                scene.shell.open(Page::Settings);
                click(&mut scene, &[label]);
                look(&scene, label);
            }
            scene.shell.open(Page::Settings);
            click(&mut scene, &[UI.internet()]);
            for state in [
                State::Starting,
                State::Stopped,
                State::NoAdapter,
                State::NoCable,
                State::Waiting,
                State::Connected,
            ] {
                // The widest numbers of a connection.
                let widest = NetworkStatus {
                    state,
                    ipv4: u32::MAX,
                    prefix: 32,
                    gateway: u32::MAX,
                    name_server: u32::MAX,
                    minutes: 49_710 * 24 * 60,
                };
                assert!(scene.shell.set_network_status(widest));
                look(&scene, &format!("Network {state:?}"));
            }
            scene.shell.set_network_status(NetworkStatus::default());
            for page in PAGES {
                scene.shell.open(page);
                assert_eq!(scene.shell.page(), page);
                look(&scene, &format!("{page:?}"));
            }
            // Only a message of the project service opens the question.
            scene.shell.connect_projects(77);
            for kind in [ask::RESTORE, ask::RECOVER, ask::EXPORT] {
                let question = Header {
                    op: op::QUESTION,
                    part: kind,
                    total: u32::from(kind) + 1,
                    offset: 1,
                    ..Header::default()
                };
                let message = [&question.encode()[..], &[b'W'; 32]].concat();
                scene.shell.open(Page::Desktop);
                assert!(scene.shell.project_message(77, 0, TAG, &message, true));
                assert_eq!(scene.shell.page(), Page::Question);
                look(&scene, &format!("Question {kind}"));
            }
            for (name, key) in [
                ("Window menu", Some(PhysicalKey::Space)),
                ("Switcher", Some(PhysicalKey::Tab)),
                ("Notifications", Some(PhysicalKey::N)),
                ("Palette", None),
            ] {
                let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
                scene.shell = Shell::new(false);
                appearance(&mut scene, theme, percent);
                scene.shell.open(Page::Desktop);
                scene.set_clipboard_notice(Notice::Copied);
                let under = drawn(&scene).len();
                if let Some(key) = key {
                    let mut damage = Damage::new(w, h).unwrap();
                    let alt = KeyboardEvent {
                        key,
                        action: KeyAction::Press,
                        modifiers: KeyboardModifiers {
                            left_alt: true,
                            ..KeyboardModifiers::default()
                        },
                    };
                    let taken = scene.switcher_key(alt, &mut damage).unwrap()
                        || scene.palette_key(alt, &mut damage).unwrap();
                    assert!(taken, "{name}");
                } else {
                    assert!(scene.palette_open());
                }
                let area = match name {
                    "Window menu" => scene.window_menu_bounds(),
                    "Switcher" => scene.switcher_bounds(),
                    "Notifications" => scene.notifications_bounds(),
                    _ => scene.palette_bounds(),
                };
                // Those of the panel itself: they come last.
                let texts = &drawn(&scene)[under..];
                assert!(!texts.is_empty(), "{name} draws no text");
                let mut faults = probe::faults(texts);
                faults.extend(probe::overlaps(texts));
                let past = texts.iter().filter(|t| !inside(t.ink, area));
                faults.extend(past.map(|t| format!("{:?} past the panel", t.text)));
                if !inside(area, Rect::new(0, 0, w, h)) {
                    faults.push("past the screen".into());
                }
                for fault in faults {
                    let place = format!("{w}x{h}@{s} {theme:?} {percent}");
                    wrong
                        .entry(format!("{name}: {fault}"))
                        .or_default()
                        .push(place);
                }
            }
            wrong
        };
        // One processor for each look, or this test keeps the others waiting.
        std::thread::scope(|scope| {
            for look in looks.map(|(theme, percent)| scope.spawn(move || look_at(theme, percent))) {
                for (what, places) in look.join().unwrap() {
                    wrong.entry(what).or_default().extend(places);
                }
            }
        });
    }
    for (what, places) in &wrong {
        println!("{what} | {} | {}", places.len(), places[0]);
    }
    assert!(wrong.is_empty(), "{} texts", wrong.len());
}

fn appearance(scene: &mut Scene, theme: Theme, percent: u16) {
    scene.shell.open(Page::Settings);
    click(scene, &[settings::categories(&UI)[8].0]);
    // A small page has one button that goes to the next theme.
    for next in [UI.light(), UI.contrast()] {
        if scene.shell.settings().theme() != theme {
            click(scene, &[next, UI.dark(), UI.light()]);
        }
    }
    assert_eq!(scene.shell.settings().theme(), theme);

    use nieuw_os_settings_core::{Settings, Theme as RecordTheme};
    use nieuw_os_settings_volume_example::{encode, proto};
    let shell = &mut scene.shell;
    if percent == 100 {
        return;
    }
    shell.connect_settings(31, 1, 100, 0);
    let mut reply = shell.take_settings_request().unwrap();
    let value = encode(Settings::new(RecordTheme::Dark, percent, false).unwrap());
    reply[6..8].copy_from_slice(&(proto::OP_GET | proto::REPLY).to_le_bytes());
    reply[24..32].copy_from_slice(&proto::COMMITTED.to_le_bytes());
    reply[32..40].copy_from_slice(&value.to_le_bytes());
    assert!(shell.settings_reply(31, 0, proto::TAG, &reply));
    assert_eq!(shell.text_percent(), percent);
}

#[test]
fn enlarged_window_names_stop_before_the_menu_button() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    appearance(&mut scene, Theme::Dark, 200);
    scene.shell.open(Page::Desktop);
    scene.select(1).unwrap();
    let button = scene.window_menu_button(1);
    let texts = drawn(&scene);
    let prefix: String = UI.calculator().chars().take(4).collect();
    assert_eq!(prefix.chars().count(), 4);
    assert!(texts.iter().any(|t| t.text.starts_with(&prefix)));
    assert!(!texts.iter().any(|t| t.ink.intersects(button)));
}

#[test]
fn enlarged_notifications_keep_the_dismissal_controls_on_screen() {
    for s in [1, 2] {
        let (w, h) = (800 * s, 500 * s);
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        appearance(&mut scene, Theme::Dark, 200);
        scene.shell.open(Page::Desktop);
        let mut damage = Damage::new(w, h).unwrap();
        scene.set_clipboard_notice(Notice::Copied);
        for index in [1, 0] {
            scene.retire_leaf(index, &mut damage).unwrap();
        }
        let panel = scene.notifications_bounds();
        assert!(inside(panel, Rect::new(0, 0, w, h)));
        assert!(inside(scene.notification_dismiss_button(), panel));
    }
}

#[test]
fn stopped_window_warning_fits_and_precedes_open_again() {
    for s in [1, 2] {
        let (w, h) = (800 * s, 500 * s);
        let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
        appearance(&mut scene, Theme::Dark, 200);
        scene.shell.open(Page::Desktop);
        scene.select(1).unwrap();
        let mut damage = Damage::new(w, h).unwrap();
        scene.retire_leaf(1, &mut damage).unwrap();
        scene.app_stopped(1);
        let texts = drawn(&scene);
        let body = scene.windows[1].body;
        let button = texts
            .iter()
            .find(|t| t.text == UI.app_open_again())
            .unwrap();
        let warning: Vec<_> = texts
            .iter()
            .filter(|t| {
                !t.text.is_empty() && UI.app_loss().contains(&t.text) && t.ink.intersects(body)
            })
            .collect();
        assert_eq!(
            warning
                .iter()
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            UI.app_loss()
        );
        for t in warning {
            assert!(inside(t.ink, body) && t.lost == 0);
            assert!(t.ink.y + t.ink.height as i32 <= button.ink.y);
        }
    }
}

#[test]
fn desktop_snapshot_keeps_open_and_minimized_windows_distinct() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(1280, 720).unwrap();
    scene.shell.open(Page::Desktop);
    scene.minimize(1, &mut damage).unwrap();
    let mut key = KeyboardEvent {
        key: PhysicalKey::D,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_super: true,
            ..Default::default()
        },
    };
    assert!(scene.shell.key(key, 1280, 720, 1).changed);
    assert!(!scene.visible(0) && !scene.visible(1));
    scene.shell.open(Page::Launcher);
    assert!(drawn(&scene).iter().any(|t| t.text == UI.switch_open()));
    scene.shell.open(Page::Desktop);
    key.key = PhysicalKey::Tab;
    assert!(scene.switcher_key(key, &mut damage).unwrap());
    let texts = drawn(&scene);
    for index in 0..2 {
        let card = scene.switcher_card(index);
        assert_eq!(
            texts
                .iter()
                .any(|t| t.text == UI.minimized() && t.ink.intersects(card)),
            index == 1
        );
    }
}

#[test]
fn unavailable_text_stays_inside_the_switcher_card() {
    let mut scene = Scene::with_apps(800, 500, 1, &[1, 2, 3, 4, 5]).unwrap();
    appearance(&mut scene, Theme::Dark, 200);
    scene.shell.open(Page::Desktop);
    let mut damage = Damage::new(800, 500).unwrap();
    scene.minimize(2, &mut damage).unwrap();
    scene.retire_leaf(1, &mut damage).unwrap();
    scene.app_stopped(1);
    let key = KeyboardEvent {
        key: PhysicalKey::Tab,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_alt: true,
            ..Default::default()
        },
    };
    assert!(scene.switcher_key(key, &mut damage).unwrap());
    let card = scene.switcher_card(1);
    let texts = drawn(&scene);
    let labels: Vec<_> = texts
        .iter()
        .filter(|t| t.text == UI.switch_unavailable() && t.ink.intersects(card))
        .collect();
    assert_eq!(labels.len(), 1);
    assert!(inside(labels[0].ink, card));

    let minimized = scene.switcher_card(2);
    let status = texts
        .iter()
        .find(|t| t.text == UI.minimized() && t.ink.intersects(minimized))
        .unwrap();
    assert!(inside(status.ink, minimized));
}

#[test]
fn enlarged_status_repaints_every_letter_when_the_fade_finishes() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    appearance(&mut scene, Theme::Dark, 200);
    scene.shell.open(Page::Desktop);
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene.appear(100, &mut damage);
    scene.retire_leaf(1, &mut damage).unwrap();
    scene.appear(200, &mut damage);
    assert!(scene.is_appearing());
    while damage.next_tile().is_some() {}
    scene.appear(250, &mut damage);
    assert!(!scene.is_appearing());
    let bounds = scene.clipboard_notice_bounds();
    let ink = drawn(&scene)
        .into_iter()
        .find(|t| t.text == UI.not_responding() && inside(t.ink, bounds))
        .unwrap()
        .ink;
    let tiles: Vec<_> = std::iter::from_fn(|| damage.next_tile()).collect();
    for y in ink.y..ink.y + ink.height as i32 {
        for x in ink.x..ink.x + ink.width as i32 {
            assert!(
                tiles.iter().any(|tile| tile.contains(x, y)),
                "missed {x},{y}"
            );
        }
    }
}

#[test]
fn populated_lock_date_and_zone_fit() {
    let mut scene = Scene::new(800, 500, 1, [1, 2]).unwrap();
    appearance(&mut scene, Theme::Dark, 200);
    scene.shell.set_clock(Some(1_790_769_600));
    scene.shell.open(Page::Lock);
    let texts = drawn(&scene);
    let zone = texts.iter().find(|t| t.text == UI.clock_utc()).unwrap();
    let september = UI.long_months().split_whitespace().nth(8).unwrap();
    let date = texts.iter().find(|t| t.text.contains(september)).unwrap();
    let sign = scene.shell.controls(800, 500, 1)[0].unwrap().bounds;
    assert!(!zone.ink.intersects(date.ink));
    assert!(zone.ink.y + (zone.ink.height as i32) < sign.y);
    assert_eq!(zone.lost, 0);
}

#[test]
fn populated_summary_keeps_all_three_actions_below_the_profile() {
    use PhysicalKey::*;
    let mut scene = Scene::new(800, 500, 1, [1, 2]).unwrap();
    scene.shell = Shell::new(true);
    appearance(&mut scene, Theme::Dark, 200);
    let shell = &mut scene.shell;
    shell.open(Page::ProfileName);
    let mut press = |key| {
        shell.key(
            KeyboardEvent {
                key,
                action: KeyAction::Press,
                modifiers: KeyboardModifiers {
                    left_shift: key == M,
                    ..Default::default()
                },
            },
            800,
            500,
            1,
        );
    };
    for _ in 0..24 {
        press(M);
    }
    press(Enter);
    for next in [Tab, Enter] {
        for _ in 0..8 {
            press(A);
        }
        press(next);
    }
    press(Enter);
    assert_eq!(shell.page(), Page::Summary);
    let panel = shell.panel(800, 500, 1);
    let actions: Vec<_> = shell
        .controls(800, 500, 1)
        .into_iter()
        .flatten()
        .map(|c| c.bounds)
        .collect();
    assert_eq!(actions.len(), 3);
    let texts = drawn(&scene);
    let storage = texts
        .iter()
        .find(|t| t.text == UI.device_storage())
        .unwrap();
    for (b, label) in
        actions
            .iter()
            .zip([UI.create_profile(), UI.editor_back(), UI.editor_cancel()])
    {
        assert!(
            texts
                .iter()
                .any(|t| t.text == label && inside(t.ink, *b) && t.lost == 0),
            "{label}"
        );
    }
    for (i, b) in actions.iter().enumerate() {
        assert!(inside(*b, panel), "{b:?} outside {panel:?}");
        assert!(b.y >= storage.ink.y + storage.ink.height as i32);
        assert!(actions[..i].iter().all(|other| !other.intersects(*b)));
    }
}

#[test]
fn populated_window_search_keeps_the_end_visible() {
    let mut scene = Scene::new(800, 500, 1, [1, 2]).unwrap();
    appearance(&mut scene, Theme::Dark, 200);
    scene.shell.open(Page::Desktop);
    assert!(scene.palette_open());
    let query = "MMMMMMMMMMMMMMMMMMMMMMMMMMMMMMMX";
    for b in query.bytes() {
        assert!(scene.palette_insert(b));
    }
    let texts = drawn(&scene);
    let shown = texts.iter().find(|t| t.text.ends_with("MX")).unwrap();
    assert_eq!(scene.palette_query(), query);
    assert!(inside(shown.ink, scene.palette_bounds()));
    assert_eq!(shown.lost, 0);
}

#[test]
fn header_distinguishes_an_unresponsive_window_from_a_confirmed_exit() {
    let mut scene = Scene::new(1280, 720, 1, [1, 2]).unwrap();
    let mut damage = Damage::new(scene.width, scene.height).unwrap();
    scene.retire_leaf(1, &mut damage).unwrap();
    let header = scene.clipboard_notice_bounds();
    let check = |scene: &Scene, expected: &str, stale: &str| {
        let texts = drawn(scene);
        assert!(texts
            .iter()
            .any(|t| t.text == expected && inside(t.ink, header)));
        assert!(!texts
            .iter()
            .any(|t| t.text == stale && t.ink.intersects(header)));
    };
    check(&scene, UI.not_responding(), UI.app_stopped());
    scene.app_stopped(1);
    check(&scene, UI.app_stopped(), UI.not_responding());
}

#[test]
fn partner_menu_and_both_axis_labels_fit_their_panel() {
    // Four active surfaces at 1920 × 1080 with scale 2 exceed MAX_PIXELS.
    // 1600 × 1000 admits the three resizable peers including the target.
    for (w, h, s, count) in [
        (800, 500, 1, 5),
        (1280, 720, 1, 5),
        (1920, 1080, 1, 5),
        (1600, 1000, 2, 4),
    ] {
        for percent in [100, 125, 150, 200] {
            let mut scene = Scene::with_apps(w, h, s, &[11, 12, 13, 14, 15][..count]).unwrap();
            appearance(&mut scene, Theme::Dark, percent);
            scene.shell.open(Page::Desktop);
            for slot in (0..count).rev() {
                scene.select(slot).unwrap();
            }
            let mut damage = Damage::new(w, h).unwrap();
            let mut key = |scene: &mut Scene, key| {
                for action in [KeyAction::Press, KeyAction::Release] {
                    let event = KeyboardEvent {
                        key,
                        action,
                        modifiers: KeyboardModifiers {
                            left_alt: key == PhysicalKey::Space,
                            ..Default::default()
                        },
                    };
                    assert!(scene.palette_key(event, &mut damage).unwrap());
                }
            };
            let under = drawn(&scene).len();
            key(&mut scene, PhysicalKey::Space);
            for chooser in [false, true] {
                if chooser {
                    for _ in 0..3 {
                        key(&mut scene, PhysicalKey::Down);
                    }
                    key(&mut scene, PhysicalKey::Enter);
                }
                let area = scene.window_menu_bounds();
                let texts = &drawn(&scene)[under..];
                assert!(texts.iter().any(|t| t.text
                    == if chooser {
                        UI.windows_above()
                    } else {
                        UI.windows_choose()
                    }));
                assert!(inside(area, Rect::new(0, 0, w, h)));
                assert!(texts.iter().all(|t| inside(t.ink, area)));
                let mut faults = probe::faults(texts);
                faults.extend(probe::overlaps(texts));
                assert!(faults.is_empty(), "{w}x{h}@{s} {percent} {faults:?}");
            }
        }
    }
}
