//! What a person can do on the installer screens, and what stands there.
use install_plan::{execute_allowed, Classification, DiskEntry, DiskIdentity};
use nieuw_os_graphics::{theme, Canvas, Font, Rect, Size, Weight};
use nieuw_os_installer::{
    model::{Control, Drive, Installer, Name, Part, Reason, Report, Request, Screen, Why},
    render::{fits, view, Kind},
    text,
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
    installer.set_fits(16);
    installer.set_drives(drives);
    installer
}
fn key(installer: &mut Installer, key: PhysicalKey) -> Option<Request> {
    let event = |action| KeyboardEvent {
        key,
        action,
        modifiers: Default::default(),
    };
    let request = installer.key(event(KeyAction::Press));
    assert!(installer.key(event(KeyAction::Release)).is_none());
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
    assert!(installer.pointer(hit, true, false).is_none());
    installer.pointer(hit, false, true)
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
    installer.activate(Control::ChooseDrive);
    installer.activate(Control::Drive(0));
    assert!(installer.activate(Control::Install).is_some());
    installer
}

#[test]
fn only_an_empty_drive_that_is_large_enough_has_a_control() {
    let mut installer = installer(&mixed());
    installer.activate(Control::ChooseDrive);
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
        assert!(installer.activate(Control::Drive(index)).is_none());
        assert_eq!(installer.screen(), Screen::Where);
        assert!(installer.chosen().is_none());
    }
}

#[test]
fn two_drives_with_one_identity_cannot_be_chosen() {
    let mut installer = installer(&[blank(), blank()]);
    installer.activate(Control::ChooseDrive);
    assert_eq!(installer.refusal(0), Some(Why::Twice));
    assert_eq!(installer.refusal(1), Some(Why::Twice));
    assert!(!installer.has(Control::Drive(0)));
}

#[test]
fn the_whole_path_works_with_the_keyboard_only() {
    let mut installer = installer(&mixed());
    tab_to(&mut installer, Control::ChooseDrive);
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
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
fn enter_twice_or_held_does_not_agree() {
    let mut installer = installer(&[blank()]);
    installer.activate(Control::ChooseDrive);
    tab_to(&mut installer, Control::Drive(0));
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    // The second press opens the choice again; it does not install.
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    assert_eq!(installer.screen(), Screen::Where);
    installer.activate(Control::Back);
    tab_to(&mut installer, Control::Install);
    let held = KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Repeat,
        modifiers: Default::default(),
    };
    assert!(installer.key(held).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
}

#[test]
fn a_release_on_another_place_does_nothing() {
    let mut installer = installer(&[blank()]);
    installer.activate(Control::ChooseDrive);
    installer.activate(Control::Drive(0));
    let install = Some(Control::Install);
    installer.pointer(install, true, false);
    assert!(installer.pointer(None, false, true).is_none());
    assert!(installer.pointer(install, false, true).is_none());
    installer.pointer(install, true, false);
    installer.cancel();
    assert!(installer.pointer(install, false, true).is_none());
    assert_eq!(installer.screen(), Screen::Plan);
}

#[test]
fn the_start_button_names_the_drive() {
    let other = drive(9, "Internal drive", 1000 * GB, Classification::Blank);
    let mut installer = installer(&[blank(), other]);
    installer.activate(Control::ChooseDrive);
    installer.activate(Control::Drive(1));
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
        installer.activate(Control::ChooseDrive);
        installer.activate(Control::Drive(0));
        tab_to(&mut installer, Control::Install);
        installer.set_drives(&now);
        assert!(!installer.has(Control::Install), "{now:?}");
        assert!(installer.activate(Control::Install).is_none());
        assert_ne!(installer.focus(), Some(Control::Install));
        assert!(texts(&installer).join(" ").contains("changed or is gone"));
    }
    // The same drive at another place in the list stays chosen.
    let mut installer = installer(&[blank()]);
    installer.activate(Control::ChooseDrive);
    installer.activate(Control::Drive(0));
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
fn stop_is_asked_once_and_ends_only_when_the_writer_says_so() {
    let mut installer = working();
    assert!(matches!(
        installer.activate(Control::Stop),
        Some(Request::Stop)
    ));
    assert!(installer.activate(Control::Stop).is_none());
    assert!(matches!(installer.screen(), Screen::Working { .. }));
    assert!(texts(&installer).contains(&text::STOPPING.to_string()));
}

#[test]
fn after_a_stop_the_screen_says_what_is_true_of_the_drive() {
    for reason in [
        Reason::DriveChanged,
        Reason::MediumUnreadable,
        Reason::DriveErrors,
        Reason::Interrupted,
        Reason::Person,
    ] {
        for (unchanged, resumable) in [(true, false), (false, false), (false, true)] {
            let mut installer = working();
            installer.report(Report::Stopped {
                reason,
                unchanged,
                resumable,
            });
            let all = texts(&installer);
            assert_eq!(all[0], text::reason(reason).0);
            assert_eq!(all.contains(&text::UNCHANGED.to_string()), unchanged);
            assert_eq!(all.join(" ").contains("not complete yet"), !unchanged);
            assert_eq!(installer.has(Control::Resume), resumable);
            // The old consent is gone: the plan starts again without a drive.
            assert!(matches!(
                installer.activate(Control::ToPlan),
                Some(Request::Look)
            ));
            installer.set_drives(&[blank()]);
            assert_eq!(installer.screen(), Screen::Plan);
            assert!(!installer.has(Control::Install));
        }
    }
}

#[test]
fn an_interrupted_installation_is_found_at_the_start() {
    let mut installer = installer(&[]);
    installer.report(Report::Complete);
    assert_eq!(installer.screen(), Screen::Plan);
    installer.report(Report::Stopped {
        reason: Reason::Interrupted,
        unchanged: false,
        resumable: true,
    });
    tab_to(&mut installer, Control::Resume);
    assert!(matches!(
        key(&mut installer, PhysicalKey::Enter),
        Some(Request::Resume)
    ));
    assert!(matches!(installer.screen(), Screen::Working { .. }));
}

#[test]
fn a_name_is_short_and_has_no_control_characters() {
    for bad in ["", "  ", "a\nb", "\u{7f}", &"x".repeat(25)] {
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
    looking.activate(Control::ChooseDrive);
    all.push(looking);
    let mut place = installer(&drives);
    place.activate(Control::ChooseDrive);
    all.push(place);
    let mut second = installer(&drives);
    second.set_fits(1);
    second.activate(Control::ChooseDrive);
    second.activate(Control::Later);
    all.push(second);
    let mut chosen = installer(&drives);
    chosen.activate(Control::ChooseDrive);
    chosen.activate(Control::Drive(2));
    all.push(chosen);
    let mut write = working();
    write.report(Report::Working {
        part: Part::Write,
        done: GB,
        total: 8 * GB,
    });
    all.push(write);
    for resumable in [false, true] {
        let mut stopped = working();
        stopped.report(Report::Stopped {
            reason: Reason::DriveErrors,
            unchanged: false,
            resumable,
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
        assert_eq!(focused.len(), 1);
        assert!(focused[0].actions == semantics::Actions::ACTIVATE);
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
