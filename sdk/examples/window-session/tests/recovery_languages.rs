//! The page of the recovery copy in every language.
//! Language selection is process-wide. Keep this check in its own test binary.
use nieuw_os_graphics::{
    probe,
    text::labels::{set_language, UI},
    Canvas, Rect,
};
use nieuw_os_window_session::{
    session::{AccountId, AuthBroker, AuthFailure, AuthMethod, AuthRequest, BrokerTicket},
    shell::{Shell, UnavailableEnrolment},
};
use std::cell::Cell;
use ui_core::{KeyAction, KeyboardEvent, PhysicalKey};

fn press(shell: &mut Shell<Recovery>, key: PhysicalKey) {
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

/// Whether this start is one of the recovery copy.
struct Recovery<'a>(&'a Cell<bool>);
impl AuthBroker for Recovery<'_> {
    fn recovery_copy(&self) -> bool {
        self.0.get()
    }
    fn lock(&mut self) {}
    fn method_available(&self, _: AccountId, _: AuthMethod) -> bool {
        false
    }
    fn begin(&mut self, _: AuthRequest, _: &[u8]) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
    fn activate(&mut self, _: AuthRequest, _: &BrokerTicket) -> Result<(), AuthFailure> {
        Err(AuthFailure::Unavailable)
    }
}

#[test]
fn the_page_is_whole_in_every_language_at_every_text_size() {
    probe::in_every_language(|tag| {
        for (w, h) in [(800, 500), (1280, 720)] {
            for percent in [100, 150, 200] {
                let recovery = Cell::new(false);
                let broker = Recovery(&recovery);
                let mut shell = Shell::with_services(false, broker, UnavailableEnrolment, &[]);
                // The text size as a person sets it: found by its name, then changed.
                use PhysicalKey::{Enter, F3, M, O, Z};
                for key in [F3, Z, O, O, M, Enter] {
                    press(&mut shell, key);
                }
                for _ in 0..4 {
                    if shell.text_percent() != percent {
                        press(&mut shell, Enter);
                    }
                }
                assert_eq!(shell.text_percent(), percent);
                // Settings chose its own language with the change.
                set_language(Some(tag));
                recovery.set(true);
                assert!(shell.show_recovery_copy());
                let mut pixels = vec![0; (w * h) as usize];
                let drawn = probe::record(|| {
                    let mut canvas = Canvas::new(Rect::new(0, 0, w, h), &mut pixels).unwrap();
                    shell.render(&mut canvas, w, h, 1, 0);
                });
                let at = format!("{tag} {w} {percent}");
                assert_eq!(UI.language_tag(), tag);
                assert!(drawn.iter().all(|d| d.lost == 0), "{at}");
                assert!(probe::overlaps(&drawn).is_empty(), "{at}");
                let all = drawn.iter().map(|d| &*d.text).collect::<Vec<_>>().join(" ");
                for text in [UI.system_damaged(), UI.system_damaged_why()] {
                    assert!(all.contains(text), "{at}: {all}");
                }
                // The place of a notice is inside the panel.
                let panel = shell.panel(w, h, 1);
                assert!(panel.y + panel.height as i32 <= h as i32, "{at}: {panel:?}");
            }
        }
    });
}
