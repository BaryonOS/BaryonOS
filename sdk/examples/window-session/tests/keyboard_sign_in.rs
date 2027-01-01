//! The button for another keyboard layout on the sign-in page, and the page it opens, in
//! every language at every size.
//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{
    probe,
    text::labels::{set_language, UI},
    Canvas, Rect,
};
use nieuw_os_window_session::{
    session::{AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerTicket},
    shell::{LocalProfile, Page, Shell, UnavailableEnrolment},
};
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

/// A sign-in service that knows one account.
struct Service {
    recovery: bool,
    recovery_start: bool,
}
impl AuthBroker for Service {
    fn lock(&mut self) {}
    fn method_available(&self, _: AccountId, method: AuthMethod) -> bool {
        method == AuthMethod::Password
    }
    fn offers_recovery(&self) -> bool {
        self.recovery
    }
    fn recovery_start(&self) -> bool {
        self.recovery_start
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
}
type Screen = Shell<Service>;

fn press(shell: &mut Screen, key: PhysicalKey) {
    for action in [KeyAction::Press, KeyAction::Release] {
        let modifiers = Default::default();
        let event = KeyboardEvent {
            key,
            action,
            modifiers,
        };
        shell.key(event, 1280, 720, 1);
    }
}
/// The text size as a person sets it: found by its name, then changed.
fn enlarge(shell: &mut Screen, percent: u16) {
    use PhysicalKey::{Enter, F3, M, O, Z};
    for key in [F3, Z, O, O, M, Enter] {
        press(shell, key);
    }
    for _ in 0..4 {
        if shell.text_percent() != percent {
            press(shell, Enter);
        }
    }
    assert_eq!(shell.text_percent(), percent);
}
fn click(shell: &mut Screen, (w, h, scale): (u32, u32, u32), labels: &[&str]) {
    let all = shell.controls(w, h, scale);
    let found = all.iter().flatten().find(|c| labels.contains(&c.label));
    let b = found.expect(labels[0]).bounds;
    let p = (b.x as u32 + b.width / 2, b.y as u32 + b.height / 2);
    shell.mouse(p, true, true, w, h, scale);
    shell.mouse(p, false, false, w, h, scale);
}
/// Everything is whole and in a place of its own.
fn check(shell: &Screen, (w, h, scale): (u32, u32, u32), at: &str) {
    let screen = Rect::new(0, 0, w, h);
    let mut pixels = vec![0; (w * h) as usize];
    let drawn = probe::record(|| {
        let mut canvas = Canvas::new(screen, &mut pixels).unwrap();
        shell.render(&mut canvas, w, h, scale, 0);
    });
    let panel = shell.panel(w, h, scale);
    let own = |d: &&probe::Drawn| panel.intersects(d.ink) && d.text != UI.guest_warning();
    let drawn = drawn.iter().filter(own).cloned().collect::<Vec<_>>();
    assert_eq!(probe::faults(&drawn), Vec::<String>::new(), "{at}");
    assert_eq!(probe::overlaps(&drawn), Vec::<String>::new(), "{at}");
    let all = shell.controls(w, h, scale);
    for (n, c) in all.iter().flatten().enumerate() {
        let b = c.bounds;
        let end = (b.x + b.width as i32 - 1, b.y + b.height as i32 - 1);
        assert!(
            screen.contains(b.x, b.y) && screen.contains(end.0, end.1),
            "{at}: {}",
            c.label
        );
        for other in all.iter().flatten().skip(n + 1) {
            let apart = !b.intersects(other.bounds);
            assert!(apart, "{at}: {} {}", c.label, other.label);
        }
    }
}

#[test]
fn another_layout_can_be_chosen_before_the_sign_in_in_every_language() {
    let id = AccountId::new(1).unwrap();
    let list = &*Box::leak(Box::new([LocalProfile { id, name: "Anna" }]));
    probe::in_every_language(|tag| {
        for size in [(800, 500, 1), (1280, 720, 1), (1600, 1000, 2)] {
            for (percent, recovery) in [(100, true), (100, false), (150, true), (200, true)] {
                let broker = Service {
                    recovery,
                    recovery_start: false,
                };
                let mut shell = Shell::with_services(true, broker, UnavailableEnrolment, list);
                shell.open(Page::Desktop);
                enlarge(&mut shell, percent);
                set_language(Some(tag));
                let at = |page| format!("{tag} {size:?} {percent}% {recovery} {page}");
                shell.open(Page::Users);
                click(&mut shell, size, &["Anna"]);
                assert_eq!(shell.page(), Page::Auth);
                check(&shell, size, &at("sign-in"));
                click(&mut shell, size, &[UI.keyboard_row(), UI.keyboard_change()]);
                assert_eq!(shell.page(), Page::Keyboard);
                assert_eq!(shell.notice_line(), UI.keyboard_start_only());
                check(&shell, size, &at("keyboard"));
                // The second half of a double click does not count.
                click(&mut shell, size, &[UI.editor_back()]);
                assert_eq!(shell.page(), Page::Keyboard);
                shell.advance_time(1000);
                click(&mut shell, size, &[UI.editor_back()]);
                assert_eq!(shell.page(), Page::Auth);
                // The same beside the recovery key, in a recovery start.
                let broker = Service {
                    recovery,
                    recovery_start: true,
                };
                let mut shell = Shell::with_services(true, broker, UnavailableEnrolment, list);
                set_language(Some("en"));
                shell.open(Page::Desktop);
                enlarge(&mut shell, percent);
                set_language(Some(tag));
                shell.lock();
                assert!(shell.show_recovery_copy());
                assert_eq!(shell.page(), Page::RecoveryCopy);
                check(&shell, size, &at("recovery key"));
                click(&mut shell, size, &[UI.keyboard_row(), UI.keyboard_change()]);
                assert_eq!(shell.notice_line(), UI.keyboard_here_only());
                check(&shell, size, &at("keyboard in a recovery start"));
                // The second half of a double click does not count.
                click(&mut shell, size, &[UI.editor_back()]);
                assert_eq!(shell.page(), Page::Keyboard);
                shell.advance_time(1000);
                click(&mut shell, size, &[UI.editor_back()]);
                assert_eq!(shell.page(), Page::RecoveryCopy);
                set_language(Some("en"));
            }
        }
    });
}
