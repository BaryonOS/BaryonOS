//! What a person can do on the installer screens, and what stands there.
use install_plan::{
    execute_allowed, parts::Kind as Part, parts::Row, wire::NoRows, wire::Place, wire::Port,
    wire::Tail, wire::Unusable, wire::ROWS, Classification, DiskEntry, DiskIdentity,
};
use nieuw_os_graphics::{text::labels::UI, theme, Canvas, Font, Rect, Size, Weight};
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ as SECOND;
use nieuw_os_window_session::install::{
    render::{fits, installer_scale, paginate, view, Kind},
    text, Cannot, Control, Drive, Failure, Installer, Left, Message, Name, Progress, Reason,
    Request, Screen, Stage, Stopped, Why, LICENCE, STAGES, TAG,
};
use std::sync::atomic::{AtomicU32, Ordering};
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
        port: Port::Unknown,
        tail: None,
        unusable: None,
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
/// As it arrives: through the bytes of the message.
fn hear(installer: &mut Installer, message: Message) {
    assert!(answer(installer, message).is_none());
}
fn answer(installer: &mut Installer, message: Message) -> Option<Request> {
    installer.hear(Message::decode(&message.encode()).unwrap())
}
/// The service says that the chosen drive is still the same.
fn same(installer: &mut Installer, request: Option<Request>) -> Option<Request> {
    match request {
        Some(Request::Again(list, index)) => {
            assert_eq!(installer.screen(), Screen::Again);
            answer(installer, Message::Again { list, index })
        }
        other => other,
    }
}
fn place(list: u32, index: usize, total: usize) -> Place {
    Place {
        list,
        index: index as u8,
        total: total as u8,
    }
}
fn list(installer: &mut Installer, drives: &[Drive]) {
    static LIST: AtomicU32 = AtomicU32::new(0);
    let number = LIST.fetch_add(1, Ordering::Relaxed);
    if drives.is_empty() {
        hear(installer, Message::NoDrives(number));
    }
    for (index, drive) in drives.iter().enumerate() {
        let place = place(number, index, drives.len());
        hear(installer, Message::Drive(place, *drive));
    }
}
/// A row as it comes from the service.
fn row(kind: Option<Part>, sectors: u64, name: &str) -> Row {
    let mut bytes = [0; install_plan::wire::LEN];
    let kinds = [
        None,
        Some(Part::Start),
        Some(Part::Reserved),
        Some(Part::Recovery),
        Some(Part::Content),
        Some(Part::Member),
        Some(Part::Baryon),
        Some(Part::Unknown),
    ];
    // List 0, disk 0, row 0 of 1.
    (bytes[0], bytes[8]) = (13, 1);
    bytes[10] = kinds.iter().position(|each| *each == kind).unwrap() as u8;
    bytes[11..19].copy_from_slice(&sectors.to_le_bytes());
    for (at, letter) in name.encode_utf16().enumerate() {
        bytes[19 + 2 * at..21 + 2 * at].copy_from_slice(&letter.to_le_bytes());
    }
    match Message::decode(&bytes) {
        Some(Message::Row { row, .. }) => row,
        other => panic!("{other:?}"),
    }
}
/// Open the page of the drive at `index`; gives the list and the place that are asked for.
fn look_inside(installer: &mut Installer, index: usize) -> (u32, u8) {
    act(installer, Control::ChooseDrive);
    let Some(Request::Inside(list, place, 0)) = act(installer, Control::Inside(index)) else {
        panic!("no question");
    };
    assert_eq!(usize::from(place), index);
    (list, place)
}
/// The answer of a service with these rows, from `first` on.
fn tell(installer: &mut Installer, (list, index): (u32, u8), rows: &[Row], first: usize) {
    for (at, row) in rows.iter().enumerate().skip(first).take(ROWS) {
        hear(
            installer,
            Message::Row {
                list,
                index,
                at: at as u16,
                total: rows.len() as u16,
                row: *row,
            },
        );
    }
}
fn work(installer: &mut Installer, stage: Stage, done: u64, total: u64) {
    hear(installer, Message::Working(Progress { stage, done, total }));
}
fn stop(installer: &mut Installer, why: Failure, left: Left) {
    hear(installer, Message::Stopped(Stopped { why, left }));
}
fn installer(drives: &[Drive]) -> Installer {
    let mut installer = Installer::new();
    installer.set_fits(fits(720, 1));
    paginate(&mut installer, 1280, 720, 1);
    list(&mut installer, drives);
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
    let request = installer.activate(control, now);
    if matches!(installer.screen(), Screen::Licence(0)) && control == Control::ChooseDrive {
        return act(installer, Control::Accept);
    }
    same(installer, request)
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
    same(installer, request)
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
    let request = installer.pointer(hit, false, true, now);
    same(installer, request)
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
    // The silence counts from the first look at the clock after the consent.
    installer.tick(2 * SECOND);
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
            Some(Why::NotEmpty),
            Some(Why::TooSmall),
            Some(Why::Unreadable),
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
    // Also when the other one is on another page.
    let mut many: Vec<_> = (0..16)
        .map(|id| drive(id + 1, "Drive", 512 * GB, Classification::Blank))
        .collect();
    many[15] = many[0];
    list(&mut installer, &many);
    assert_eq!(installer.refusal(0), Some(Why::Twice));
    assert_eq!(installer.refusal(1), None);
}

#[test]
fn the_whole_path_works_with_the_keyboard_only() {
    let mut installer = installer(&mixed());
    tab_to(&mut installer, Control::ChooseDrive);
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    tab_to(&mut installer, Control::Accept);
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
    work(&mut installer, Stage::Scan, 0, 1);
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
    assert!(click(&mut installer, Control::Accept).is_none());
    assert!(click(&mut installer, Control::Drive(0)).is_none());
    let Some(Request::Install(consent)) = click(&mut installer, Control::Install) else {
        panic!("no consent");
    };
    assert!(execute_allowed(&[blank().entry.unwrap()], consent));
    hear(&mut installer, Message::Complete);
    assert!(matches!(
        click(&mut installer, Control::Shutdown),
        Some(Request::Shutdown)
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
        all.contains(&format!("{} Internal drive (2)", UI.ins_install_on())),
        "{all:?}"
    );
    assert!(
        all.contains(&"Internal drive (2), 1 TB".to_string()),
        "{all:?}"
    );
    assert!(all.contains(&UI.ins_nothing_written().to_string()));
    assert!(all.contains(&UI.ins_read_first().to_string()));
}

const FAILURES: [Failure; 6] = [
    Failure::Changed,
    Failure::NotBlank,
    Failure::Medium,
    Failure::Disk,
    Failure::Differs,
    Failure::Cancelled,
];

#[test]
fn after_a_stop_the_screen_says_what_is_true_of_the_drive() {
    for why in FAILURES {
        for (left, words) in [
            (Left::Unchanged, UI.ins_unchanged()),
            (Left::Incomplete, UI.ins_incomplete()),
            (Left::Unclear, UI.ins_unclear()),
        ] {
            let mut installer = working();
            act(&mut installer, Control::Stop);
            stop(&mut installer, why, left);
            let all = texts(&installer).join(" ");
            assert!(
                all.starts_with(text::reason(Reason::Writer(why)).0),
                "{all}"
            );
            assert_eq!(
                all.contains(UI.ins_no_files()),
                left == Left::Incomplete && why != Failure::Changed
            );
            for each in [UI.ins_unchanged(), UI.ins_incomplete(), UI.ins_unclear()] {
                assert_eq!(all.contains(each), each == words, "{all}");
            }
            assert_eq!(all.contains(UI.ins_try_again()), left != Left::Unclear);
            // The right to write is given once in a start. What may be complete must not
            // start with the installation drive in.
            let end = if left == Left::Unclear {
                Control::Shutdown
            } else {
                Control::Restart
            };
            assert_eq!(controls(&installer), [end]);
        }
    }
}

#[test]
fn stop_is_asked_once_and_not_during_the_last_writes() {
    let mut installer = working();
    // Before the first report the request would come before the consent.
    assert!(!installer.has(Control::Stop));
    for part in STAGES {
        work(&mut installer, part, 0, 1);
        assert_eq!(installer.has(Control::Stop), part != Stage::Finish);
    }
    let mut installer = working();
    work(&mut installer, Stage::Scan, 0, 1);
    assert!(matches!(
        act(&mut installer, Control::Stop),
        Some(Request::Stop)
    ));
    assert!(act(&mut installer, Control::Stop).is_none());
    // It ends only when the writer says so.
    assert!(matches!(installer.screen(), Screen::Working(_)));
    assert!(texts(&installer).contains(&UI.ins_stopping().to_string()));
}

#[test]
fn progress_does_not_take_the_stop_button_away_under_the_pointer() {
    let mut installer = working();
    work(&mut installer, Stage::Write, 0, 9);
    let now = seen(&mut installer);
    let stop = Some(Control::Stop);
    installer.pointer(stop, true, false, now);
    work(&mut installer, Stage::Write, 1, 9);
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
fn the_plan_can_be_left_without_a_choice_and_never_together_with_a_consent() {
    // Without and with a chosen drive.
    let mut open = installer(&[blank()]);
    seen(&mut open);
    for mut plan in [open, planned()] {
        assert_eq!(plan.screen(), Screen::Plan);
        assert_eq!(controls(&plan).last(), Some(&Control::Shutdown));
        assert_ne!(plan.focus(), Some(Control::Shutdown));
        assert!(matches!(
            act(&mut plan, Control::Shutdown),
            Some(Request::Shutdown)
        ));
        // From here on there is no consent.
        assert_eq!(controls(&plan), [Control::Shutdown]);
        assert!(act(&mut plan, Control::Install).is_none());
        assert!(texts(&plan)
            .iter()
            .any(|text| text == UI.ins_shutting_down()));
    }
    // And after a consent there is no way to shut down from the plan.
    let mut agreed = planned();
    assert!(matches!(
        act(&mut agreed, Control::Install),
        Some(Request::Install(_))
    ));
    assert!(act(&mut agreed, Control::Shutdown).is_none());
    // A computer that cannot shut down gives the plan back.
    let mut stays = planned();
    act(&mut stays, Control::Shutdown);
    seen(&mut stays);
    stays.restart_refused();
    assert!(controls(&stays).contains(&Control::Install));
    // Not before the page with Install is on the screen again.
    assert!(stays.activate(Control::Install, 3 * SECOND).is_none());
    assert!(texts(&stays)
        .iter()
        .any(|text| text == UI.ins_no_shutdown()));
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
    list(&mut installer, &[other, blank()]);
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
fn losing_the_target_shows_the_warning_then_checks_again() {
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(0));
    list(&mut installer, &[]);
    assert!(texts(&installer).join(" ").contains(UI.ins_lost()));
    assert!(matches!(
        act(&mut installer, Control::ChooseDrive),
        Some(Request::Look)
    ));
    list(&mut installer, &[]);
    assert_eq!(installer.screen(), Screen::Cannot(Cannot::NoDrive));
    assert!(!installer.has(Control::Install));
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
        list(&mut installer, &now);
        assert!(!installer.has(Control::Install), "{now:?}");
        assert!(act(&mut installer, Control::Install).is_none());
        assert_ne!(installer.focus(), Some(Control::Install));
        assert!(texts(&installer).join(" ").contains(UI.ins_lost()));
    }
    // The same drive at another place in the list stays chosen.
    let mut installer = installer(&[blank()]);
    act(&mut installer, Control::ChooseDrive);
    act(&mut installer, Control::Drive(0));
    list(&mut installer, &mixed());
    assert_eq!(installer.chosen().unwrap().0, 6);
    assert!(installer.has(Control::Install));
}

#[test]
fn progress_is_only_what_the_writer_reported() {
    let mut installer = working();
    let at = |stage, done, total| Screen::Working(Progress { stage, done, total });
    assert_eq!(installer.screen(), at(Stage::Scan, 0, 0));
    // Keys and the pointer move nothing.
    let before = installer.screen();
    for each in [PhysicalKey::Tab, PhysicalKey::Escape, PhysicalKey::Down] {
        key(&mut installer, each);
    }
    assert_eq!(installer.screen(), before);
    work(&mut installer, Stage::Write, 2 * GB, 8 * GB);
    assert!(texts(&installer).contains(&"2 GB / 8 GB".to_string()));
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
    for refused in [false, true] {
        let mut licence = installer(&drives);
        key(&mut licence, PhysicalKey::Enter);
        assert_eq!(licence.screen(), Screen::Licence(0));
        if refused {
            act(&mut licence, Control::Shutdown);
            licence.restart_refused();
        } else {
            act(&mut licence, Control::Later);
        }
        all.push(licence);
    }
    let mut place = installer(&drives);
    act(&mut place, Control::ChooseDrive);
    all.push(place);
    let wide = "W".repeat(36);
    let rows = [row(Some(Part::Member), 999 * GB, &wide); 20];
    for answer in 0..4 {
        let mut inside = installer(&drives);
        let ask = look_inside(&mut inside, 1);
        if answer == 1 {
            tell(&mut inside, ask, &rows, 0);
        }
        if answer == 2 {
            tell(&mut inside, ask, &rows, 0);
            let Some(Request::Inside(_, _, first)) = act(&mut inside, Control::Later) else {
                panic!("no next page");
            };
            tell(&mut inside, ask, &rows, first.into());
        }
        if answer == 3 {
            let (list, index) = ask;
            let why = NoRows::Other;
            hear(&mut inside, Message::NoRows { list, index, why });
        }
        all.push(inside);
    }
    let mut again = installer(&[drive(1, "Drive", GB, Classification::Interrupted)]);
    act(&mut again, Control::ChooseDrive);
    all.push(again);
    let many: Vec<_> = (0..16)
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
    // The same with what the kernel says about each drive.
    let told: Vec<_> = (drives.iter().zip(["12345678", "WWWWWWWW", "", "87654321"]))
        .map(|(drive, tail)| Drive {
            port: Port::Virtual,
            tail: Tail::new(tail),
            ..*drive
        })
        .collect();
    let mut told = installer(&told);
    act(&mut told, Control::ChooseDrive);
    all.push(told);
    for screen in [Screen::Plan, Screen::Again] {
        let mut chosen = installer(&[known(1, &"W".repeat(Name::MAX), "WWWWWWWW")]);
        act(&mut chosen, Control::ChooseDrive);
        act(&mut chosen, Control::Drive(0));
        if screen == Screen::Again {
            let now = seen(&mut chosen);
            chosen.activate(Control::Install, now);
        }
        assert_eq!(chosen.screen(), screen);
        all.push(chosen);
    }
    for why in [
        Unusable::WrongAnswer,
        Unusable::SectorSize,
        Unusable::Unprotected,
        Unusable::Form,
    ] {
        let closed = Drive {
            entry: None,
            unusable: Some(why),
            ..known(1, &"W".repeat(Name::MAX), "WWWWWWWW")
        };
        let mut closed = installer(&[closed]);
        act(&mut closed, Control::ChooseDrive);
        all.push(closed);
    }
    for refused in [false, true] {
        let mut leaving = installer(&drives);
        act(&mut leaving, Control::ChooseDrive);
        act(&mut leaving, Control::Drive(2));
        act(&mut leaving, Control::Shutdown);
        if refused {
            leaving.restart_refused();
        }
        all.push(leaving);
    }
    let mut write = working();
    work(&mut write, Stage::Write, GB, 8 * GB);
    all.push(write);
    let mut finish = working();
    work(&mut finish, Stage::Finish, 0, 6);
    all.push(finish);
    for why in FAILURES {
        let mut stopped = working();
        stop(&mut stopped, why, Left::Unclear);
        all.push(stopped);
    }
    let mut refused = working();
    refused.refused();
    all.push(refused);
    let mut looking = Installer::new();
    act(&mut looking, Control::ChooseDrive);
    looking.restart_refused();
    all.push(looking);
    let mut gone = Installer::new();
    gone.refused();
    all.push(gone);
    let mut silent = working();
    silent.tick(99 * SECOND);
    all.push(silent);
    let mut many = Installer::new();
    act(&mut many, Control::ChooseDrive);
    hear(&mut many, Message::TooMany(1));
    all.push(many);
    // Every reason, also with a line about a restart that did not begin.
    for reason in (0..=12).chain([128]) {
        for refused in [false, true] {
            let mut cannot = Installer::new();
            hear(&mut cannot, Message::Cannot(reason));
            if refused {
                act(&mut cannot, Control::Restart);
                cannot.restart_refused();
            }
            all.push(cannot);
        }
        let mut code = Installer::new();
        hear(&mut code, Message::Cannot(reason));
        act(&mut code, Control::Code);
        all.push(code);
    }
    let mut none = Installer::new();
    hear(&mut none, Message::NoDrives(1));
    all.push(none);
    let both = matching_media();
    all.push(installer(&both));
    let mut code = installer(&both);
    act(&mut code, Control::Code);
    all.push(code);
    let mut complete = working();
    hear(&mut complete, Message::Complete);
    complete.restart_refused();
    all.push(complete);
    let mut leaving = working();
    stop(&mut leaving, Failure::Disk, Left::Unclear);
    act(&mut leaving, Control::Shutdown);
    all.push(leaving);
    let mut stuck = working();
    stop(&mut stuck, Failure::Disk, Left::Unclear);
    stuck.restart_refused();
    all.push(stuck);
    all
}

#[test]
fn a_reason_of_the_loader_is_on_the_screen_with_its_code_and_no_way_to_install() {
    let codes = [
        "C0", "C1", "C5", "C5", "C2", "C3", "C6", "C6", "C0", "C4", "C4", "C7", "C8", "C9", "C10",
        "C0",
    ];
    for (reason, code) in codes.into_iter().enumerate().chain([(128, "D2")]) {
        let mut installer = Installer::new();
        let _ = installer.receive(false, TAG, &Message::Cannot(reason as u8).encode());
        let Screen::Cannot(why) = installer.screen() else {
            panic!("{reason}: {:?}", installer.screen());
        };
        assert_eq!(why.code(), code);
        assert_eq!(
            controls(&installer),
            [
                Control::Shutdown,
                Control::Restart,
                Control::Code,
                Control::Back
            ]
        );
        assert_eq!(installer.focus(), Some(Control::Shutdown));
        let shown = texts(&installer).join(" ");
        assert!(
            shown.contains(&format!("{} {code}", UI.ins_code())),
            "{shown}"
        );
        if code == "D2" {
            assert!(shown.contains("4096") && shown.contains("512"), "{shown}");
        }
        // Nobody asked a drive anything, so no drive is said not to answer.
        assert!(
            !shown.contains("does not answer") && !shown.contains("Deze schijf reageert niet"),
            "{shown}"
        );
        // Four reasons concern a chip that can hold the key of somebody's files.
        let warned = shown.contains(UI.ins_keep_chip());
        assert_eq!(warned, matches!(code, "C2" | "C3" | "C4" | "C8"), "{shown}");

        assert!(act(&mut installer, Control::Code).is_none());
        assert!(texts(&installer).contains(&code.to_string()));
        assert!(key(&mut installer, PhysicalKey::Escape).is_none());
        assert_eq!(installer.screen(), Screen::Cannot(why));
        assert!(act(&mut installer, Control::Back).is_none());
        // A choice asks the service again, which gives the same answer.
        let look = act(&mut installer, Control::ChooseDrive);
        assert!(matches!(look, Some(Request::Look)));
    }
}

#[test]
fn the_first_power_request_owns_the_screen_until_init_answers() {
    for (first, other) in [
        (Control::Restart, Control::Shutdown),
        (Control::Shutdown, Control::Restart),
    ] {
        let mut installer = Installer::new();
        hear(&mut installer, Message::Cannot(2));
        let page = installer.screen();
        assert!(act(&mut installer, first).is_some());
        assert!(click(&mut installer, other).is_none());
        assert!(act(&mut installer, first).is_none());
        assert!(act(&mut installer, Control::Code).is_none());
        assert!(key(&mut installer, PhysicalKey::Escape).is_none());
        assert_eq!(installer.screen(), page);
        assert_eq!(installer.shutting_down(), first == Control::Shutdown);

        installer.restart_refused();
        assert_eq!(installer.unrestarted(), Some(first));
        act(&mut installer, Control::Code);
        assert!(matches!(installer.screen(), Screen::Code(_)));
        assert_eq!(installer.unrestarted(), None);
        key(&mut installer, PhysicalKey::Escape);
        assert_eq!(installer.screen(), page);
        assert_eq!(installer.unrestarted(), Some(first));
        assert!(act(&mut installer, other).is_some());
        assert_eq!(installer.unrestarted(), None);
    }
}

#[test]
fn matching_installation_drives_are_explained_and_neither_can_be_chosen() {
    let mut page = installer(&matching_media());
    assert_eq!(page.focus(), Some(Control::Shutdown));
    let Screen::Cannot(reason) = page.screen() else {
        panic!()
    };
    assert_eq!(reason.code(), "D3");
    page.controls(|control| assert!(!matches!(control, Control::Drive(_) | Control::Install)));
    act(&mut page, Control::Code);
    assert_eq!(page.screen(), Screen::Code(reason));
}

fn matching_media() -> [Drive; 2] {
    let mut drives = [mixed()[0], blank()];
    for drive in &mut drives {
        drive.medium = true;
        drive.entry = None;
    }
    drives
}

#[test]
fn a_computer_with_only_the_installation_drive_says_so() {
    let mut medium = blank();
    medium.medium = true;
    let mut installer = Installer::new();
    list(&mut installer, &[medium]);
    let why = Screen::Cannot(Cannot::NoDrive);
    assert_eq!(installer.screen(), why);
    // The kernel finds a drive only at a start.
    assert_eq!(installer.focus(), Some(Control::Restart));
    assert!(matches!(
        act(&mut installer, Control::Restart),
        Some(Request::Restart)
    ));
    // That is no shutdown, and a list that comes now changes nothing.
    assert!(!installer.shutting_down());
    list(&mut installer, &[blank()]);
    assert_eq!(installer.screen(), why);
    installer.restart_refused();
    assert_eq!(installer.unrestarted(), Some(Control::Restart));
}

#[test]
fn everything_fits_and_every_control_can_be_reached() {
    for (width, height, scale) in [
        (600, 440, 1),
        (640, 480, 1),
        (800, 500, 1),
        (1280, 720, 1),
        (1920, 1080, 1),
        (1600, 1000, 2),
        (2560, 1440, 2),
    ] {
        let effective = installer_scale(width, height, scale);
        for (index, mut installer) in every_screen().into_iter().enumerate() {
            installer.set_fits(fits(height, effective));
            paginate(&mut installer, width, height, scale);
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
                    assert!(
                        r.width >= 24 * effective && r.height >= 24 * effective,
                        "{at}"
                    );
                    let font = Font::new(Size::Body, Weight::Semibold, effective == 2);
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
                let (control, r) = *a;
                let hit = view.hit(r.x + (r.width / 2) as i32, r.y + (r.height / 2) as i32);
                assert_eq!(hit, Some(control), "screen {index} {width}x{height}");
            }
        }
    }
    assert!(view(&Installer::new(), 320, 240, 1).is_none());
}

#[test]
fn automatic_full_hd_matches_explicit_double_scale_on_every_screen() {
    assert_eq!(installer_scale(1280, 720, 1), 1);
    assert_eq!(installer_scale(1920, 1080, 1), 2);
    assert_eq!(installer_scale(1920, 1080, 2), 2);
    for (index, mut installer) in every_screen().into_iter().enumerate() {
        installer.set_fits(fits(1080, 2));
        paginate(&mut installer, 1920, 1080, 1);
        let layout = |scale| {
            let mut rows = Vec::new();
            view(&installer, 1920, 1080, scale)
                .unwrap()
                .items(&mut |item| {
                    rows.push((item.kind, item.bounds, item.text.to_owned()));
                });
            rows
        };
        assert_eq!(layout(1), layout(2), "screen {index}");
        for invalid in [0, 3, u32::MAX] {
            assert!(view(&installer, 1920, 1080, invalid).is_none());
        }
    }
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
    let drives: Vec<_> = (0..16)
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
        .map(|n| format!("{} ({}), {} GB", names[n % 4], n / 4 + 1, n + 1))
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
    work(&mut installer, Stage::Check, 1, 4);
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
    assert_eq!(
        told,
        [UI.ins_done(), UI.ins_done(), UI.ins_now(), UI.ins_to_come()]
    );
}

#[test]
fn a_list_counts_only_when_it_is_complete() {
    let mut installer = Installer::new();
    installer.set_fits(2);
    act(&mut installer, Control::ChooseDrive);
    let second = drive(9, "Second drive", 512 * GB, Classification::Blank);
    hear(&mut installer, Message::Drive(place(500, 1, 2), second));
    hear(&mut installer, Message::Drive(place(500, 1, 2), second));
    assert!(!installer.looked() && installer.drives().next().is_none());
    assert_eq!(
        controls(&installer),
        [Control::Look, Control::Back, Control::Restart]
    );
    // A newer list starts over; the rest of the old one does not complete it.
    hear(&mut installer, Message::Drive(place(501, 0, 2), blank()));
    assert!(!installer.looked());
    hear(&mut installer, Message::Drive(place(501, 1, 2), second));
    assert!(installer.looked());
    assert_eq!(installer.drives().count(), 2);
    act(&mut installer, Control::Drive(1));
    assert!(installer.has(Control::Install));
    // While the next list arrives there is nothing to agree to.
    hear(&mut installer, Message::Drive(place(502, 0, 2), second));
    assert!(!installer.has(Control::Install));
    hear(&mut installer, Message::Drive(place(502, 1, 2), blank()));
    assert_eq!(installer.chosen().unwrap().0, 0);
}

#[test]
fn only_a_refusal_before_the_first_answer_says_that_nothing_was_written() {
    let mut installer = working();
    installer.refused();
    let all = texts(&installer).join(" ");
    assert!(all.contains(text::reason(Reason::Refused).0) && all.contains(UI.ins_unchanged()));

    // The service cannot say it, and after its first answer nobody can.
    let mut installer = working();
    hear(&mut installer, Message::Refused);
    assert!(matches!(installer.screen(), Screen::Working(_)));
    work(&mut installer, Stage::Write, 1, 9);
    installer.refused();
    assert!(matches!(installer.screen(), Screen::Working(_)));
}

#[test]
fn an_installer_that_ended_before_the_work_never_leaves_a_page_without_a_way_out() {
    // It never answered, or it ended while the person was choosing.
    let mut looking = Installer::new();
    act(&mut looking, Control::ChooseDrive);
    assert!(matches!(
        act(&mut looking, Control::Restart),
        Some(Request::Restart)
    ));
    // A restart that may have begun leaves nothing to agree to.
    list(&mut looking, &[blank()]);
    assert!(!looking.looked() && looking.drives().next().is_none());
    looking.restart_refused();
    assert!(texts(&looking).contains(&UI.ins_no_restart().to_string()));
    let mut found = Installer::new();
    act(&mut found, Control::ChooseDrive);
    act(&mut found, Control::Restart);
    found.restart_refused();
    list(&mut found, &[blank()]);
    assert!(found.has(Control::Drive(0)) && !found.has(Control::Restart));
    hear(&mut found, Message::TooMany(9));
    assert!(found.too_many() && !found.has(Control::Restart));
    // It also ends with the consent under way: init answers both.
    let mut crossed = working();
    crossed.refused();
    assert_eq!(controls(&crossed), [Control::ToPlan, Control::Restart]);
    for mut installer in [Installer::new(), looking, planned(), crossed] {
        // Only init knows it.
        hear(&mut installer, Message::Refused);
        assert!(!texts(&installer).join(" ").contains(UI.ins_none_written()));
        installer.refused();
        let all = texts(&installer).join(" ");
        assert!(all.contains(UI.ins_gone()) && all.contains(UI.ins_none_written()));
        assert_eq!(controls(&installer), [Control::Restart]);
        // A late list does not bring the choice back.
        list(&mut installer, &[blank()]);
        assert_eq!(controls(&installer), [Control::Restart]);
    }
    // After a report of work it does not count, whatever is on the screen.
    let mut complete = working();
    hear(&mut complete, Message::Complete);
    complete.refused();
    assert_eq!(complete.screen(), Screen::Complete);
}

#[test]
fn silence_is_not_certain_and_a_late_answer_is_still_shown() {
    let silent = || {
        let mut installer = working();
        // The person agreed at two seconds.
        installer.tick(7 * SECOND - 1);
        assert!(matches!(installer.screen(), Screen::Working(_)));
        installer.tick(7 * SECOND);
        let all = texts(&installer).join(" ");
        assert!(all.contains(UI.ins_unclear()) && !all.contains(UI.ins_unchanged()));
        installer
    };
    // No answer names a drive, so there is no way to other work before the end.
    let mut installer = silent();
    assert_eq!(controls(&installer), [Control::Shutdown]);
    work(&mut installer, Stage::Write, 1, 9);
    assert!(matches!(installer.screen(), Screen::Working(_)));
    assert!(installer.has(Control::Stop));
    hear(&mut installer, Message::Complete);
    assert_eq!(installer.screen(), Screen::Complete);

    let mut installer = silent();
    stop(&mut installer, Failure::NotBlank, Left::Unchanged);
    assert!(texts(&installer).join(" ").contains(UI.ins_unchanged()));

    let mut installer = silent();
    installer.refused();
    assert!(texts(&installer).join(" ").contains(UI.ins_unchanged()));
    assert_eq!(controls(&installer), [Control::ToPlan, Control::Restart]);

    // During the work a part may take long. Every report starts the time again.
    let mut installer = working();
    for turn in 0..5 {
        work(&mut installer, Stage::Scan, 1, 9);
        for second in [0, 119] {
            installer.tick((10 + turn * 200 + second) * SECOND);
            assert!(matches!(installer.screen(), Screen::Working(_)));
        }
    }
    installer.tick((10 + 4 * 200 + 120) * SECOND);
    assert_eq!(controls(&installer), [Control::Shutdown]);
    // The right was given, so nobody can say any more that it was not.
    installer.refused();
    assert!(texts(&installer).join(" ").contains(UI.ins_unclear()));
}

#[test]
fn after_the_end_of_the_work_no_report_counts() {
    let mut installer = working();
    stop(&mut installer, Failure::Disk, Left::Incomplete);
    let end = installer.screen();
    work(&mut installer, Stage::Write, 1, 9);
    stop(&mut installer, Failure::Disk, Left::Unclear);
    hear(&mut installer, Message::Complete);
    installer.refused();
    installer.tick(9999 * SECOND);
    assert_eq!(installer.screen(), end);
}

#[test]
fn a_service_that_does_not_stop_does_not_keep_the_screen() {
    let mut installer = working();
    work(&mut installer, Stage::Write, 0, 9999);
    let start = seen(&mut installer);
    installer.tick(start);
    act(&mut installer, Control::Stop);
    for second in 0..=120 {
        assert!(matches!(installer.screen(), Screen::Working(_)));
        work(&mut installer, Stage::Write, second, 9999);
        installer.tick(start + second * SECOND);
    }
    assert_eq!(controls(&installer), [Control::Shutdown]);
    // The next report shows the work again, and it can be stopped again.
    installer.restart_refused();
    work(&mut installer, Stage::Write, 500, 9999);
    assert_eq!(controls(&installer), [Control::Stop]);
    hear(&mut installer, Message::Complete);
    assert!(installer.unrestarted().is_none());
}

/// Init starts a compositor that broke off again. The service works on.
#[test]
fn a_page_that_replaces_another_shows_the_work_that_goes_on() {
    // Even if init was wrong about its end: a report of work always shows.
    let mut installer = planned();
    installer.refused();
    work(&mut installer, Stage::Write, 1, 9);
    assert_eq!(controls(&installer), [Control::Stop]);
    hear(&mut installer, Message::Complete);
    assert_eq!(installer.screen(), Screen::Complete);

    // Init refused a second consent because the first work still goes on.
    let mut installer = working();
    installer.refused();
    work(&mut installer, Stage::Write, 1, 9);
    assert_eq!(controls(&installer), [Control::Stop]);
}

#[test]
fn a_press_does_not_outlast_a_black_screen() {
    let mut installer = planned();
    let install = Some(Control::Install);
    let now = seen(&mut installer);
    installer.pointer(install, true, false, now + SECOND);
    installer.painted(now + 2 * SECOND, false);
    installer.pointer(install, false, true, now + 3 * SECOND);
    installer.painted(now + 4 * SECOND, true);
    // The screen is back, and the pointer moves without a button.
    for up in [false, true] {
        assert!(installer
            .pointer(install, false, up, now + 9 * SECOND)
            .is_none());
    }
    // A press that began before the plan could be read does not count either.
    let mut installer = planned();
    let now = seen(&mut installer) - SECOND;
    installer.painted(now, false);
    installer.painted(now, true);
    installer.pointer(install, true, false, now + SECOND - 1);
    assert!(installer
        .pointer(install, false, true, now + 9 * SECOND)
        .is_none());
}

#[test]
fn progress_alone_does_not_ask_for_a_new_frame_at_once() {
    let mut installer = working();
    work(&mut installer, Stage::Write, 1, 9);
    let first = installer.generation();
    work(&mut installer, Stage::Write, 2, 9);
    let second = installer.generation();
    assert!(first.0 != second.0 && first.1 == second.1);
    hear(&mut installer, Message::Complete);
    assert_ne!(installer.generation().1, second.1);
}

#[test]
fn the_end_of_a_copy_offers_only_to_shut_down() {
    let mut complete = working();
    hear(&mut complete, Message::Complete);
    let mut unclear = working();
    stop(&mut unclear, Failure::Disk, Left::Unclear);
    assert!(texts(&unclear).join(" ").contains(UI.ins_unclear()));
    for mut ended in [complete, unclear] {
        let all = |ended: &Installer| texts(ended).join(" ");
        assert_eq!(controls(&ended), [Control::Shutdown]);
        assert!(!all(&ended).contains(UI.ins_shutting_down()));
        assert!(matches!(
            act(&mut ended, Control::Shutdown),
            Some(Request::Shutdown)
        ));
        // This picture stays when the computer cannot turn itself off.
        assert!(all(&ended).contains(UI.ins_shutting_down()));
        ended.restart_refused();
        assert!(all(&ended).contains(UI.ins_no_shutdown()));
        assert!(!all(&ended).contains(UI.ins_shutting_down()));
        act(&mut ended, Control::Shutdown);
        assert!(!all(&ended).contains(UI.ins_no_shutdown()));
        assert_eq!(controls(&ended), [Control::Shutdown]);
    }
    let mut silent = working();
    silent.tick(99 * SECOND);
    assert!(texts(&silent).join(" ").contains(UI.ins_unclear()));
    assert_eq!(controls(&silent), [Control::Shutdown]);
    act(&mut silent, Control::Shutdown);
    let last = silent.generation();
    silent.refused();
    work(&mut silent, Stage::Write, 1, 9);
    hear(&mut silent, Message::Complete);
    assert_eq!(silent.generation(), last);
}

#[test]
fn too_many_drives_is_not_a_search_without_end() {
    let mut installer = Installer::new();
    act(&mut installer, Control::ChooseDrive);
    assert!(texts(&installer).contains(&UI.ins_looking().to_string()));
    hear(&mut installer, Message::TooMany(1));
    let shown = texts(&installer).join(" ");
    assert!(shown.contains(UI.ins_too_many()));
    assert!(!shown.contains(UI.ins_looking()));
    assert!(matches!(
        act(&mut installer, Control::Look),
        Some(Request::Look)
    ));
    assert!(texts(&installer).contains(&UI.ins_looking().to_string()));
}

/// Open the licence as a person does.
fn licence(drives: &[Drive]) -> Installer {
    let mut installer = installer(drives);
    assert!(key(&mut installer, PhysicalKey::Enter).is_none());
    assert_eq!(installer.screen(), Screen::Licence(0));
    installer
}

#[test]
fn the_licence_on_the_pages_is_the_whole_text() {
    for (width, height, scale) in [
        (600, 440, 1),
        (800, 600, 1),
        (1280, 720, 1),
        (1920, 1080, 2),
        (2560, 1440, 2),
    ] {
        let mut installer = licence(&[blank()]);
        installer.set_fits(fits(height, scale));
        paginate(&mut installer, width, height, scale);
        let mut shown = String::new();
        loop {
            // Each line on the screen, in one string without its breaks.
            view(&installer, width, height, scale)
                .unwrap()
                .items(&mut |item| {
                    if matches!(item.kind, Kind::Text { .. }) && item.text != UI.ins_licence_draft()
                    {
                        shown.extend(item.text.split_whitespace());
                    }
                });
            if !installer.has(Control::Later) {
                break;
            }
            act(&mut installer, Control::Later);
        }
        let draft: String = UI.ins_licence_draft().split_whitespace().collect();
        let whole: String = (LICENCE.lines())
            .flat_map(|line| line.trim_start_matches("# ").split_whitespace())
            .collect();
        assert_eq!(shown.replace(&draft, ""), whole, "{width}x{height}");
    }
}

#[test]
fn no_drive_can_be_chosen_before_the_licence_is_accepted() {
    let mut installer = licence(&[blank()]);
    for control in [Control::Drive(0), Control::Install, Control::Look] {
        assert!(act(&mut installer, control).is_none());
        assert_eq!(installer.screen(), Screen::Licence(0));
    }
    // Enter that is pressed on and on turns pages and never agrees.
    for _ in 0..2 * installer.pages() {
        assert!(key(&mut installer, PhysicalKey::Enter).is_none());
        assert!(matches!(installer.screen(), Screen::Licence(_)));
    }
    // Back is no answer: the next choice asks again.
    act(&mut installer, Control::Back);
    assert_eq!(installer.screen(), Screen::Plan);
    key(&mut installer, PhysicalKey::Enter);
    assert_eq!(installer.screen(), Screen::Licence(0));
    // Agreement counts only after a second.
    installer.painted(0, false);
    installer.painted(SECOND, true);
    assert!(installer.activate(Control::Accept, SECOND).is_none());
    assert_eq!(installer.screen(), Screen::Licence(0));
    tab_to(&mut installer, Control::Accept);
    key(&mut installer, PhysicalKey::Enter);
    assert_eq!(installer.screen(), Screen::Where);
    // Once is enough.
    act(&mut installer, Control::Drive(0));
    key(&mut installer, PhysicalKey::Enter);
    assert_eq!(installer.screen(), Screen::Where);
}

#[test]
fn declining_the_licence_only_shuts_down() {
    let mut installer = licence(&[blank()]);
    let request = click(&mut installer, Control::Shutdown);
    assert!(matches!(request, Some(Request::Shutdown)));
    assert!(texts(&installer).contains(&UI.ins_decline().to_string()));
    assert_eq!(controls(&installer), [Control::Shutdown]);
    for control in [Control::Accept, Control::Shutdown] {
        assert!(act(&mut installer, control).is_none(), "{control:?}");
    }
    // A computer that cannot shut down asks again.
    installer.restart_refused();
    assert!(controls(&installer).contains(&Control::Accept));
    assert!(installer.chosen().is_none());
}

#[test]
fn what_is_on_a_drive_stands_there_in_plain_words_and_gives_no_choice() {
    let mut installer = installer(&mixed());
    act(&mut installer, Control::ChooseDrive);
    // Not the installation drive, an empty one, or one that does not answer.
    let with: Vec<_> = (0..7).filter(|at| installer.has_inside(*at)).collect();
    assert_eq!(with, [1, 2, 3]);
    let ask = look_inside(&mut installer, 1);
    assert_eq!(controls(&installer), [Control::Back]);
    assert!(texts(&installer).contains(&UI.ins_inside_looking().to_string()));
    let rows = [
        row(Some(Part::Start), 200_000, "EFI system partition"),
        row(Some(Part::Content), 200 * GB, "Basic\u{202e} data"),
        row(None, 50 * GB, ""),
        row(Some(Part::Baryon), GB, ""),
    ];
    // An answer for another drive or an older list is not for this page.
    tell(&mut installer, (ask.0, 2), &rows, 0);
    tell(&mut installer, (ask.0.wrapping_sub(1), 1), &rows, 0);
    assert!(installer.inside().is_none());
    tell(&mut installer, ask, &rows, 0);
    let shown = texts(&installer);
    for line in [
        "Old drive, 256 GB".to_string(),
        UI.ins_why_not_empty().into(),
        format!("{}, 102 MB", UI.ins_kind_start()),
        "\u{201c}EFI system partition\u{201d}".into(),
        format!("{}, 200 GB", UI.ins_kind_content()),
        "\u{201c}Basic? data\u{201d}".into(),
        format!("{}, 50 GB", UI.ins_kind_space()),
        format!("{}, 1 GB", UI.ins_kind_baryon()),
    ] {
        assert!(shown.contains(&line), "{line:?} in {shown:?}");
    }
    // It can take more than one line.
    assert!(shown.join(" ").contains(UI.ins_inside_note()));
    assert_eq!(controls(&installer), [Control::Back]);
    // Escape goes to the drives, where the same button has the focus.
    key(&mut installer, PhysicalKey::Escape);
    assert_eq!(installer.screen(), Screen::Where);
    assert_eq!(installer.focus(), Some(Control::Inside(1)));
    assert!(installer.chosen().is_none());
}

#[test]
fn a_long_table_goes_over_pages_and_shows_each_part_once() {
    let mut installer = installer(&[drive(3, "Old drive", 256 * GB, Classification::Foreign)]);
    let rows: Vec<_> = (0..19)
        .map(|at| row(Some(Part::Unknown), (at + 1) * GB, &format!("Part {at}")))
        .collect();
    let ask = look_inside(&mut installer, 0);
    tell(&mut installer, ask, &rows, 0);
    let mut shown = Vec::new();
    loop {
        shown.extend(
            texts(&installer)
                .into_iter()
                .filter(|t| t.contains("Part ")),
        );
        if !installer.has(Control::Later) {
            break;
        }
        let Some(Request::Inside(_, _, first)) = act(&mut installer, Control::Later) else {
            panic!("no question");
        };
        // Until the answer is there, nothing of the page before stands on this one.
        assert!(installer.inside().is_none() && !installer.has(Control::Later));
        tell(&mut installer, ask, &rows, first.into());
    }
    let expected: Vec<_> = (0..19)
        .map(|at| format!("\u{201c}Part {at}\u{201d}"))
        .collect();
    assert_eq!(shown, expected);
    while installer.has(Control::Earlier) {
        act(&mut installer, Control::Earlier);
        let Screen::Inside { first, .. } = installer.screen() else {
            panic!("another page");
        };
        tell(&mut installer, ask, &rows, first.into());
    }
    assert!(texts(&installer).contains(&expected[0]));
}

#[test]
fn a_newer_list_takes_the_place_of_the_page_with_the_parts() {
    let drives = mixed();
    for message in [0, 1, 2] {
        let mut installer = installer(&drives);
        let old = look_inside(&mut installer, 1);
        match message {
            0 => list(&mut installer, &drives[1..]),
            1 => hear(&mut installer, Message::TooMany(u32::MAX)),
            _ => hear(&mut installer, Message::Cannot(1)),
        }
        // The old answer comes too late.
        tell(&mut installer, old, &[row(None, GB, "")], 0);
        assert!(installer.inside().is_none());
        if message == 2 {
            assert!(matches!(installer.screen(), Screen::Cannot(_)));
            continue;
        }
        assert_eq!(installer.screen(), Screen::Where);
        if message == 0 {
            // The same number is another drive now, so it has no focus.
            assert_eq!(installer.focus(), None);
            let new = look_inside(&mut installer, 0);
            assert_ne!(new.0, old.0);
        }
    }
}

#[test]
fn a_table_that_cannot_be_told_never_reads_as_free_space() {
    for (why, line) in [
        (NoRows::Unreadable, UI.ins_no_answer()),
        (NoRows::None, UI.ins_no_table()),
        (NoRows::Other, UI.ins_other_table()),
        (NoRows::Damaged, UI.ins_bad_table()),
    ] {
        let mut installer = installer(&[drive(3, "Old drive", 256 * GB, Classification::Corrupt)]);
        let (list, index) = look_inside(&mut installer, 0);
        hear(&mut installer, Message::NoRows { list, index, why });
        let shown = texts(&installer);
        assert!(shown.contains(&line.to_string()), "{shown:?}");
        assert!(shown.iter().all(|text| !text.contains(UI.ins_kind_space())));
        assert_eq!(controls(&installer), [Control::Back]);
    }
}

#[test]
fn a_name_that_is_too_long_ends_where_the_line_ends() {
    let own = row(Some(Part::Content), GB, "abcdefgh");
    let line = |count: usize| {
        text::row_name(&own, |line| line.chars().count() <= count).map(|l| l.as_str().to_string())
    };
    assert_eq!(line(10).unwrap(), "\u{201c}abcdefgh\u{201d}");
    assert_eq!(line(9).unwrap(), "\u{201c}abcdef\u{2026}\u{201d}");
    assert_eq!(line(2), None);
    assert!(text::row_name(&row(None, GB, ""), |_| true).is_none());
}

/// As the kernel says it: how it is connected and the end of its number.
fn known(id: u8, name: &str, tail: &str) -> Drive {
    Drive {
        port: Port::Nvme,
        tail: Tail::new(tail),
        ..drive(id, name, 512 * GB, Classification::Blank)
    }
}

#[test]
fn a_consent_goes_out_only_when_the_drive_is_still_the_same() {
    let start = || {
        let mut installer = installer(&[blank(), known(2, "Other", "1A2B")]);
        act(&mut installer, Control::ChooseDrive);
        act(&mut installer, Control::Drive(1));
        let now = seen(&mut installer);
        let Some(Request::Again(list, index)) = installer.activate(Control::Install, now) else {
            panic!("no question");
        };
        assert_eq!((installer.screen(), index), (Screen::Again, 1));
        (installer, list)
    };
    // An answer about another drive or an older list is no answer.
    let (mut page, number) = start();
    for (list, index) in [(number, 0), (number.wrapping_sub(1), 1)] {
        hear(&mut page, Message::Again { list, index });
        assert_eq!(page.screen(), Screen::Again);
    }
    let same = Message::Again {
        list: number,
        index: 1,
    };
    assert!(matches!(
        answer(&mut page, same),
        Some(Request::Install(consent)) if consent.plan().target().identity.as_bytes() == [2; 8]
    ));
    // One question gives one consent.
    assert!(answer(&mut page, same).is_none());

    // A new list instead: the plan says that the choice is gone.
    let (mut page, _) = start();
    list(&mut page, &[blank(), known(3, "Other", "1A2B")]);
    assert_eq!(page.screen(), Screen::Plan);
    assert!(page.lost() && !page.has(Control::Install));

    // Who went back or restarts agrees to nothing any more.
    for control in [Control::Back, Control::Restart] {
        let (mut page, _) = start();
        act(&mut page, control);
        assert!(answer(&mut page, same).is_none(), "{control:?}");
    }
}

#[test]
fn two_known_drives_stay_beside_each_other_on_a_full_hd_screen() {
    for (count, shown) in [(2, 2), (3, 1)] {
        let names = ["Drive A", "Drive B", "Drive C"];
        let drives: Vec<_> = (names[..count].iter().zip(1..))
            .map(|(name, id)| known(id, name, "1A2B"))
            .collect();
        let mut page = installer(&drives);
        page.set_fits(fits(1080, installer_scale(1920, 1080, 1)));
        act(&mut page, Control::ChooseDrive);
        assert_eq!(page.page().count(), shown);
        assert_eq!(page.has(Control::Later), count > shown);
    }
}

#[test]
fn the_installation_drive_has_one_row_also_when_it_is_a_disk_in_the_list() {
    let medium = |id, name| Drive {
        medium: true,
        entry: None,
        ..drive(id, name, 16 * GB, Classification::Blank)
    };
    for (second, rows) in [
        (medium(2, "Disk of the start"), vec![1, 2]),
        (
            drive(2, "Other", 64 * GB, Classification::Foreign),
            vec![0, 1, 2],
        ),
    ] {
        for fit in [9, 1] {
            let mut page = installer(&[medium(9, "Installation drive"), second, blank()]);
            page.set_fits(fit);
            act(&mut page, Control::ChooseDrive);
            let mut shown: Vec<_> = page.page().map(|(index, _)| index).collect();
            while page.has(Control::Later) {
                act(&mut page, Control::Later);
                shown.extend(page.page().map(|(index, _)| index));
            }
            assert_eq!(shown, rows, "{fit}");
            // The places in the list stay, and the page opens where the choice is.
            act(&mut page, Control::Drive(2));
            assert_eq!(page.chosen().unwrap().0, 2);
            act(&mut page, Control::ChooseDrive);
            assert!(page.has(Control::Drive(2)), "{fit}");
        }
    }
}

#[test]
fn drives_are_told_apart_by_the_end_of_their_number() {
    let mut installer = installer(&[
        known(1, "Drive A", "00001A2B"),
        known(2, "Drive A", "00003C4D"),
        known(3, "Drive B", "11115E6F"),
        known(4, "Drive B", "22225E6F"),
        known(5, "Drive C", ""),
    ]);
    act(&mut installer, Control::ChooseDrive);
    let tails: Vec<_> = (0..5).map(|index| installer.tail(index)).collect();
    let expected = ["1A2B", "3C4D", "11115E6F", "22225E6F"].map(Some);
    assert_eq!(tails, [&expected[..], &[None]].concat());
    assert!((0..5).all(|index| installer.refusal(index).is_none()));
    act(&mut installer, Control::Drive(1));
    let all = texts(&installer);
    for text in [
        "Drive A, 512 GB".to_string(),
        format!("NVMe. {} 3C4D", UI.ins_number_ends()),
        format!("{} Drive A (3C4D)", UI.ins_install_on()),
    ] {
        assert!(all.contains(&text), "{text}: {all:?}");
    }
}

#[test]
fn drives_that_look_the_same_in_everything_cannot_be_chosen() {
    for tail in ["1A2B", ""] {
        let mut installer = installer(&[known(1, "Drive A", tail), known(2, "Drive A", tail)]);
        act(&mut installer, Control::ChooseDrive);
        for index in 0..2 {
            assert_eq!(installer.refusal(index), Some(Why::Twice));
            assert!(!installer.has(Control::Drive(index)));
        }
    }
}

#[test]
fn a_drive_without_access_says_why_and_has_no_button() {
    for (why, words) in [
        (Unusable::Silent, UI.ins_why_unreadable()),
        (Unusable::WrongAnswer, UI.ins_why_wrong()),
        (Unusable::SectorSize, UI.ins_why_sectors()),
        (Unusable::Unprotected, UI.ins_why_unprotected()),
        (Unusable::Form, UI.ins_why_form()),
    ] {
        let closed = Drive {
            entry: None,
            capacity_sectors: 0,
            unusable: Some(why),
            ..known(1, "Disk", "")
        };
        let mut installer = installer(&[blank(), closed]);
        act(&mut installer, Control::ChooseDrive);
        assert!(!installer.has(Control::Drive(1)) && !installer.has(Control::Inside(1)));
        assert!(installer.has(Control::Drive(0)));
        let all = texts(&installer);
        assert!(all.contains(&"Disk (1)".to_string()), "{all:?}");
        // It was perhaps not asked for its number.
        assert!(all.contains(&"NVMe".to_string()), "{all:?}");
        let all = all.join(" ");
        assert!(all.contains(words), "{all}");
    }
}
