//! What a person can do on the installer screens, and what stands there.
use install_plan::{execute_allowed, Classification, DiskEntry, DiskIdentity};
use nieuw_os_graphics::{theme, Canvas, Font, Rect, Size, Weight};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ as SECOND;
use nieuw_os_window_session::install::{
    render::{fits, view, Kind},
    text, After, Control, Drive, Installer, Name, Part, Reason, Report, Request, Screen, Why,
};
use ui_core::{semantics, KeyAction, KeyboardEvent, PhysicalKey};

const GB: u64 = 1_000_000_000 / 512;

fn drive(id: u8, name: &str, size: u64, classification: Classification) -> Drive {
    Drive {
        name: Name::new(name).unwrap(),
        capacity_sectors: size,
        entry: Some(DiskEntry {
            identity: DiskIdentity::new(&[id; 8]).unwrap(),
            capacity_sectors: size,
            classification,
        }),
        medium: false,
    }
}
fn blank() -> Drive {
    drive(1, "Internal drive", 512 * GB, Classification::Blank)
}
/// One drive that can be used and every kind that cannot.
fn mixed() -> Vec<Drive> {
    let mut medium = drive(2, "USB drive", 16 * GB, Classification::Blank);
    medium.medium = true;
    let mut reading = drive(7, "Slow drive", 64 * GB, Classification::Blank);
    reading.entry = None;
    vec![
        medium,
        drive(3, "Old drive", 256 * GB, Classification::Foreign),
        drive(4, "Damaged drive", 256 * GB, Classification::Corrupt),
        drive(5, "Strange drive", 256 * GB, Classification::Unknown),
        drive(6, "Small drive", 100, Classification::Blank),
        reading,
        blank(),
    ]
}
fn installer(drives: &[Drive]) -> Installer {
    let mut installer = Installer::new();
    installer.set_fits(fits(720, 1));
    installer.set_drives(drives);
    installer
}
/// The screen was visible for a second.
fn seen(installer: &mut Installer) -> u64 {
    installer.painted(0, false);
    installer.painted(SECOND, true);
    2 * SECOND
}
fn act(installer: &mut Installer, control: Control) -> Option<Request> {
    let now = seen(installer);
    installer.activate(control, now)
}
fn key(installer: &mut Installer, key: PhysicalKey) -> Option<Request> {
    let now = seen(installer);
    let event = |action| KeyboardEvent {
        key,
        action,
        modifiers: Default::default(),
    };
    let request = installer.key(event(KeyAction::Press), now);
    assert!(installer.key(event(KeyAction::Release), now).is_none());
    request
}
fn controls(installer: &Installer) -> Vec<Control> {
    let mut all = Vec::new();
    installer.controls(|control| all.push(control));
    all
}
/// Press Tab until `control` has the focus.
fn tab_to(installer: &mut Installer, control: Control) {
    for _ in 0..32 {
        if installer.focus() == Some(control) {
            return;
        }
        key(installer, PhysicalKey::Tab);
    }
    panic!("{control:?} cannot be reached with Tab");
}
/// Click in the middle of `control` as it stands on the screen.
fn click(installer: &mut Installer, control: Control) -> Option<Request> {
    let mut at = None;
    view(installer, 1280, 720, 1).unwrap().items(&mut |item| {
        if matches!(item.kind, Kind::Button { control: c, .. } if c == control) {
            let r = item.bounds;
            at = Some((r.x + r.width as i32 / 2, r.y + r.height as i32 / 2));
        }
    });
    let (x, y) = at.unwrap_or_else(|| panic!("{control:?} is not on the screen"));
    let hit = view(installer, 1280, 720, 1).unwrap().hit(x, y);
    assert_eq!(hit, Some(control));
    let now = seen(installer);
    assert!(installer.pointer(hit, true, false, now).is_none());
    installer.pointer(hit, false, true, now)
}
fn texts(installer: &Installer) -> Vec<String> {
    let mut all = Vec::new();
    view(installer, 1280, 720, 1)
        .unwrap()
        .items(&mut |item| all.push(item.text.to_string()));
    all
}
fn working() -> Installer {
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(0));
    assert!(act(&mut installer, Control::Install).is_some());
    installer
}

#[test]
fn only_an_empty_drive_that_is_large_enough_has_a_control() {
    let mut installer = installer(&mixed());
    installer.set_fits(fits(1440, 1));
    act(&mut installer, Control::ChooseDrive);
    let why: Vec<_> = (0..7).map(|index| installer.refusal(index)).collect();
    assert_eq!(
        why,
        [
            Some(Why::Medium),
            Some(Why::NotEmpty),
            Some(Why::NotEmpty),
            Some(Why::Unreadable),
            Some(Why::TooSmall),
            Some(Why::Reading),
            None
        ]
    );
    let drives: Vec<_> = controls(&installer)
        .into_iter()
        .filter(|control| matches!(control, Control::Drive(_)))
        .collect();
    assert_eq!(drives, [Control::Drive(6)]);
    // Not on the screen either, and a direct call does nothing.
    let mut buttons = 0;
    view(&installer, 1280, 1440, 1).unwrap().items(&mut |item| {
        buttons += usize::from(matches!(
            item.kind,
            Kind::Button {
                control: Control::Drive(_),
                ..
            }
        ));
    });
    assert_eq!(buttons, 1);
    for index in 0..6 {
        assert!(act(&mut installer, Control::Drive(index)).is_none());
        assert_eq!(installer.screen(), Screen::Where);
        assert!(installer.chosen().is_none());
    }
}

#[test]
fn two_drives_with_one_identity_cannot_be_chosen() {
    let mut installer = installer(&[blank(), blank()]);
    act(&mut installer, Control::ChooseDrive);
    assert_eq!(installer.refusal(0), Some(Why::Twice));
    assert_eq!(installer.refusal(1), Some(Why::Twice));
    assert!(!installer.has(Control::Drive(0)));
    // Also when the other one is beyond what the screen can show.
    let mut many: Vec<_> = (0..20)
        .map(|id| drive(id + 1, "Drive", 512 * GB, Classification::Blank))
        .collect();
    many[19] = many[0];
    installer.set_drives(&many);
    assert_eq!(installer.refusal(0), Some(Why::Twice));
    assert_eq!(installer.refusal(1), None);
}

#[test]
fn the_whole_path_works_with_the_keyboard_only() {
    let mut installer = installer(&mixed());
    tab_to(&mut installer, Control::ChooseDrive);
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    // The drive is on the second page.
    while !installer.has(Control::Drive(6)) {
        tab_to(&mut installer, Control::Later);
        assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    }
    tab_to(&mut installer, Control::Drive(6));
    assert!(key(&mut installer, PhysicalKey::Space).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
    tab_to(&mut installer, Control::Install);
    let Some(Request::Install(consent)) = key(&mut installer, PhysicalKey::Enter) else {
        panic!("no consent");
    };
    assert_eq!(consent.plan().target(), &blank().entry.unwrap());
    tab_to(&mut installer, Control::Stop);
    assert!(matches!(
        key(&mut installer, PhysicalKey::Enter),
        Some(Request::Stop)
    ));
}

#[test]
fn the_whole_path_works_with_the_pointer_only() {
    let mut installer = installer(&[blank()]);
    assert!(click(&mut installer, Control::ChooseDrive).is_none());
    assert!(click(&mut installer, Control::Drive(0)).is_none());
    let Some(Request::Install(consent)) = click(&mut installer, Control::Install) else {
        panic!("no consent");
    };
    assert!(execute_allowed(&[blank().entry.unwrap()], consent));
    installer.report(Report::Complete);
    assert!(matches!(
        click(&mut installer, Control::Restart),
        Some(Request::Restart)
    ));
}

#[test]
fn the_start_button_names_the_drive() {
    let other = drive(9, "Internal drive", 1000 * GB, Classification::Blank);
    let mut installer = installer(&[blank(), other]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(1));
    let all = texts(&installer);
    assert!(
        all.contains(&"Install on Internal drive 2".to_string()),
        "{all:?}"
    );
    assert!(
        all.contains(&"Internal drive 2, 1 TB".to_string()),
        "{all:?}"
    );
    assert!(all.contains(&text::NOTHING_WRITTEN.to_string()));
    assert!(all.contains(&text::READ_FIRST.to_string()));
}

const REASONS: [Reason; 6] = [
    Reason::DriveChanged,
    Reason::DriveNotEmpty,
    Reason::MediumUnreadable,
    Reason::DriveErrors,
    Reason::DriveDiffers,
    Reason::Person,
];

#[test]
fn after_a_stop_the_screen_says_what_is_true_of_the_drive() {
    for reason in REASONS {
        for (after, words) in [
            (After::Unchanged, text::UNCHANGED),
            (After::Incomplete, text::INCOMPLETE),
            (After::Unclear, text::UNCLEAR),
        ] {
            let mut installer = working();
            act(&mut installer, Control::Stop);
            installer.report(Report::Stopped { reason, after });
            let all = texts(&installer).join(" ");
            assert!(all.starts_with(text::reason(reason).0), "{all}");
            assert_eq!(
                all.contains(text::NO_FILES),
                after == After::Incomplete && reason != Reason::DriveChanged
            );
            for each in [text::UNCHANGED, text::INCOMPLETE, text::UNCLEAR] {
                assert_eq!(all.contains(each), each == words, "{all}");
            }
            // The old consent is gone: the plan starts again without a drive.
            assert!(matches!(
                act(&mut installer, Control::ToPlan),
                Some(Request::Look)
            ));
            installer.set_drives(&[blank()]);
            assert_eq!(installer.screen(), Screen::Plan);
            assert!(!installer.has(Control::Install));
            // The next installation can be stopped again.
            act(&mut installer, Control::ChooseDrive);
            act(&mut installer, Control::Drive(0));
            act(&mut installer, Control::Install);
            assert!(installer.has(Control::Stop));
        }
    }
}

#[test]
fn stop_is_asked_once_and_not_during_the_last_writes() {
    let mut installer = working();
    for part in Part::ALL {
        installer.report(Report::Working {
            part,
            done: 0,
            total: 1,
        });
        assert_eq!(installer.has(Control::Stop), part != Part::Finish);
    }
    let mut installer = working();
    assert!(matches!(
        act(&mut installer, Control::Stop),
        Some(Request::Stop)
    ));
    assert!(act(&mut installer, Control::Stop).is_none());
    // It ends only when the writer says so.
    assert!(matches!(installer.screen(), Screen::Working { .. }));
    assert!(texts(&installer).contains(&text::STOPPING.to_string()));
}

#[test]
fn progress_does_not_take_the_stop_button_away_under_the_pointer() {
    let mut installer = working();
    let now = seen(&mut installer);
    let stop = Some(Control::Stop);
    installer.pointer(stop, true, false, now);
    installer.report(Report::Working {
        part: Part::Write,
        done: 1,
        total: 9,
    });
    assert!(matches!(
        installer.pointer(stop, false, true, now),
        Some(Request::Stop)
    ));
}

/// The plan with a drive, not on the screen yet.
fn planned() -> Installer {
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(0));
    installer
}

#[test]
fn consent_counts_only_a_second_after_the_plan_was_visible() {
    let install = Some(Control::Install);
    let press = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: Default::default(),
    };
    let mut installer = planned();
    // Not on the screen: no press, no key and no move of the focus.
    installer.pointer(install, true, false, 9 * SECOND);
    assert!(installer.key(press, 9 * SECOND).is_none());
    installer.painted(9 * SECOND, false);
    assert!(installer.activate(Control::Install, 99 * SECOND).is_none());
    installer.painted(10 * SECOND, true);
    // The press from before does not count now.
    assert!(installer
        .pointer(install, false, true, 12 * SECOND)
        .is_none());
    assert_eq!(installer.screen(), Screen::Plan);

    let mut installer = planned();
    installer.painted(10 * SECOND, true);
    installer.painted(10 * SECOND + 5, true);
    assert!(installer
        .activate(Control::Install, 11 * SECOND - 1)
        .is_none());
    assert!(installer.activate(Control::Install, 11 * SECOND).is_some());

    // On a black screen the time to read starts again.
    let mut installer = planned();
    installer.painted(10 * SECOND, true);
    installer.painted(20 * SECOND, false);
    installer.painted(30 * SECOND, true);
    assert!(installer.activate(Control::Install, 30 * SECOND).is_none());
}

#[test]
fn one_key_never_chooses_and_agrees() {
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    tab_to(&mut installer, Control::Drive(0));
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    // The second press opens the choice again; it does not install.
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    assert_eq!(installer.screen(), Screen::Where);
    act(&mut installer, Control::Back);
    tab_to(&mut installer, Control::Install);
    let now = seen(&mut installer);
    let held = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Repeat,
        modifiers: Default::default(),
    };
    assert!(installer.key(held, now).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
}

#[test]
fn a_release_on_another_place_does_nothing() {
    let mut installer = planned();
    let now = seen(&mut installer);
    let install = Some(Control::Install);
    installer.pointer(install, true, false, now);
    assert!(installer.pointer(None, false, true, now).is_none());
    assert!(installer.pointer(install, false, true, now).is_none());
    let other = Some(Control::ChooseDrive);
    installer.pointer(other, true, false, now);
    assert!(installer.pointer(install, false, true, now).is_none());
    installer.pointer(install, true, false, now);
    installer.cancel();
    assert!(installer.pointer(install, false, true, now).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
}

#[test]
fn a_new_list_never_puts_another_drive_under_a_press_or_the_focus() {
    let other = drive(9, "Second drive", 512 * GB, Classification::Blank);
    let mut installer = installer(&[blank(), other]);
    act(&mut installer, Control::ChooseDrive);
    tab_to(&mut installer, Control::Drive(0));
    let now = seen(&mut installer);
    let first = Some(Control::Drive(0));
    installer.pointer(first, true, false, now);
    installer.set_drives(&[other, blank()]);
    assert_eq!(installer.focus(), None);
    let now = seen(&mut installer);
    assert!(installer.pointer(first, false, true, now).is_none());
    assert!(installer.chosen().is_none());
}

#[test]
fn a_small_drive_is_told_how_much_is_needed() {
    let need = install_plan::MIN_TARGET_SECTORS * 512;
    let words = text::why(Why::TooSmall);
    let number: u64 = words
        .as_str()
        .split_whitespace()
        .find_map(|word| word.parse().ok())
        .unwrap();
    // A drive of the size that stands there is large enough.
    assert!(number * 1_000_000 >= need && (number - 1) * 1_000_000 < need);
}

#[test]
fn a_change_of_the_drive_voids_the_choice() {
    let mut larger = blank();
    larger.capacity_sectors += 1;
    larger.entry.as_mut().unwrap().capacity_sectors += 1;
    let full = drive(1, "Internal drive", 512 * GB, Classification::Foreign);
    let mut unread = blank();
    unread.entry = None;
    for now in [
        vec![],
        vec![larger],
        vec![full],
        vec![unread],
        vec![blank(), blank()],
        vec![drive(8, "Internal drive", 512 * GB, Classification::Blank)],
    ] {
        let mut installer = installer(&[blank()]);
        act(&mut installer, Control::ChooseDrive);
        act(&mut installer, Control::Drive(0));
        tab_to(&mut installer, Control::Install);
        installer.set_drives(&now);
        assert!(!installer.has(Control::Install), "{now:?}");
        assert!(act(&mut installer, Control::Install).is_none());
        assert_ne!(installer.focus(), Some(Control::Install));
        assert!(texts(&installer).join(" ").contains("changed or is gone"));
    }
    // The same drive at another place in the list stays chosen.
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(0));
    installer.set_drives(&mixed());
    assert_eq!(installer.chosen().unwrap().0, 6);
    assert!(installer.has(Control::Install));
}

#[test]
fn progress_is_only_what_the_writer_reported() {
    let mut installer = working();
    let at = |part, done, total| Screen::Working { part, done, total };
    assert_eq!(installer.screen(), at(Part::Compare, 0, 0));
    // Keys and the pointer move nothing.
    let before = installer.screen();
    for each in [PhysicalKey::Tab, PhysicalKey::Escape, PhysicalKey::Down] {
        key(&mut installer, each);
    }
    assert_eq!(installer.screen(), before);
    installer.report(Report::Working {
        part: Part::Write,
        done: 2 * GB,
        total: 8 * GB,
    });
    assert!(texts(&installer).contains(&"2 GB / 8 GB".to_string()));
    // More than everything is never shown.
    installer.report(Report::Working {
        part: Part::Write,
        done: 9 * GB,
        total: 8 * GB,
    });
    assert_eq!(installer.screen(), at(Part::Write, 8 * GB, 8 * GB));
}

#[test]
fn a_name_is_short_and_has_no_control_characters() {
    for bad in ["", "  ", " a", "a\nb", "\u{7f}", "Drive 2", &"x".repeat(25)] {
        assert!(Name::new(bad).is_none(), "{bad:?}");
    }
    assert_eq!(Name::new("Schijf één").unwrap().as_str(), "Schijf één");
}

/// Every screen, with the longest names.
fn every_screen() -> Vec<Installer> {
    let long = |id, classification| drive(id, &"W".repeat(Name::MAX), 999 * GB, classification);
    let drives = [
        long(1, Classification::Blank),
        long(2, Classification::Unknown),
        long(3, Classification::Blank),
        long(4, Classification::Foreign),
    ];
    let mut all = vec![Installer::new(), installer(&drives)];
    let mut looking = Installer::new();
    act(&mut looking, Control::ChooseDrive);
    all.push(looking);
    let mut place = installer(&drives);
    act(&mut place, Control::ChooseDrive);
    all.push(place);
    let many: Vec<_> = (0..20)
        .map(|id| long(id + 1, Classification::Blank))
        .collect();
    let mut full = installer(&many);
    act(&mut full, Control::ChooseDrive);
    all.push(full);
    let mut second = installer(&drives);
    second.set_fits(1);
    act(&mut second, Control::ChooseDrive);
    act(&mut second, Control::Later);
    all.push(second);
    let mut chosen = installer(&drives);
    act(&mut chosen, Control::ChooseDrive);
    act(&mut chosen, Control::Drive(2));
    all.push(chosen);
    let mut write = working();
    write.report(Report::Working {
        part: Part::Write,
        done: GB,
        total: 8 * GB,
    });
    all.push(write);
    let mut finish = working();
    finish.report(Report::Working {
        part: Part::Finish,
        done: 0,
        total: 0,
    });
    all.push(finish);
    for reason in REASONS {
        let mut stopped = working();
        stopped.report(Report::Stopped {
            reason,
            after: After::Unclear,
        });
        all.push(stopped);
    }
    let mut complete = working();
    complete.report(Report::Complete);
    all.push(complete);
    all
}

#[test]
fn everything_fits_and_every_control_can_be_reached() {
    for (width, height, scale) in [
        (600, 440, 1),
        (640, 480, 1),
        (800, 500, 1),
        (1280, 720, 1),
        (1600, 1000, 2),
        (2560, 1440, 2),
    ] {
        for (index, mut installer) in every_screen().into_iter().enumerate() {
            installer.set_fits(fits(height, scale));
            let view = view(&installer, width, height, scale).unwrap();
            let (mut buttons, mut card) = (Vec::new(), Rect::default());
            view.items(&mut |item| {
                let r = item.bounds;
                let at = format!("screen {index} {width}x{height}: {:?}", item);
                assert!(r.x >= 0 && r.y >= 0, "{at}");
                assert!(r.x as u32 + r.width <= width, "{at}");
                assert!(r.y as u32 + r.height <= height, "{at}");
                if item.kind == Kind::Card {
                    card = r;
                } else if card.contains(r.x, r.y) {
                    // What begins in a card ends in it.
                    assert!(card.contains(r.x, r.y + r.height as i32), "{at}");
                }
                if let Kind::Button { control, .. } = item.kind {
                    if matches!(control, Control::Drive(_)) {
                        assert!(card.contains(r.x, r.y), "{at}");
                    }
                    assert!(r.width >= 24 * scale && r.height >= 24 * scale, "{at}");
                    let font = Font::new(Size::Body, Weight::Semibold, scale == 2);
                    assert!(font.measure(item.text) < r.width, "{at}");
                    buttons.push((control, r));
                }
            });
            // The screen has exactly the controls of the model.
            let mut shown: Vec<_> = buttons.iter().map(|b| format!("{:?}", b.0)).collect();
            let mut model: Vec<_> = controls(&installer)
                .iter()
                .map(|c| format!("{c:?}"))
                .collect();
            shown.sort();
            model.sort();
            assert_eq!(shown, model, "screen {index}");
            for (n, a) in buttons.iter().enumerate() {
                assert!(buttons[n + 1..].iter().all(|b| !a.1.intersects(b.1)));
            }
        }
    }
    assert!(view(&Installer::new(), 320, 240, 1).is_none());
}

#[test]
fn assistive_technology_gets_the_same_screen() {
    for mut installer in every_screen() {
        key(&mut installer, PhysicalKey::Tab);
        let has = !controls(&installer).is_empty();
        let view = view(&installer, 1280, 1440, 1).unwrap();
        let mut nodes: Vec<semantics::Node<'static>> = Vec::new();
        view.semantics(&mut |node| {
            nodes.push(semantics::Node {
                label: node.label.to_string().leak(),
                description: node.description.map(|text| &*text.to_string().leak()),
                id: node.id,
                parent: node.parent,
                role: node.role,
                states: node.states,
                actions: node.actions,
                bounds: node.bounds,
                range: node.range,
                live: node.live,
                level: node.level,
                ..Default::default()
            });
        });
        semantics::validate(&nodes, (1280, 1440)).unwrap();
        let mut shown = Vec::new();
        view.items(&mut |item| shown.push(item.text.to_string()));
        let told: Vec<_> = nodes[1..].iter().map(|node| node.label).collect();
        assert_eq!(told, shown);
        // The one node with the focus is the button that Enter activates.
        let focused: Vec<_> = nodes
            .iter()
            .filter(|node| node.states.contains(semantics::States::FOCUSED))
            .collect();
        assert_eq!(focused.len(), usize::from(has));
        assert!(focused
            .iter()
            .all(|node| node.actions == semantics::Actions::ACTIVATE));
    }
}

#[test]
fn draws_every_screen_in_every_theme() {
    let mut pixels = vec![0; 1280 * 720];
    for installer in every_screen() {
        for palette in [
            theme::ORBITAAL_DARK,
            theme::ORBITAAL_LIGHT,
            theme::ORBITAAL_CONTRAST,
        ] {
            let mut canvas = Canvas::new(Rect::new(0, 0, 1280, 720), &mut pixels).unwrap();
            view(&installer, 1280, 720, 1)
                .unwrap()
                .draw(&mut canvas, palette);
            assert!(pixels.contains(&palette.text));
        }
    }
}

#[test]
fn every_card_names_its_own_drive_and_the_pages_show_each_once() {
    let names = ["First drive", "Second drive", "Third drive", "Old drive"];
    let drives: Vec<_> = (0..20)
        .map(|n| {
            drive(
                n + 1,
                names[n as usize % 4],
                (n as u64 + 1) * GB,
                Classification::Blank,
            )
        })
        .collect();
    let mut installer = installer(&drives);
    act(&mut installer, Control::ChooseDrive);
    assert!(texts(&installer).contains(&text::MORE_DRIVES.to_string()));
    let mut cards = Vec::new();
    let page = |installer: &Installer, cards: &mut Vec<String>| {
        view(installer, 1280, 720, 1).unwrap().items(&mut |item| {
            if item.kind == Kind::Card {
                cards.push(item.text.to_string());
            }
        });
    };
    page(&installer, &mut cards);
    let first = cards.clone();
    while installer.has(Control::Later) {
        act(&mut installer, Control::Later);
        page(&installer, &mut cards);
    }
    let expected: Vec<_> = (0..16)
        .map(|n| format!("{} {}, {} GB", names[n % 4], n / 4 + 1, n + 1))
        .collect();
    assert_eq!(cards, expected);
    while installer.has(Control::Earlier) {
        act(&mut installer, Control::Earlier);
    }
    cards.clear();
    page(&installer, &mut cards);
    assert_eq!(cards, first);
}

#[test]
fn escape_goes_back_and_a_shortcut_does_nothing() {
    use ui_core::KeyboardModifiers;
    let mut installer = planned();
    tab_to(&mut installer, Control::Install);
    let now = seen(&mut installer);
    let shortcut = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: true,
            ..Default::default()
        },
    };
    assert!(shortcut.modifiers.control());
    assert!(installer.key(shortcut, now).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
    act(&mut installer, Control::ChooseDrive);
    key(&mut installer, PhysicalKey::Escape);
    assert_eq!(installer.screen(), Screen::Plan);
    assert!(installer.has(Control::Install));
}

#[test]
fn the_bar_and_the_parts_show_how_far_the_work_is() {
    let mut installer = working();
    installer.report(Report::Working {
        part: Part::Verify,
        done: 1,
        total: 4,
    });
    let view = view(&installer, 1280, 720, 1).unwrap();
    let mut pixels = vec![0; 1280 * 720];
    let screen = Rect::new(0, 0, 1280, 720);
    let palette = theme::ORBITAAL_CONTRAST;
    view.draw(&mut Canvas::new(screen, &mut pixels).unwrap(), palette);
    let mut bar = Rect::default();
    view.items(&mut |item| {
        if matches!(item.kind, Kind::Progress { .. }) {
            bar = item.bounds;
        }
    });
    let row = (bar.y as u32 + bar.height / 2) * 1280 + bar.x as u32;
    let row = &pixels[row as usize..][..bar.width as usize];
    let filled = row.iter().filter(|p| **p == palette.accent).count();
    assert!(
        filled.abs_diff(row.len() / 4) <= 2,
        "{filled} of {}",
        row.len()
    );
    let mut told = Vec::new();
    view.semantics(&mut |node| {
        if let Some(text) = node.description {
            told.push(text.to_string());
        }
    });
    assert_eq!(told, ["Done", "Done", "Now", "Still to come"]);
}
