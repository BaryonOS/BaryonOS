//! The installer as the only page of a start that installs. The screens
//! themselves are in `install.rs`; host evidence only.
use install_plan::{wire::Place, Classification, DiskEntry, DiskIdentity};
use nieuw_os_graphics::text::labels::UI;
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ as SECOND;
use nieuw_os_window_session::{
    clipboard::Broker,
    input::Queue,
    install::{
        render::view, Control, Drive, Installer, Left, Message, Name, Progress, Reason, Request,
        Screen, Stage, TAG,
    },
    scene::{sem1, Damage, Scene},
    shell::{Command, Effect, Page},
};
use ui_core::{semantics::Node, KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const D: (u32, u32, u32) = (1280, 720, 1);

struct Start {
    scene: Box<Scene>,
    now: u64,
}
impl Start {
    fn new() -> Self {
        let mut scene = Box::new(Scene::new(D.0, D.1, D.2, [1, 2]).unwrap());
        // The order of `main`; init may never open the session of this start.
        scene.shell.hold();
        scene.shell.connect_installer(D.0, D.1, D.2);
        assert_eq!(scene.shell.page(), Page::Installer);
        let mut start = Self { scene, now: 1 };
        start.seen();
        start
    }
    fn installer(&mut self) -> &mut Installer {
        self.scene.shell.installer().unwrap()
    }
    /// The frame was on the screen for a second.
    fn seen(&mut self) {
        self.scene.question_painted(self.now);
        self.now += SECOND;
        self.scene.shell.set_time(self.now);
    }
    fn service(&mut self, message: Message) {
        let wish = self.installer().receive(false, TAG, &message.encode());
        if wish.is_some() {
            *self.scene.shell.wish() = wish;
        }
        self.seen();
    }
    fn press(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) -> Effect {
        let mut event = KeyboardEvent {
            key,
            action: KeyAction::Press,
            modifiers,
        };
        let effect = self.scene.shell.key(event, D.0, D.1, D.2);
        event.action = KeyAction::Release;
        let release = self.scene.shell.key(event, D.0, D.1, D.2);
        assert!(release.consumed && release.command == Command::None);
        effect
    }
    fn click(&mut self, control: Control) -> Effect {
        let at = {
            let view = view(self.installer(), D.0, D.1, D.2).unwrap();
            (0..D.1)
                .step_by(4)
                .flat_map(|y| (0..D.0).step_by(4).map(move |x| (x, y)))
                .find(|(x, y)| view.hit(*x as i32, *y as i32) == Some(control))
                .unwrap()
        };
        let mouse =
            |start: &mut Self, down, held| (start.scene.shell).mouse(at, down, held, D.0, D.1, D.2);
        assert!(mouse(self, true, true).consumed);
        mouse(self, false, false)
    }
    fn wish(&mut self) -> Option<Request> {
        self.scene.shell.wish().take()
    }
    fn offer(&mut self) {
        let entry = DiskEntry {
            identity: DiskIdentity::new(&[7; 8]).unwrap(),
            capacity_sectors: 1 << 30,
            classification: Classification::Blank,
        };
        let place = Place {
            list: 1,
            index: 0,
            total: 1,
        };
        self.service(Message::Drive(
            place,
            Drive {
                name: Name::new("Internal drive").unwrap(),
                capacity_sectors: 1 << 30,
                medium: false,
                entry: Some(entry),
                port: install_plan::wire::Port::Unknown,
                tail: None,
                unusable: None,
            },
        ));
    }
    /// Until the person agreed.
    fn agreed() -> Self {
        let mut start = Self::new();
        assert!(matches!(start.wish(), Some(Request::Look)));
        start.offer();
        for control in [
            Control::ChooseDrive,
            Control::Accept,
            Control::Drive(0),
            Control::Install,
        ] {
            assert!(start.click(control).consumed);
            if control != Control::Install {
                start.seen();
            }
        }
        let Some(Request::Again(list, index)) = start.wish() else {
            panic!("the drive is not opened again");
        };
        start.service(Message::Again { list, index });
        start
    }
}
fn super_key() -> KeyboardModifiers {
    KeyboardModifiers {
        left_super: true,
        ..Default::default()
    }
}
fn alt_key() -> KeyboardModifiers {
    KeyboardModifiers {
        left_alt: true,
        ..Default::default()
    }
}

#[test]
fn the_start_asks_for_the_drives_and_the_consent_names_the_drive() {
    let mut start = Start::agreed();
    let Some(Request::Install(consent)) = start.wish() else {
        panic!("no consent");
    };
    assert_eq!(consent.plan().target().identity.as_bytes(), [7; 8]);
    assert!(start.wish().is_none());
    let progress = Progress {
        stage: Stage::Write,
        done: 1,
        total: 4,
    };
    start.service(Message::Working(progress));
    assert_eq!(start.installer().screen(), Screen::Working(progress));
    start.click(Control::Stop);
    assert!(matches!(start.wish(), Some(Request::Stop)));
    start.service(Message::Complete);
    // To shut down waits for the picture that says so, and storage has no say in it.
    assert_eq!(start.click(Control::Shutdown).command, Command::None);
    let drawn = start.installer().generation();
    // A late report does not replace the last picture.
    start.service(Message::Working(progress));
    assert_eq!(start.installer().generation(), drawn);
    for (picture, now) in [
        ((drawn.0 - 1, drawn.1), false),
        (drawn, true),
        (drawn, false),
    ] {
        assert_eq!(start.scene.shell.shuts_down(picture), now);
    }
    for state in 0..4 {
        assert!(start.scene.prepare_session_stop(state).unwrap());
    }
}

#[test]
fn a_consent_that_could_not_be_sent_in_time_is_void() {
    let mut start = Start::agreed();
    let now = start.now;
    start.scene.shell.tick_installer(now);
    start.scene.shell.tick_installer(now + 4 * SECOND);
    assert!(start.scene.shell.wish().is_some());
    start.scene.shell.tick_installer(now + 5 * SECOND);
    assert!(start.scene.shell.wish().is_none());
}

#[test]
fn nothing_leaves_the_page() {
    let mut start = Start::agreed();
    for page in [Page::Desktop, Page::Lock, Page::Settings, Page::Auth] {
        start.scene.shell.open(page);
        assert_eq!(start.scene.shell.page(), Page::Installer);
    }
    start.scene.shell.lock();
    assert!(!start.scene.shell.finish_unlock());
    for modifiers in [KeyboardModifiers::default(), super_key(), alt_key()] {
        for key in [
            PhysicalKey::L,
            PhysicalKey::A,
            PhysicalKey::D,
            PhysicalKey::E,
            PhysicalKey::Escape,
            PhysicalKey::Tab,
            PhysicalKey::F3,
            // The desktop shuts down on this key.
            PhysicalKey::F10,
            PhysicalKey::Menu,
            PhysicalKey::LeftSuper,
        ] {
            let effect = start.press(key, modifiers);
            assert!(effect.consumed && effect.command == Command::None);
            assert_eq!(start.scene.shell.page(), Page::Installer);
        }
    }
    // A long installation is no reason to lock: there is no account.
    let hours = start.now + 100 * 3600 * SECOND;
    let mut queues: Vec<_> = (1..3).map(|n| Queue::new(n, n, n).unwrap()).collect();
    for now in [start.now, hours, hours + 1] {
        assert!(!start
            .scene
            .lock_if_idle(
                now,
                &mut Damage::new(D.0, D.1).unwrap(),
                [&mut None, &mut None],
                &mut queues,
                &mut Broker::default(),
            )
            .unwrap());
    }
    assert_eq!(start.scene.shell.page(), Page::Installer);
}

#[test]
fn only_init_says_that_the_right_was_not_given() {
    let refused = Message::Refused.encode();
    let mut start = Start::agreed();
    let working = start.installer().screen();
    let _ = start.installer().receive(false, TAG, &refused);
    let _ = start.installer().receive(true, TAG + 1, &refused);
    let _ = start.installer().receive(true, TAG, &refused[1..]);
    let complete = Message::Complete.encode();
    let _ = start.installer().receive(true, TAG, &complete);
    assert_eq!(start.installer().screen(), working);
    let _ = start.installer().receive(true, TAG, &refused);
    assert_eq!(
        start.installer().screen(),
        Screen::Stopped {
            reason: Reason::Refused,
            left: Left::Unchanged
        }
    );
}

#[test]
fn on_a_black_screen_nothing_counts() {
    let mut start = Start::new();
    start.offer();
    start.click(Control::ChooseDrive);
    start.seen();
    start.click(Control::Accept);
    start.seen();
    start.click(Control::Drive(0));
    let now = start.now;
    start.installer().painted(now, false);
    start.click(Control::Install);
    assert!(!matches!(start.wish(), Some(Request::Install(_))));
}
#[test]
fn the_page_without_input_does_not_say_to_turn_off_a_computer_that_installs() {
    let mut start = Start::agreed();
    let mut damage = Damage::new(D.0, D.1).unwrap();
    let says = |start: &Start, text: &str| {
        let mut nodes = [Node::default(); sem1::MAX_SHELL_NODES];
        let count = start.scene.sem1_nodes(&mut nodes).unwrap();
        nodes[..count].iter().any(|n| n.label == text)
    };
    let missing = 0x10c;
    start.service(Message::Working(Progress {
        stage: Stage::Scan,
        done: 1,
        total: 4,
    }));
    let now = start.now;
    start.scene.follow_input(missing, now, &mut damage);
    start
        .scene
        .follow_input(missing, now + 3 * SECOND, &mut damage);
    assert!(says(&start, UI.ins_leave_on()) && !says(&start, UI.no_input_off()));
    assert!(says(&start, UI.no_input_connect()));
    // USB that stops asks for a restart, but not now.
    for (reason, restart) in [(0x100, UI.ins_off_and_on()), (0x101, UI.usb_u1_do())] {
        start
            .scene
            .follow_input(reason, now + 3 * SECOND, &mut damage);
        assert!(says(&start, UI.ins_leave_on()) && !says(&start, restart));
    }
}
