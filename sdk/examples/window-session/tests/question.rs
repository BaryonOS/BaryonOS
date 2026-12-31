//! The question of the project service in the trusted shell, driven through the
//! real scene, keys and pointer. Host evidence only.
use byuf_client::wire::{ask, op, outcome, Header, HEADER, TAG};
use nieuw_os_graphics::{text::labels::UI, Font, Rect, Size, Weight};
use nieuw_os_input_core::Event;
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use nieuw_os_window_session::{
    clipboard::Broker,
    input::Queue,
    scene::{AckDecision, Damage, Scene},
    shell::Page,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const SERVICE: u64 = 77;
const D: (u32, u32, u32) = (1280, 720, 1);

struct Desk {
    scene: Scene,
    damage: Damage,
    queues: [Queue; 2],
    clipboard: Broker,
    now: u64,
}
fn frame(part: u8, number: u32, back: u32, name: &[u8]) -> Vec<u8> {
    let h = Header {
        op: op::QUESTION,
        part,
        total: number,
        offset: back,
        ..Header::default()
    };
    [&h.encode()[..], name].concat()
}
impl Desk {
    fn new() -> Self {
        let mut scene = Scene::new(D.0, D.1, D.2, [1, 2]).unwrap();
        scene.shell.connect_projects(SERVICE);
        assert_eq!((scene.shell.page(), scene.focused), (Page::Desktop, 0));
        Self {
            scene,
            damage: Damage::new(D.0, D.1).unwrap(),
            queues: [1, 2].map(|i| Queue::new(i + 9, i, 1).unwrap()),
            clipboard: Broker::new(),
            now: 1000,
        }
    }
    fn turn(&mut self, message: Option<(u64, usize, u64, &[u8])>) {
        let (mut capture, mut hover) = (Some(0), Some(0));
        let before = self.scene.shell.page();
        self.scene
            .project_question(
                message,
                &mut self.damage,
                [&mut capture, &mut hover],
                &mut self.queues,
                &mut self.clipboard,
            )
            .unwrap();
        // Every change of the cover takes the pointer from the apps.
        let changed = before != self.scene.shell.page();
        assert_eq!(capture, hover);
        assert!(!changed || capture.is_none() && self.damage.has_pending());
    }
    fn receive(&mut self, payload: &[u8]) {
        self.turn(Some((SERVICE, 0, TAG, payload)));
    }
    /// The question is on the screen, and long enough to be read.
    fn ask(&mut self, kind: u8, number: u32) {
        self.receive(&frame(kind, number, 1, b"Pears"));
        assert_eq!(self.scene.shell.page(), Page::Question);
        self.wait(0);
        self.wait(MONOTONIC_HZ);
    }
    fn wait(&mut self, ticks: u64) {
        self.now += ticks;
        self.scene.shell.set_time(self.now);
        self.scene.question_painted(self.now);
    }
    fn action(&mut self, key: PhysicalKey, action: KeyAction) {
        let event = KeyboardEvent {
            key,
            action,
            modifiers: KeyboardModifiers::default(),
        };
        self.scene.shell.key(event, D.0, D.1, D.2);
    }
    fn key(&mut self, key: PhysicalKey) {
        self.action(key, KeyAction::Press);
        self.action(key, KeyAction::Release);
    }
    fn click(&mut self, index: usize) {
        let shell = &mut self.scene.shell;
        let b = shell.controls(D.0, D.1, D.2)[index].unwrap().bounds;
        let p = (b.x as u32 + 5, b.y as u32 + 5);
        shell.mouse(p, true, true, D.0, D.1, D.2);
        shell.mouse(p, false, false, D.0, D.1, D.2);
    }
    /// What goes to the service, in order.
    fn sent(&mut self) -> Vec<(u32, u8)> {
        let questions = self.scene.shell.questions().unwrap();
        std::iter::from_fn(|| {
            let out = questions.outgoing()?;
            questions.sent();
            // The payload of a message starts at byte 64, its tag at byte 8.
            assert_eq!(out.as_bytes()[8..16], TAG.to_le_bytes());
            let (h, _) = Header::decode(&out.as_bytes()[64..64 + HEADER]).unwrap();
            assert_eq!(h.op, op::ANSWER);
            Some((h.total, h.part))
        })
        .collect()
    }
}

#[test]
fn only_the_user_allows_and_only_after_a_second() {
    let mut d = Desk::new();
    d.receive(&frame(ask::RESTORE, 5, 2, "Pears é".as_bytes()));
    assert_eq!(d.scene.shell.page(), Page::Question);
    assert_eq!(d.sent(), [(5, outcome::WAITING)]);
    let shell = &d.scene.shell;
    assert_eq!(shell.heading(), UI.ask_restore());
    let lines = [
        "“Pears é”",
        UI.editor_earlier(),
        UI.ask_restore_effect(),
        "",
    ];
    assert_eq!(shell.lines(), lines);
    let labels = (shell.controls(D.0, D.1, D.2)).map(|c| c.map(|c| c.label));
    let shown = [Some(UI.editor_cancel()), Some(UI.ask_allow_restore()), None];
    assert_eq!(labels[..3], shown);
    // Refusing has the focus.
    assert_eq!(shell.focus(), 0);
    // Nothing counts before the first whole frame, whatever time passes.
    d.now += 10 * MONOTONIC_HZ;
    d.scene.shell.set_time(d.now);
    for key in [PhysicalKey::Enter, PhysicalKey::Escape] {
        d.key(key);
    }
    d.click(1);
    assert_eq!((d.scene.shell.page(), d.sent()), (Page::Question, vec![]));
    // Then a permission needs one more second.
    d.wait(0);
    d.click(1);
    d.wait(MONOTONIC_HZ - 1);
    d.click(1);
    assert_eq!((d.scene.shell.page(), d.sent()), (Page::Question, vec![]));
    // The same number again is the same question: neither its time nor the
    // focus starts again.
    assert_eq!(d.scene.shell.focus(), 1);
    d.receive(&frame(ask::RESTORE, 5, 2, b"Other"));
    assert_eq!(d.scene.shell.focus(), 1);
    assert_eq!(d.scene.shell.lines(), lines);
    d.wait(1);
    d.key(PhysicalKey::Enter);
    assert_eq!(d.scene.shell.page(), Page::Desktop);
    let both = [(5, outcome::WAITING), (5, outcome::ALLOWED)];
    assert_eq!(d.sent(), both);
    // The answer was lost: it goes out again, without a dialog.
    d.receive(&frame(ask::RESTORE, 5, 2, b"Pears"));
    assert_eq!(
        (d.scene.shell.page(), d.sent()),
        (Page::Desktop, both.to_vec())
    );
}

fn idle(d: &mut Desk) -> bool {
    (d.scene)
        .lock_if_idle(
            d.now,
            &mut d.damage,
            [&mut None, &mut None],
            &mut d.queues,
            &mut d.clipboard,
        )
        .unwrap()
}

fn turn_black_after_a_minute(d: &mut Desk) {
    d.scene.shell.open(Page::Settings);
    for label in [UI.display(), UI.blank_never()] {
        let topic = |l: &str| l.split(" · ").next().unwrap().to_owned();
        let controls = d.scene.shell.controls(D.0, D.1, D.2);
        let index = (controls.iter().flatten()).position(|c| topic(c.label) == topic(label));
        d.click(index.unwrap());
    }
    d.scene.shell.open(Page::Desktop);
    assert!(!idle(d));
}

/// The screen turns black after a minute without input. Returns when `start` has drawn.
fn return_from_black(d: &mut Desk, start: impl FnOnce(&mut Desk)) {
    turn_black_after_a_minute(d);
    start(d);
    d.now += 60 * MONOTONIC_HZ;
    assert!(!idle(d));
    // The user returns before the black frame is complete: no `wait` here.
    // The waking press goes nowhere, and the next one comes too early.
    let event = Event::Key(KeyboardEvent {
        key: PhysicalKey::Enter,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers::default(),
    });
    let prepared = d.scene.prepare_input(event);
    let result = (d.scene).accept_acknowledged_input(
        d.now,
        prepared,
        &mut d.damage,
        [&mut None, &mut None],
        &mut d.queues,
        &mut d.clipboard,
    );
    assert!(matches!(result, Ok(AckDecision::Ignored)));
    d.wait(0);
}

#[test]
fn a_permission_needs_a_second_after_a_black_screen() {
    let mut d = Desk::new();
    return_from_black(&mut d, |d| d.ask(ask::RESTORE, 1));
    d.click(1);
    d.wait(MONOTONIC_HZ - 1);
    d.click(1);
    assert_eq!(d.scene.shell.page(), Page::Question);
    assert_eq!(d.sent(), [(1, outcome::WAITING)]);
    d.wait(1);
    d.click(1);
    assert_eq!(d.sent(), [(1, outcome::ALLOWED)]);
}

#[test]
fn a_permission_needs_a_second_after_the_page_without_input() {
    let mut d = Desk::new();
    let follow = |d: &mut Desk, word| d.scene.follow_input(word, d.now, &mut d.damage);
    follow(&mut d, 0x10c);
    // Long enough on the screen, and then the page covers it.
    d.ask(ask::RESTORE, 1);
    d.now += 2 * MONOTONIC_HZ;
    assert_eq!(follow(&mut d, 0x10c), Some(0x10c));
    d.wait(MONOTONIC_HZ);
    assert_eq!(follow(&mut d, 0), Some(0));
    d.click(1);
    d.wait(0);
    d.wait(MONOTONIC_HZ - 1);
    d.click(1);
    assert_eq!(d.sent(), [(1, outcome::WAITING)]);
    d.wait(1);
    d.click(1);
    assert_eq!(d.sent(), [(1, outcome::ALLOWED)]);
}

/// A keyboard can work again before the next turn takes the page away.
#[test]
fn a_press_on_the_page_without_input_does_nothing_to_what_it_covers() {
    let mut d = Desk::new();
    let follow = |d: &mut Desk, word| d.scene.follow_input(word, d.now, &mut d.damage);
    let send = |d: &mut Desk, action| {
        let event = d.scene.prepare_input(Event::Key(KeyboardEvent {
            key: PhysicalKey::Enter,
            action,
            modifiers: KeyboardModifiers::default(),
        }));
        let owners = [&mut None, &mut None];
        let (queues, clipboard) = (&mut d.queues, &mut d.clipboard);
        (d.scene)
            .accept_acknowledged_input(d.now, event, &mut d.damage, owners, queues, clipboard)
            .unwrap()
    };
    follow(&mut d, 0x10c);
    d.now += 3 * MONOTONIC_HZ;
    follow(&mut d, 0x10c);
    assert_eq!(send(&mut d, KeyAction::Press), AckDecision::Ignored);
    // Nor does its release, once the page is gone. The next press counts.
    follow(&mut d, 0);
    assert_eq!(send(&mut d, KeyAction::Release), AckDecision::Ignored);
    assert!(matches!(
        send(&mut d, KeyAction::Press),
        AckDecision::Forward(_)
    ));
}

#[test]
fn the_page_without_input_is_bright_on_a_black_screen_and_closing_it_wakes_the_screen() {
    let mut d = Desk::new();
    let light = |d: &Desk| {
        let all = Rect::new(0, 0, D.0, D.1);
        let mut pixels = vec![0u32; (D.0 * D.1) as usize];
        d.scene
            .render(all, &mut pixels, &vec![0; 8_000_000])
            .unwrap();
        pixels.iter().filter(|p| **p & 0xffffff != 0).count()
    };
    turn_black_after_a_minute(&mut d);
    d.now += 60 * MONOTONIC_HZ;
    idle(&mut d);
    assert_eq!(light(&d), 0);
    let follow = |d: &mut Desk, word| d.scene.follow_input(word, d.now, &mut d.damage);
    follow(&mut d, 0x10c);
    d.now += 3 * MONOTONIC_HZ;
    assert_eq!(follow(&mut d, 0x10c), Some(0x10c));
    let page = light(&d);
    assert!(page > 0);
    assert_eq!(follow(&mut d, 0), Some(0));
    assert!(light(&d) > 0);
    assert!(!idle(&mut d));
    assert!(light(&d) > 0);
    // It goes dark again after a minute, and the page does not put off the lock.
    d.now += 60 * MONOTONIC_HZ;
    assert!(!idle(&mut d));
    assert_eq!(light(&d), 0);
    for _ in 0..60 {
        let locked = idle(&mut d);
        if locked {
            return;
        }
        follow(&mut d, 0x10c);
        d.now += 10 * MONOTONIC_HZ;
        follow(&mut d, 0x10c);
        follow(&mut d, 0);
    }
    panic!("a connection that comes and goes keeps the desktop unlocked");
}

#[test]
fn a_warning_before_shutdown_needs_a_second_after_a_black_screen() {
    let mut d = Desk::new();
    let stops = |d: &mut Desk| {
        d.scene.shell.set_time(d.now);
        d.scene.prepare_session_stop(2).unwrap()
    };
    return_from_black(&mut d, |d| {
        assert!(!stops(d));
        d.wait(0);
    });
    d.wait(MONOTONIC_HZ - 1);
    assert!(!stops(&mut d));
    d.wait(1);
    assert!(stops(&mut d));
}

#[test]
fn three_refusals_in_a_row_pause_the_questions() {
    let mut d = Desk::new();
    let refused = |n| vec![(n, outcome::WAITING), (n, outcome::REFUSED)];
    let refuse: [fn(&mut Desk); 3] = [
        |d| d.key(PhysicalKey::Enter),
        |d| d.key(PhysicalKey::Escape),
        |d| d.click(0),
    ];
    // An allowance starts the count again.
    for (n, end) in refuse.iter().take(2).enumerate() {
        d.ask(ask::EXPORT, n as u32);
        end(&mut d);
        assert_eq!(d.sent(), refused(n as u32));
    }
    d.ask(ask::EXPORT, 2);
    d.click(1);
    assert_eq!(d.sent()[1], (2, outcome::ALLOWED));
    for (n, end) in (3..).zip(refuse) {
        d.ask(ask::RECOVER, n);
        end(&mut d);
        assert_eq!(
            (d.scene.shell.page(), d.sent()),
            (Page::Desktop, refused(n))
        );
    }
    for n in 6..9 {
        d.receive(&frame(ask::RESTORE, n, 1, b"Pears"));
        let later = vec![(n, outcome::WAITING), (n, outcome::LATER)];
        assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, later));
        d.wait(99 * MONOTONIC_HZ);
    }
    // After five minutes there is one question. A refusal starts a new pause.
    d.wait(3 * MONOTONIC_HZ);
    d.ask(ask::EXPORT, 9);
    d.click(0);
    d.receive(&frame(ask::EXPORT, 10, 0, b"Pears"));
    assert_eq!(d.scene.shell.page(), Page::Desktop);
    // An allowance ends it.
    d.wait(300 * MONOTONIC_HZ);
    d.ask(ask::EXPORT, 11);
    d.click(1);
    d.sent();
    for n in 12..14 {
        d.ask(ask::EXPORT, n);
        d.click(0);
    }
    d.ask(ask::EXPORT, 14);
}

#[test]
fn a_client_cannot_avoid_the_limit_by_taking_questions_back() {
    // It closes its file, or asks something else.
    for again in [false, true] {
        let mut d = Desk::new();
        let mut pages = 0;
        for n in 0..200 {
            d.receive(&frame(ask::EXPORT, n, 0, b"Pears"));
            pages += u32::from(d.scene.shell.page() == Page::Question);
            d.wait(0);
            if !again {
                d.receive(&frame(0, n, 0, b""));
            }
        }
        assert_eq!(pages, 3, "again: {again}");
        assert_eq!(d.scene.shell.page(), Page::Desktop);
    }
}

#[test]
fn a_question_that_nobody_can_answer_leaves_the_screen() {
    // The service took it back. That needs no answer.
    let mut d = Desk::new();
    d.ask(ask::RESTORE, 1);
    d.receive(&frame(0, 1, 0, b""));
    let confirmed = vec![(1, outcome::WAITING)];
    assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, confirmed));
    // Files is no longer the active window, was closed, or something covers it.
    let ends: [fn(&mut Desk); 5] = [
        |d| d.scene.select(1).unwrap(),
        |d| d.scene.close_leaf(0, &mut d.damage).unwrap(),
        |d| d.scene.retire_leaf(0, &mut d.damage).unwrap(),
        |d| d.scene.shell.lock(),
        |d| d.scene.shell.open(Page::Session),
    ];
    let withdrawn = [(1, outcome::WAITING), (1, outcome::WITHDRAWN)];
    for (i, end) in ends.into_iter().enumerate() {
        let mut d = Desk::new();
        d.ask(ask::RESTORE, 1);
        end(&mut d);
        d.turn(None);
        assert_ne!(d.scene.shell.page(), Page::Question, "end {i}");
        assert_eq!(d.sent(), withdrawn, "end {i}");
        // It does not count as a refusal, and there is none in that state.
        let mut d = Desk::new();
        end(&mut d);
        let page = d.scene.shell.page();
        d.receive(&frame(ask::RESTORE, 1, 1, b"Pears"));
        assert_eq!(d.scene.shell.page(), page, "end {i}");
        assert_eq!(d.sent(), withdrawn, "end {i}");
    }
    // A service that has ended gets nothing, and the desktop comes back.
    let mut d = Desk::new();
    d.ask(ask::RESTORE, 1);
    d.scene.shell.questions().unwrap().lost();
    d.turn(None);
    assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, vec![]));
}

#[test]
fn a_new_service_starts_with_question_one_and_gets_no_old_answer() {
    const NEXT: u64 = 91;
    let next = |d: &mut Desk, payload: &[u8]| d.turn(Some((NEXT, 0, TAG, payload)));
    let first = frame(ask::RESTORE, 1, 1, b"Plums");
    for allowed in [false, true] {
        let mut d = Desk::new();
        d.ask(ask::RESTORE, 1);
        if allowed {
            // The answer waits when the lock comes.
            let questions = d.scene.shell.questions().unwrap();
            assert!(questions.choose(true, d.now));
        }
        d.scene.shell.connect_projects(0);
        d.turn(None);
        assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, vec![]));
        // Nobody is the service now, also not the old one.
        d.receive(&first);
        next(&mut d, &first);
        assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, vec![]));

        d.scene.shell.connect_projects(NEXT);
        d.receive(&first);
        assert_eq!(d.scene.shell.page(), Page::Desktop);
        next(&mut d, &first);
        assert_eq!(d.scene.shell.page(), Page::Question);
        let shown = d.scene.shell.questions().unwrap().shown().unwrap().name() == "Plums";
        assert!(shown);
        assert_eq!(d.sent(), [(1, outcome::WAITING)], "no answer from before");
    }
}

#[test]
fn a_silent_service_loses_its_question() {
    let mut d = Desk::new();
    // Silence without a question says nothing about the client.
    d.turn(None);
    for _ in 0..4 {
        d.wait(25 * MONOTONIC_HZ);
        d.turn(None);
    }
    d.ask(ask::RESTORE, 1);
    d.turn(None);
    // Its reminder of every ten seconds keeps the question, however long.
    for _ in 0..6 {
        d.wait(24 * MONOTONIC_HZ);
        d.turn(None);
        assert_eq!(d.scene.shell.page(), Page::Question);
        d.receive(&frame(ask::RESTORE, 1, 1, b"Pears"));
        d.turn(None);
    }
    assert_eq!(d.sent(), [(1, outcome::WAITING)]);
    d.wait(25 * MONOTONIC_HZ);
    d.turn(None);
    assert_eq!(d.scene.shell.page(), Page::Desktop);
    assert_eq!(d.sent(), [(1, outcome::WITHDRAWN)]);
    // The client can cause the silence, so it counts toward the limit.
    for number in 2..=3 {
        d.ask(ask::RESTORE, number);
        d.turn(None);
        d.wait(25 * MONOTONIC_HZ);
        d.turn(None);
        let ends = [(number, outcome::WAITING), (number, outcome::WITHDRAWN)];
        assert_eq!(d.sent(), ends);
    }
    d.receive(&frame(ask::RESTORE, 4, 1, b"Pears"));
    assert_eq!(d.scene.shell.page(), Page::Desktop);
    assert_eq!(d.sent(), [(4, outcome::WAITING), (4, outcome::LATER)]);
}

#[test]
fn a_newer_question_replaces_the_older_one_and_starts_again() {
    let mut d = Desk::new();
    d.ask(ask::RESTORE, 1);
    d.key(PhysicalKey::Tab);
    // The service sends only the present state.
    d.receive(&frame(ask::EXPORT, 2, 0, b"Plums"));
    assert_eq!(d.scene.shell.page(), Page::Question);
    assert_eq!(d.scene.shell.focus(), 0);
    let export = [UI.ask_export_original(), UI.ask_export_effect(), ""];
    assert_eq!(d.scene.shell.lines()[0], "“Plums”");
    assert_eq!(d.scene.shell.lines()[1..], export);
    d.click(1);
    d.wait(0);
    d.click(1);
    assert_eq!(d.scene.shell.page(), Page::Question);
    assert_eq!(d.sent(), [(2, outcome::WAITING)]);
}

#[test]
fn a_key_from_before_the_question_does_not_answer_it() {
    let mut d = Desk::new();
    d.action(PhysicalKey::Enter, KeyAction::Press);
    d.ask(ask::RESTORE, 1);
    for action in [KeyAction::Repeat, KeyAction::Release] {
        d.action(PhysicalKey::Enter, action);
        assert_eq!(d.scene.shell.page(), Page::Question);
    }
    // Neither does a button that was already down.
    let b = d.scene.shell.controls(D.0, D.1, D.2)[1].unwrap().bounds;
    let p = (b.x as u32 + 5, b.y as u32 + 5);
    d.scene.shell.mouse(p, false, false, D.0, D.1, D.2);
    assert_eq!(d.scene.shell.page(), Page::Question);
}

#[test]
fn a_press_from_before_the_first_frame_does_not_count_later() {
    let mut d = Desk::new();
    d.receive(&frame(ask::EXPORT, 1, 0, b"Pears"));
    d.key(PhysicalKey::Tab);
    let b = d.scene.shell.controls(D.0, D.1, D.2)[1].unwrap().bounds;
    let p = (b.x as u32 + 5, b.y as u32 + 5);
    d.scene.shell.mouse(p, true, true, D.0, D.1, D.2);
    assert_eq!(d.scene.shell.focus(), 0);
    d.wait(0);
    d.wait(MONOTONIC_HZ);
    d.scene.shell.mouse(p, false, false, D.0, D.1, D.2);
    assert_eq!(d.scene.shell.page(), Page::Question);
    assert_eq!(d.sent(), [(1, outcome::WAITING)]);
    // The same press and release work once the question is visible.
    d.click(1);
    assert_eq!(d.sent(), [(1, outcome::ALLOWED)]);
}

#[test]
fn only_the_service_can_ask_and_a_name_stays_one_line_of_text() {
    let mut d = Desk::new();
    let good = frame(ask::RESTORE, 1, 1, b"Pears");
    let answer = Header {
        op: op::ANSWER,
        part: outcome::ALLOWED,
        total: 1,
        ..Header::default()
    };
    d.turn(Some((SERVICE + 1, 0, TAG, &good)));
    d.turn(Some((SERVICE, 1, TAG, &good)));
    d.turn(Some((SERVICE, 0, TAG + 1, &good)));
    d.receive(&good[..HEADER - 1]);
    d.receive(&answer.encode());
    assert_eq!((d.scene.shell.page(), d.sent()), (Page::Desktop, vec![]));
    for (name, drawn) in [
        ("a\nb\u{202e}c\u{200b}".as_bytes(), "“a?b?c?”"),
        // Quotation marks of the kind that the dialog puts around the name.
        ("a”b“c„d\u{a0}".as_bytes(), "“a?b?c?d?”"),
        // A line separator, marks and invisible characters.
        (
            "a\u{2028}\u{200f}\u{61c}\u{2060}\u{feff}\u{ad}".as_bytes(),
            "“a??????”",
        ),
        (b"", UI.ask_unverified()),
        (b"\xff", UI.ask_unverified()),
        (&[b'x'; 33], UI.ask_unverified()),
    ] {
        let mut d = Desk::new();
        d.receive(&frame(ask::RECOVER, 1, 1, name));
        assert_eq!(d.scene.shell.lines()[0], drawn);
    }
}

#[test]
fn every_question_fits_at_every_size() {
    for (w, h, s) in [
        (800, 600, 1),
        (1024, 768, 1),
        (1280, 720, 1),
        (1000, 500, 1),
        (1600, 1000, 2),
        (1920, 1080, 2),
    ] {
        let body = Font::new(Size::Body, Weight::Regular, s == 2);
        let title = Font::new(Size::Title, Weight::Semibold, s == 2);
        for kind in [ask::RESTORE, ask::RECOVER, ask::EXPORT] {
            for name in [&[b'W'; 32][..], b""] {
                let mut scene = Scene::new(w, h, s, [1, 2]).unwrap();
                scene.shell.connect_projects(SERVICE);
                let payload = frame(kind, 1, 1, name);
                let shell = &mut scene.shell;
                assert!(shell.project_message(SERVICE, 0, TAG, &payload, true));
                let panel = shell.panel(w, h, s);
                let room = panel.width - 56 * s;
                assert!(title.measure(shell.heading()) <= room);
                assert!(body.measure(shell.detail()) <= room);
                for line in shell.lines() {
                    assert!(body.measure(line) <= room, "{line} at {w}");
                }
                // The lines end above the first control.
                let lines = panel.y + (120 + 2 * 34) * s as i32 + body.height() as i32;
                assert!(lines < shell.controls(w, h, s)[0].unwrap().bounds.y);
                let bottom = panel.y + panel.height as i32;
                for control in shell.controls(w, h, s).into_iter().flatten() {
                    assert!(body.measure(control.label) + 72 * s <= control.bounds.width);
                    assert!(control.bounds.y + control.bounds.height as i32 <= bottom);
                }
            }
        }
    }
}
