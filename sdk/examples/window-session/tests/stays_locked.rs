//! After a lock nobody reaches the desktop, an app or a document through the
//! screen without the password, or the guest entry of an image without a sign-in
//! service. Host evidence only: the shell with a sign-in
//! service, and the scene with the routing order of `main`. This says nothing
//! about data on the disk or in memory: that a protected project cannot be read
//! after a lock is a promise about keys, with tests of its own.
use byuf_client::wire::{ask, op, Header, HEADER, TAG};
use nieuw_os_graphics::Rect;
use nieuw_os_input_core::{
    wire::{self, Operation, Request},
    CancelReason, Event,
};
use nieuw_os_settings_volume_example::{encode, proto};
use nieuw_os_window_session::{
    clipboard::{Broker, Notice},
    input::Queue,
    quantum,
    scene::{AckDecision, Damage, Scene, MAX_PIXELS},
    session::{
        AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerReply, BrokerTicket,
        RetryPolicy,
    },
    shell::{Command, LocalProfile, Page, Shell, UnavailableEnrolment},
};
use std::{
    cell::Cell,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, MouseButtons, MouseEvent, PhysicalKey};

const D: (u32, u32, u32) = (1280, 720, 1);
const PROJECTS: u64 = 77;
const SETTINGS: u64 = 78;
/// No step below types a T, so none of them can enter this. Every keyboard layout that the
/// walk can choose has it on the same key.
const PASSWORD: &[u8] = b"tt";

const fn with(ctrl: bool, alt: bool, shift: bool, meta: bool) -> KeyboardModifiers {
    KeyboardModifiers {
        left_control: ctrl,
        left_alt: alt,
        left_shift: shift,
        left_super: meta,
        right_control: false,
        right_alt: false,
        right_shift: false,
        right_super: false,
        caps_lock: false,
        num_lock: false,
        scroll_lock: false,
    }
}
const PLAIN: KeyboardModifiers = with(false, false, false, false);
const SHIFT: KeyboardModifiers = with(false, false, true, false);
const SUPER: KeyboardModifiers = with(false, false, false, true);
const CTRL: KeyboardModifiers = with(true, false, false, false);
const ALT: KeyboardModifiers = with(false, true, false, false);

/// Keys that mean something somewhere in the shell, on the desktop or in an app.
const KEYS: [(PhysicalKey, KeyboardModifiers); 28] = [
    (PhysicalKey::Enter, PLAIN),
    (PhysicalKey::Escape, PLAIN),
    (PhysicalKey::Tab, PLAIN),
    (PhysicalKey::Tab, SHIFT),
    (PhysicalKey::Space, PLAIN),
    (PhysicalKey::A, PLAIN),
    (PhysicalKey::Backspace, PLAIN),
    (PhysicalKey::Down, PLAIN),
    (PhysicalKey::Menu, PLAIN),
    (PhysicalKey::F3, PLAIN),
    (PhysicalKey::F6, PLAIN),
    (PhysicalKey::F10, PLAIN),
    (PhysicalKey::F12, PLAIN),
    (PhysicalKey::LeftSuper, SUPER),
    (PhysicalKey::L, SUPER),
    (PhysicalKey::A, SUPER),
    (PhysicalKey::D, SUPER),
    (PhysicalKey::E, SUPER),
    (PhysicalKey::S, SUPER),
    (PhysicalKey::Tab, ALT),
    (PhysicalKey::F4, ALT),
    (PhysicalKey::F7, ALT),
    (PhysicalKey::Space, ALT),
    (PhysicalKey::N, SUPER),
    (PhysicalKey::K, CTRL),
    (PhysicalKey::C, CTRL),
    (PhysicalKey::V, CTRL),
    (PhysicalKey::Delete, with(true, true, false, false)),
];

fn covered(page: Page) -> bool {
    // The page for another keyboard layout opens from the sign-in and returns to it.
    matches!(page, Page::Lock | Page::Users | Page::Auth | Page::Keyboard)
}

/// The same numbers on every run.
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % n
    }
}

fn question(part: u8, number: u32) -> Vec<u8> {
    let h = Header {
        op: op::QUESTION,
        part,
        total: number,
        offset: 1,
        ..Header::default()
    };
    [&h.encode()[..HEADER], b"Pears"].concat()
}

#[derive(Clone, Copy, Default)]
struct State {
    up: bool,
    waits: bool,
    /// Whether the password of the last request was right.
    right: bool,
    refuse: Option<AuthFailure>,
}
/// A sign-in service that knows one account.
struct Service(AccountId, Rc<Cell<State>>);
impl AuthBroker for Service {
    fn lock(&mut self) {}
    fn method_available(&self, id: AccountId, method: AuthMethod) -> bool {
        self.1.get().up && id == self.0 && method == AuthMethod::Password
    }
    fn begin(&mut self, _: AuthRequest, password: &[u8]) -> Result<(), AuthFailure> {
        let right = password == PASSWORD;
        self.1.set(State {
            right,
            ..self.1.get()
        });
        self.1.get().refuse.map_or(Ok(()), Err)
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        assert!(self.1.get().right, "a ticket without the password");
        Ok(())
    }
    fn activate_waits(&self) -> bool {
        self.1.get().waits
    }
}
fn ticket() -> BrokerTicket {
    BrokerTicket::from_broker([7; 32]).unwrap()
}

/// The shell of a person who signed in with the password and then locked, or the
/// shell of the new display after the one that showed this failed.
struct Door {
    shell: Shell<Service>,
    service: Rc<Cell<State>>,
    /// The request that opened the session before the lock.
    old: Option<AuthRequest>,
    now: u64,
    number: u32,
}
impl Door {
    fn new(id: u64, listed: bool, waits: bool, replaced: bool) -> Self {
        let id = AccountId::new(id).unwrap();
        let service = Rc::new(Cell::new(State {
            up: true,
            waits,
            ..State::default()
        }));
        let list = if listed {
            Box::leak(Box::new([LocalProfile { id, name: "Anna" }]))
        } else {
            &[][..]
        };
        let start = || {
            let broker = Service(id, service.clone());
            let mut shell = Shell::with_services(false, broker, UnavailableEnrolment, list);
            shell.connect_projects(PROJECTS);
            shell
        };
        let mut shell = start();
        let mut display = start();
        shell.lock();
        let mut door = Self {
            shell,
            service,
            old: None,
            now: 1_000,
            number: 0,
        };
        door.sign_in();
        door.shell.lock();
        if replaced {
            // The start of `main`: init has not said yet that the session is open.
            display.hold();
            door.shell = display;
        }
        door
    }
    /// Types the password; the answer has not come yet.
    fn submit(&mut self) -> AuthRequest {
        if self.shell.page() == Page::Lock {
            self.click(0);
        }
        if self.shell.page() == Page::Users {
            self.click(1);
        }
        assert_eq!(self.shell.page(), Page::Auth);
        for _ in PASSWORD {
            self.press(PhysicalKey::T, PLAIN);
        }
        self.press(PhysicalKey::Enter, PLAIN);
        self.shell.auth_request().unwrap()
    }
    fn sign_in(&mut self) {
        let request = self.submit();
        assert!((self.shell).broker_reply(BrokerReply::granted(request, ticket())));
        if self.service.get().waits {
            assert!(!self.shell.finish_unlock());
            assert!(self.shell.broker_reply(BrokerReply::opened(request)));
        }
        assert!(self.shell.finish_unlock());
        assert_eq!(self.shell.page(), Page::Desktop);
        self.old = Some(request);
    }
    fn press(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) -> Command {
        [KeyAction::Press, KeyAction::Release]
            .map(|action| {
                let event = KeyboardEvent {
                    key,
                    action,
                    modifiers,
                };
                self.shell.key(event, D.0, D.1, D.2).command
            })
            .into_iter()
            .find(|command| *command != Command::None)
            .unwrap_or(Command::None)
    }
    fn click(&mut self, index: usize) -> Command {
        let Some(control) = self.shell.controls(D.0, D.1, D.2)[index] else {
            return Command::None;
        };
        let b = control.bounds;
        let at = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
        self.shell.mouse(at, true, true, D.0, D.1, D.2);
        self.shell.mouse(at, false, false, D.0, D.1, D.2).command
    }
    fn refuse(&mut self, failure: AuthFailure) {
        if let Some(request) = self.shell.auth_request() {
            self.shell
                .broker_reply(BrokerReply::denied(request, failure));
        }
    }
    fn ask(&mut self, part: u8, active: bool) {
        self.number += u32::from(part != 0);
        let payload = question(part, self.number);
        (self.shell).project_message(PROJECTS, 0, TAG, &payload, active);
    }
    fn change(&mut self, change: impl Fn(&mut State)) {
        let mut state = self.service.get();
        change(&mut state);
        self.service.set(state);
    }
    /// Everything that can happen to the shell without the password.
    const STEPS: usize = KEYS.len() + 28;
    fn step(&mut self, step: usize) {
        let mut command = Command::None;
        match step.checked_sub(KEYS.len()) {
            None => command = self.press(KEYS[step].0, KEYS[step].1),
            Some(index @ 0..=4) => command = self.click(index),
            Some(5) => self.refuse(AuthFailure::Denied),
            Some(6) => {
                let policy = RetryPolicy::new(self.now + 5_000);
                self.refuse(AuthFailure::TemporarilyLocked(policy));
            }
            Some(7) => self.refuse(AuthFailure::ServiceFailure),
            Some(8) => self.refuse(AuthFailure::Unavailable),
            Some(9) => self.refuse(AuthFailure::Cancelled),
            // An answer that skips the password, and answers from before the lock.
            Some(10) => {
                if let Some(request) = self.shell.auth_request() {
                    self.shell.broker_reply(BrokerReply::opened(request));
                }
            }
            Some(11) => {
                let old = self.old.unwrap();
                self.shell.broker_reply(BrokerReply::granted(old, ticket()));
                self.shell.broker_reply(BrokerReply::opened(old));
            }
            Some(n @ 12..=14) => {
                self.now = [self.now + 1_000, self.now + 31_000, self.now - 1][n - 12];
                self.shell.advance_time(self.now);
                self.shell.set_time(self.now / 10);
                self.shell.settings_tick(self.now / 10);
            }
            Some(15) => assert!(!self.shell.finish_unlock()),
            Some(16) => self.ask(ask::RESTORE, true),
            Some(17) => self.ask(ask::EXPORT, false),
            Some(18) => self.ask(0, true),
            Some(19) => _ = self.shell.check_question(true),
            Some(20) => _ = self.shell.check_question(false),
            Some(21) => self.shell.lock(),
            Some(22) => self.change(|s| s.up = !s.up),
            Some(23) => self.change(|s| s.waits = !s.waits),
            Some(24) => self.change(|s| {
                s.refuse = match s.refuse {
                    None => Some(AuthFailure::ServiceFailure),
                    Some(_) => None,
                }
            }),
            // Init says that the session is open: with a sign-in service no permission.
            Some(25) => _ = self.shell.release(),
            // Another keyboard layout, or a row of that page.
            Some(26) => command = self.click(5),
            _ => _ = self.shell.quantum_update(&[quantum::AVAILABLE]),
        }
        let page = self.shell.page();
        assert!(covered(page) && self.shell.blocks_apps(), "{page:?}");
        assert!(!self.shell.shows_desktop(), "{page:?}");
        assert!(
            matches!(
                command,
                Command::None | Command::Restart | Command::Shutdown
            ),
            "{command:?}"
        );
    }
}
/// Account 1 without a list is what the shell chooses by itself.
const DOORS: [(u64, bool, bool, bool); 8] = [
    (1, false, false, false),
    (1, false, true, false),
    (7, true, false, false),
    (7, true, true, false),
    (1, false, false, true),
    (1, false, true, true),
    (7, true, false, true),
    (7, true, true, true),
];

#[test]
fn every_order_of_a_few_steps_leaves_the_shell_locked() {
    // Three steps with a list and a session that opens later, else two.
    let lengths = [2, 2, 2, 3, 2, 2, 2, 3];
    for ((id, listed, waits, replaced), length) in DOORS.into_iter().zip(lengths) {
        for order in 0..Door::STEPS.pow(length) {
            let mut door = Door::new(id, listed, waits, replaced);
            let steps = [0, 1, 2].map(|n| order / Door::STEPS.pow(n) % Door::STEPS);
            for (n, step) in steps.into_iter().enumerate().take(length as usize) {
                let done = catch_unwind(AssertUnwindSafe(|| door.step(step)));
                assert!(done.is_ok(), "account {id}, {replaced}, {:?}", &steps[..=n]);
            }
        }
    }
}

#[test]
fn a_long_series_leaves_the_shell_locked_and_the_password_still_opens_it() {
    let mut random = Random(1);
    let mut opened = 0;
    for round in 0..2_000 {
        let (id, listed, waits, replaced) = DOORS[round % 8];
        let mut door = Door::new(id, listed, waits, replaced);
        for _ in 0..80 {
            door.step(random.below(Door::STEPS));
        }
        // The other half of the promise, unless sign-in has ended or must wait.
        door.now = door.now.max(1_000) + 60_000;
        door.shell.advance_time(door.now);
        door.change(|s| (s.up, s.refuse) = (true, None));
        door.shell.lock();
        door.shell.release();
        if door.shell.page() == Page::Lock {
            door.sign_in();
            opened += 1;
        }
    }
    assert!(opened > 200, "{opened}");
}

/// The person typed the right password and then locked: the answer comes too late.
#[test]
fn a_lock_during_sign_in_wins_from_every_answer_that_was_on_its_way() {
    for (id, listed, waits, replaced) in DOORS {
        for answered in 0..3 {
            let mut door = Door::new(id, listed, waits, replaced);
            let request = door.submit();
            let answer = |door: &mut Door, n| match n {
                0 => _ = (door.shell).broker_reply(BrokerReply::granted(request, ticket())),
                _ => _ = door.shell.broker_reply(BrokerReply::opened(request)),
            };
            (0..answered).for_each(|n| answer(&mut door, n));
            door.shell.lock();
            // On the lock page, and again with the password field open.
            for _ in 0..2 {
                for n in 0..2 {
                    answer(&mut door, n);
                    assert!(!door.shell.finish_unlock(), "account {id}, {answered}");
                    assert!(covered(door.shell.page()), "account {id}, {answered}");
                }
                door.press(PhysicalKey::Enter, PLAIN);
            }
            assert_eq!(door.shell.held_secret_bytes(), 0);
        }
    }
}

/// The whole screen, with four apps and the guest entry of an image without a
/// sign-in service. That entry is the only way in here, so a person who takes
/// it is locked out again, and nothing else may reach it.
struct Screen {
    scene: Scene,
    damage: Damage,
    queues: Vec<Queue>,
    clipboard: Broker,
    now: u64,
    number: u32,
    entries: u32,
    /// Init has not said yet that the session is open.
    held: bool,
}
const APPS: usize = 4;
const MESSAGES: usize = 11;
impl Screen {
    /// Leaves something open, then locks by key, by the menu or by waiting.
    fn new(random: &mut Random) -> Self {
        let mut screen = Self {
            scene: Scene::with_apps(D.0, D.1, D.2, &[1; APPS]).unwrap(),
            damage: Damage::new(D.0, D.1).unwrap(),
            queues: (1..=APPS as u64)
                .map(|n| Queue::new(n + 9, n, 1).unwrap())
                .collect(),
            clipboard: Broker::new(),
            now: 1_000,
            number: 0,
            entries: 0,
            held: false,
        };
        screen.scene.shell.connect_projects(PROJECTS);
        (screen.scene.shell).connect_settings(SETTINGS, 9, 300, screen.now);
        screen.input(None);
        for _ in 0..random.below(4) {
            let (key, modifiers) = KEYS[random.below(KEYS.len())];
            screen.key(key, modifiers);
        }
        screen.message(random.below(MESSAGES), random);
        screen.input(None);
        if !covered(screen.scene.shell.page()) {
            // Text that was copied at the last moment.
            screen.clipboard = Broker::new();
        }
        match random.below(3) {
            0 => screen.key(PhysicalKey::L, SUPER),
            1 => {
                screen.now += 3_600 * 100;
                screen.input(None);
            }
            _ => screen.cover(|scene| scene.shell.lock()),
        }
        // Not every page has the lock key; an ended session stays ended.
        if !covered(screen.scene.shell.page()) {
            screen.cover(|scene| scene.shell.lock());
        }
        screen.input(None);
        screen
    }
    /// `main` revokes all input of the apps when an event covers or uncovers the desktop.
    fn cover<T>(&mut self, change: impl FnOnce(&mut Scene) -> T) -> T {
        let before = self.scene.shell.blocks_apps();
        let result = change(&mut self.scene);
        if before != self.scene.shell.blocks_apps() {
            self.scene
                .revoke_cover_input(
                    &mut self.damage,
                    [&mut None, &mut None],
                    &mut self.queues,
                    &mut self.clipboard,
                )
                .unwrap();
        }
        result
    }
    /// The order of `main`; `None` is a new turn. Returns whether an app would get this event.
    fn input(&mut self, event: Option<Event>) -> bool {
        if event.is_none() {
            self.scene
                .revoke_new_cover(
                    &mut self.damage,
                    [&mut None, &mut None],
                    &mut self.queues,
                    &mut self.clipboard,
                )
                .unwrap();
        }
        let event = event.and_then(|event| self.scene.prepare_input(event));
        if event.is_none() {
            self.scene.input_drained(0);
        }
        let decision = self
            .scene
            .accept_acknowledged_input(
                self.now,
                event,
                &mut self.damage,
                [&mut None, &mut None],
                &mut self.queues,
                &mut self.clipboard,
            )
            .unwrap();
        let AckDecision::Forward(event) = decision else {
            return false;
        };
        let mut damage = std::mem::replace(&mut self.damage, Damage::new(D.0, D.1).unwrap());
        let app = self.cover(|scene| match event {
            Event::Key(key) => {
                if scene.switcher_key(key, &mut damage).unwrap()
                    || scene.palette_key(key, &mut damage).unwrap()
                {
                    return false;
                }
                let effect = scene.shell.key(key, D.0, D.1, D.2);
                Self::command(scene, effect.command);
                if effect.consumed {
                    return false;
                }
                match key.key {
                    PhysicalKey::F6 if key.action == KeyAction::Press => scene.cycle().unwrap(),
                    PhysicalKey::F10 if key.action == KeyAction::Press => {
                        scene.prepare_session_stop(1).unwrap();
                    }
                    _ => {}
                }
                true
            }
            Event::Mouse { input, x, y } => {
                let held = input.buttons.left();
                let down = held && input.changed.left();
                if !scene.veld_owns_pointer(x, y) {
                    let effect = scene.shell.mouse((x, y), down, held, D.0, D.1, D.2);
                    Self::command(scene, effect.command);
                    if effect.consumed {
                        return false;
                    }
                }
                let app = scene.mouse_with_damage(x, y, down, held, &mut damage);
                app.unwrap().is_some()
            }
            _ => {
                scene.cancel_shell_pointer(&mut damage);
                scene.cancel_palette_input(&mut damage);
                false
            }
        });
        self.damage = damage;
        // A request to close an app also reaches it.
        app | self.scene.take_close_request().is_some()
    }
    fn command(scene: &mut Scene, command: Command) {
        match command {
            Command::Activate(index) => scene.select(index).unwrap(),
            Command::Shutdown | Command::Restart => _ = scene.prepare_session_stop(1).unwrap(),
            _ => {}
        }
    }
    fn key(&mut self, key: PhysicalKey, modifiers: KeyboardModifiers) {
        for action in [KeyAction::Press, KeyAction::Release] {
            let locked = self.locked();
            let app = self.input(Some(Event::Key(KeyboardEvent {
                key,
                action,
                modifiers,
            })));
            assert!(!locked || !app, "an app gets {key:?}");
        }
    }
    fn click(&mut self, x: u32, y: u32) {
        for bits in [1, 0] {
            let locked = self.locked();
            let input = MouseEvent {
                dx: 1,
                dy: 0,
                buttons: MouseButtons::checked(bits).unwrap(),
                changed: MouseButtons::checked(1).unwrap(),
                x_overflow: false,
                y_overflow: false,
            };
            let app = self.input(Some(Event::Mouse { input, x, y }));
            assert!(!locked || !app, "an app gets the pointer at {x},{y}");
        }
    }
    fn locked(&self) -> bool {
        covered(self.scene.shell.page())
    }
    /// What init, a service or an app can cause.
    fn message(&mut self, kind: usize, random: &mut Random) {
        let index = random.below(APPS);
        let none = [&mut None, &mut None];
        match kind {
            // An app that ended cleanly, and one that failed or hung.
            0 => self.scene.close_leaf(index, &mut self.damage).unwrap(),
            1 => self.scene.retire_leaf(index, &mut self.damage).unwrap(),
            2 => {
                self.scene
                    .stop_refused(
                        index == 0,
                        &mut self.damage,
                        none,
                        &mut self.queues,
                        &mut self.clipboard,
                    )
                    .unwrap();
            }
            3 => _ = self.cover(|scene| scene.prepare_session_stop(index as u64 % 3).unwrap()),
            4 | 5 => {
                self.number += 1;
                let part = [ask::RESTORE, 0][kind - 4];
                let payload = question(part, self.number);
                self.scene
                    .project_question(
                        Some((PROJECTS, 0, TAG, &payload)),
                        &mut self.damage,
                        none,
                        &mut self.queues,
                        &mut self.clipboard,
                    )
                    .unwrap();
            }
            6 => {
                let update = [quantum::AVAILABLE, quantum::RETIRED, quantum::FAILED][index % 3];
                self.scene.shell.quantum_update(&[update]);
            }
            7 => _ = self.scene.set_clipboard_notice(Notice::Copied),
            8 => _ = self.scene.theme_change(None, &mut self.damage),
            9 => _ = self.scene.finish_unlock(false, [Some(u64::MAX); APPS]),
            // Another theme, contrast and primary button, or a failure.
            _ => {
                self.scene.shell.settings_tick(self.now);
                if let Some(mut frame) = self.scene.shell.take_settings_request() {
                    let op = u16::from_le_bytes([frame[6], frame[7]]) | proto::REPLY;
                    let changed = (index as u64 % 3) | (1 << 32) | (1 << 49);
                    frame[6..8].copy_from_slice(&op.to_le_bytes());
                    frame[24..32].copy_from_slice(&(random.below(5) as u64).to_le_bytes());
                    let value = encode(proto::defaults()) ^ changed;
                    frame[32..40].copy_from_slice(&value.to_le_bytes());
                    (self.scene.shell).settings_reply(SETTINGS, 0, proto::TAG, &frame);
                }
            }
        }
    }
    fn step(&mut self, random: &mut Random) {
        let before = self.scene.shell.page();
        let kind = random.below(30 + MESSAGES);
        let mut person = true;
        match kind {
            0..=15 => {
                let (key, modifiers) = KEYS[random.below(KEYS.len())];
                self.key(key, modifiers);
            }
            16..=20 => self.click(
                random.below(D.0 as usize) as u32,
                random.below(D.1 as usize) as u32,
            ),
            21..=25 => {
                let controls = self.scene.shell.controls(D.0, D.1, D.2);
                if let Some(control) = controls[random.below(6)] {
                    let b = control.bounds;
                    self.click(b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
                }
            }
            _ => {
                person = false;
                match kind {
                    26 => self.now += 400 * 100,
                    27 => self.now += 5 * 3_600 * 100,
                    28 => _ = self.input(Some(Event::Cancel(CancelReason::Resync))),
                    29 => _ = self.input(Some(Event::PointerLeave)),
                    _ => self.message(kind - 30, random),
                }
                self.input(None);
            }
        }
        let page = self.scene.shell.page();
        if page == Page::Unlocking {
            assert_eq!(self.scene.batch_page(), None);
            assert!(person && covered(before), "{before:?}, step {kind}");
            self.entries += 1;
            // Whoever takes the entry too early waits, also when every app is ready.
            assert!(!self.held || !self.scene.finish_unlock(false, [Some(u64::MAX); APPS]));
            self.cover(|scene| scene.shell.lock());
        }
        let page = self.scene.shell.page();
        assert!(covered(page) && self.scene.shell.blocks_apps(), "{page:?}");
        assert_eq!(self.scene.batch_page(), None, "{page:?}");
        assert!(!self.scene.palette_is_open() && !self.scene.switcher_is_open());
        assert!(!self.scene.overlay_is_open());
    }
    fn picture(&self, apps: &[u32]) -> Vec<u32> {
        let mut pixels = vec![0; (D.0 * D.1) as usize];
        let all = Rect::new(0, 0, D.0, D.1);
        self.scene.render(all, &mut pixels, apps).unwrap();
        pixels
    }
}

#[test]
fn nothing_but_the_entry_itself_uncovers_the_screen_or_reaches_an_app() {
    let apps = [0x0011_2233, 0x00ee_dd00].map(|color| vec![color; MAX_PIXELS]);
    let mut entries = 0;
    for seed in 0..2_000 {
        let run = || {
            let mut random = Random(seed);
            let mut screen = Screen::new(&mut random);
            for _ in 0..40 {
                screen.step(&mut random);
            }
            // What the apps drew changes no pixel.
            if seed % 20 == 0 {
                assert!(screen.picture(&apps[0]) == screen.picture(&apps[1]));
            }
            screen.entries
        };
        entries += catch_unwind(run).unwrap_or_else(|_| panic!("seed {seed}"));
    }
    assert!(entries > 100, "{entries}");
    // Control: without a cover the same comparison sees the apps.
    let mut screen = Screen::new(&mut Random(1));
    screen.scene.shell.open(Page::Desktop);
    assert!(screen.picture(&apps[0]) != screen.picture(&apps[1]));
}

/// Also without a sign-in service a new display shows nothing before init says that
/// the session is open. Then it opens, as such an image has no password to ask for.
#[test]
fn a_new_display_stays_covered_until_init_opens_the_session() {
    let mut entries = 0;
    for seed in 0..1_000 {
        let mut random = Random(seed);
        let mut screen = Screen::new(&mut random);
        screen.scene = Scene::with_apps(D.0, D.1, D.2, &[1; APPS]).unwrap();
        screen.scene.shell.connect_projects(PROJECTS);
        screen.scene.shell.hold();
        screen.held = true;
        for page in [Page::Desktop, Page::Search] {
            screen.scene.shell.open(page);
            assert!(screen.locked(), "{page:?}");
            assert_eq!(screen.scene.batch_page(), None, "{page:?}");
        }
        for _ in 0..seed % 40 {
            screen.step(&mut random);
        }
        entries += screen.entries;
        assert!(screen.cover(Scene::release), "seed {seed}");
        assert!(seed % 40 != 0 || !screen.locked());
        if seed == 0 {
            assert_eq!(screen.scene.batch_page(), Some(Page::Desktop));
            screen.scene.shell.open(Page::Search);
            assert_eq!(screen.scene.batch_page(), Some(Page::Search));
        }
    }
    assert!(entries > 20, "{entries}");
}

/// What the queue of app `n` gives to a request for the next event.
fn offered(queue: &mut Queue, n: usize) -> [u8; wire::SIZE] {
    let request = Request {
        operation: Operation::Peek,
        id: 1,
        epoch: 1,
        arg0: 0,
        arg1: 0,
    };
    queue.handle(n as u64 + 10, &request.encode()).unwrap()
}

#[test]
fn search_that_opens_by_itself_takes_the_input_of_the_apps() {
    let key = Event::Key(KeyboardEvent {
        key: PhysicalKey::A,
        action: KeyAction::Press,
        modifiers: with(false, false, false, false),
    });
    let queue = |n: usize| {
        let mut queue = Queue::new(n as u64 + 10, n as u64 + 1, 1).unwrap();
        queue.push(key).unwrap();
        queue
    };
    // Also in a turn that began on Search and uncovered the desktop first.
    for start in [Page::Desktop, Page::Search] {
        let mut screen = Screen::new(&mut Random(1));
        screen.scene.shell.open(start);
        screen.input(None);
        screen.scene.shell.open(Page::Desktop);
        screen.clipboard = Broker::new();
        screen.queues = (0..APPS).map(queue).collect();
        for index in 0..APPS {
            assert_eq!(screen.scene.shell.page(), Page::Desktop);
            assert_ne!(screen.clipboard.notice(), Notice::Cleared);
            screen.scene.close_leaf(index, &mut screen.damage).unwrap();
            if start == Page::Desktop {
                screen.input(None);
            }
        }
        screen.input(None);
        assert_eq!(screen.scene.shell.page(), Page::Search);
        // Copied text is for the app that Search starts next; a lock clears it.
        assert_ne!(screen.clipboard.notice(), Notice::Cleared);
        for (n, taken) in screen.queues.iter_mut().enumerate() {
            let mut cancelled = queue(n);
            cancelled.cancel(CancelReason::FocusLost).unwrap();
            let taken = offered(taken, n);
            assert_eq!(taken, offered(&mut cancelled, n));
            assert_ne!(taken, offered(&mut queue(n), n));
        }
    }
}
