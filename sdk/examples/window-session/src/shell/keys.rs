//! First use: the keyboard layout, and a field to try it. The choice counts at once for
//! what is typed after it, and is saved with the other choices of first use.
use super::*;
use crate::places;
use ui_core::{Accent, KeyboardModifiers, Layout as Keys, LAYOUTS};

/// The action of layout 0; each layout has its own.
pub(super) const KEYS: u8 = 192;
const KEYS_END: u8 = KEYS + LAYOUTS.len() as u8 - 1;
/// Where people use each layout.
#[rustfmt::skip]
const USED: [&[&str]; LAYOUTS.len()] = [
    &["US"], &["NL"], &["GB"], &["IE"], &["BE"], &["FR"], &["CH", "LU"], &["CH", "LI"],
    &["DE", "AT"], &["ES"], &["PT"], &["IT"], &["DK"], &["NO"], &["SE"], &["FI"], &["EE"],
    &["LV"], &["LT"], &["PL"], &["CZ"], &["CZ"], &["SK"], &["SK"], &["HU"], &["SI"], &["HR"],
    &["RO"], &["MT"], &["GR", "CY"], &["BG"], &["BG"],
];
/// Right of Tab, right of T, the lowest letter at the left, 2 with Shift, right of L.
const LOOK_AT: [(PhysicalKey, bool); 5] = [
    (PhysicalKey::Q, false),
    (PhysicalKey::Y, false),
    (PhysicalKey::Z, false),
    (PhysicalKey::Digit2, true),
    (PhysicalKey::Semicolon, false),
];

pub(super) struct Keyboards {
    /// Chosen but not stored yet.
    pub(super) chosen: Option<u8>,
    /// Chosen on the sign-in page. It counts for this start, and is saved once somebody
    /// signed in.
    pub(super) start: Option<u8>,
    /// Asked by Settings. Once it is stored it replaces `start`, unless that is newer.
    pub(super) saving: Option<u8>,
    /// The page was opened from the sign-in page, and covers a session like that page.
    pub(super) asked: bool,
    /// Opening it erased a password.
    erased: bool,
    /// The first of the list: what was chosen or proposed when the page opened.
    lead: u8,
    /// The place in the list where the page begins, after a letter.
    pub(super) from: u8,
}
impl Keyboards {
    pub(super) const NONE: Self = Self {
        chosen: None,
        start: None,
        saving: None,
        asked: false,
        erased: false,
        lead: 0,
        from: 0,
    };
}

/// The name on the screen. Only the letters for Bulgarian can draw the whole Bulgarian names.
pub(super) fn name(layout: &Keys) -> &'static str {
    match (UI.language_tag(), layout.name) {
        ("bg", "Български (BDS)") => "Български (БДС)",
        ("bg", "Български (QWERTY)") => "Български (фонетична)",
        (_, name) => name,
    }
}
/// The layouts of the country of `zone`, then those of the countries of the language.
fn proposals(zone: settings::Zone, language: &str) -> impl Iterator<Item = u8> + '_ {
    let zones = core::iter::once(zone).chain(places::suggestions(language));
    let codes = zones.filter_map(places::country_code);
    codes
        .flat_map(|code| {
            (0..)
                .zip(USED)
                .filter(move |(_, used)| used.contains(&code))
        })
        .map(|(number, _)| number)
}
/// A newer version can have stored a layout that this one does not have. That types as the first.
fn known(stored: Option<u8>) -> Option<u8> {
    stored.filter(|&number| usize::from(number) < LAYOUTS.len())
}
/// The five signs of `LOOK_AT` as they stand on the keys.
fn signs(layout: &Keys) -> [char; LOOK_AT.len()] {
    LOOK_AT.map(|(key, shift)| {
        let modifiers = KeyboardModifiers {
            left_shift: shift,
            ..Default::default()
        };
        let (mut held, mut out): (Option<Accent>, _) = (None, [0; 6]);
        let text = layout.text(&mut held, key, modifiers, &mut out);
        let sign = text.and_then(|text| text.chars().next());
        let sign = sign.or_else(|| layout.finish(&mut held)).unwrap_or(' ');
        // Keys have capitals.
        let mut capital = sign.to_uppercase();
        capital
            .next()
            .filter(|_| capital.next().is_none())
            .unwrap_or(sign)
    })
}

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// The page opens with the choice of the person, or else with the proposal.
    pub(super) fn propose_keys(&mut self) {
        let stored = self.service.as_ref().and_then(settings::Client::keyboard);
        if self.setup.keys.asked || self.asked_by_settings() {
            // The layout in use, also the first one.
            self.setup.keys.lead = self.setup.keys.chosen.or(known(stored)).unwrap_or(0);
            self.setup.keys.from = 0;
            return;
        }
        let proposal = self.proposed_keys().0;
        let earlier = known(stored).filter(|&number| number != 0);
        self.setup.keys.lead = self.setup.keys.chosen.or(earlier).unwrap_or(proposal);
        self.setup.keys.from = 0;
    }
    /// The proposal, and whether it comes from the country of the place.
    pub(super) fn proposed_keys(&self) -> (u8, bool) {
        let zone = self.settings.region.zone;
        let number = proposals(zone, UI.language_tag()).next().unwrap_or(0);
        let country = places::country_code(zone);
        let used = USED[usize::from(number)];
        (number, country.is_some_and(|code| used.contains(&code)))
    }
    /// The layout with the mark on the page.
    fn marked_keys(&self) -> u8 {
        self.setup.keys.chosen.unwrap_or(self.setup.keys.lead)
    }
    /// The person goes on, so the proposal is a choice now.
    pub(super) fn keep_keys(&mut self) {
        if self.setup.keys.asked && self.marked_keys() == self.setup.keys.lead {
            // Nobody chose another one. The stored one may not be known yet, or be on its way.
            return self.open(Page::Auth);
        }
        self.setup.keys.chosen = Some(self.marked_keys());
        if self.setup.keys.asked {
            self.setup.keys.start = self.setup.keys.chosen;
            // This choice is newer than one of Settings that still waits.
            self.setup.keys.saving = None;
            if matches!(self.wanted, Some(Choice::Keys(_))) {
                self.wanted = None;
            }
            self.open(Page::Auth);
            if self.setup.keys.erased {
                self.tell_gap(Gap::Cleared);
            }
        } else {
            self.open(Page::TryKeys);
            self.pressed_at = Some(self.now_ms);
        }
    }
    /// The layout that counts while nothing is chosen on a page from Settings.
    pub(super) fn used_keys(&self) -> u8 {
        let stored = self.service.as_ref().and_then(settings::Client::keyboard);
        self.setup.keys.start.or(known(stored)).unwrap_or(0)
    }
    /// After each settings reply: a choice of Settings that is stored now counts.
    pub(super) fn settle_keys(&mut self) {
        let stored = self.service.as_ref().and_then(settings::Client::keyboard);
        let keys = &mut self.setup.keys;
        if keys.saving.is_none() || keys.saving != stored {
            return;
        }
        let marked = matches!(self.page, Page::Keyboard | Page::TryKeys);
        if !marked || keys.chosen == keys.start {
            keys.chosen = None;
        }
        (keys.start, keys.saving) = (None, None);
    }
    /// The keys are right: back to Settings, and stored.
    pub(super) fn store_keys(&mut self) {
        let keys = self.marked_keys();
        let stored = self.service.as_ref().and_then(settings::Client::keyboard);
        self.return_to_settings();
        // What is on the screen may be about to change, or not be stored.
        let sure = !self.unsaved && !self.service.as_ref().is_some_and(settings::Client::busy);
        if !(sure && stored == Some(keys) && self.used_keys() == keys) {
            self.change_alone(Choice::Keys(keys));
        }
    }
    /// The button on the sign-in page and beside a recovery key. What was typed goes, as on every way from that page.
    pub(super) fn ask_keys(&mut self) {
        if self.setup.stage == setup::Stage::Saving {
            // An earlier choice is stored first.
            self.set_settings_notice(UI.fs_saving());
            return;
        }
        self.setup.keys.erased =
            self.flow.password_len() > 0 || self.recovery_copy.iter().any(|group| group.len > 0);
        self.flow.clear_password();
        self.setup.keys.asked = true;
        self.open(Page::Keyboard);
        self.pressed_at = Some(self.now_ms);
    }
    /// The page to choose a layout is open over a sign-in, and maybe over a locked session.
    pub(crate) const fn asks_keys(&self) -> bool {
        self.setup.keys.asked
    }
    /// Before each change of page: only the button to go on keeps a choice.
    /// A locked session can lie behind it, so only the pages of a sign-in follow.
    pub(super) fn leave_keys(&mut self, page: Page) -> Page {
        if !self.setup.keys.asked || page == Page::Keyboard {
            return page;
        }
        self.setup.keys.asked = false;
        // The buttons to stop the computer can lie under the one that was pressed.
        self.pressed_at = Some(self.now_ms);
        self.setup.keys.chosen = self.setup.keys.start;
        match page {
            Page::RecoveryCopy if self.reset == Reset::Key => page,
            Page::Lock | Page::Users | Page::Unlocking | Page::Installer => page,
            _ => Page::Auth,
        }
    }
    /// What a screen reader adds to the label.
    pub(crate) fn described(&self, control: &Control<'_>) -> Option<&'static str> {
        let short = control.action == ASK_KEYS && control.label == UI.keyboard_change();
        self.leaf(control.action)
            .or(short.then(|| UI.keyboard_row()))
    }
    /// Somebody signed in, so a choice of the sign-in page may be kept.
    pub(super) fn save_keys(&mut self) {
        if self.setup.keys.start.is_some() && self.setup.stage == setup::Stage::Off {
            self.setup.before = (self.settings.region, self.settings.correction);
            self.setup.stage = setup::Stage::Saving;
            self.save_setup();
        }
    }
    pub(super) fn choose_keys(&mut self, action: u8) {
        let number = action - KEYS;
        if number == self.marked_keys() {
            // A second press goes on.
            self.keep_keys();
        } else {
            self.setup.keys.chosen = Some(number);
        }
    }
    /// All layouts: the first of the page, the proposals and then the others by name.
    fn keys_in_order(&self) -> [u8; LAYOUTS.len()] {
        let mut out: [u8; LAYOUTS.len()] = core::array::from_fn(|n| n as u8);
        let zone = self.settings.region.zone;
        let rank = |number: u8| {
            let mut first = proposals(zone, UI.language_tag());
            match first.position(|n| n == number) {
                _ if number == self.setup.keys.lead => 0,
                Some(place) => 1 + place,
                None => usize::MAX,
            }
        };
        let plain = |number: u8| places::plain(name(Keys::numbered(number)));
        out.sort_unstable_by(|&a, &b| {
            let by_name = || plain(a).cmp(plain(b));
            rank(a).cmp(&rank(b)).then_with(by_name)
        });
        out.rotate_left(usize::from(self.setup.keys.from));
        out
    }
    /// What the list shows, with its actions.
    pub(super) fn keys_cells(&self) -> [(&'static str, u8); LAYOUTS.len()] {
        self.keys_in_order()
            .map(|number| (name(Keys::numbered(number)), KEYS + number))
    }
    /// A letter goes to the next name that starts with it.
    pub(super) fn jump_keys(&mut self, letter: char) {
        let order = self.keys_in_order();
        let mut text = [0; 4];
        let asked = places::plain(letter.encode_utf8(&mut text)).next();
        let starts = |number: u8| places::plain(name(Keys::numbered(number))).next() == asked;
        let place = (1..order.len()).find(|&place| starts(order[place]));
        if let Some(place) = place {
            let from = usize::from(self.setup.keys.from) + place;
            self.setup.keys.from = (from % order.len()) as u8;
            self.setup.turned = 0;
            self.focus = 0;
        }
    }
    pub(super) const fn is_keys(&self, action: u8) -> bool {
        matches!(self.page, Page::Keyboard) && action >= KEYS && action <= KEYS_END
    }
    pub(crate) fn chosen_keys(&self, action: u8) -> bool {
        self.is_keys(action) && action - KEYS == self.marked_keys()
    }
    fn cap(&self) -> u32 {
        self.wide(22)
    }
    /// The width of the five keys at the end of a row, with the room before them.
    pub(super) fn caps_width(&self, scale: u32) -> u32 {
        LOOK_AT.len() as u32 * (self.cap() + 4) * scale + 8 * scale
    }
    /// The five signs in keys of their own, from `x` on.
    pub(super) fn draw_caps(
        &self,
        c: &mut Canvas<'_>,
        action: u8,
        (x, b, text_y): (i32, Rect, i32),
        scale: u32,
        (font, ink, line): (Font, u32, u32),
    ) {
        let side = self.cap() * scale;
        let step = side + 4 * scale;
        let y = b.y + (b.height as i32 - side as i32) / 2;
        for (at, sign) in (0..).zip(signs(Keys::numbered(action - KEYS))) {
            let key = Rect::new(x + (at * step) as i32, y, side, side);
            c.stroke_rounded_rect(key, 4 * scale, scale, line);
            let mut text = [0; 4];
            let text = sign.encode_utf8(&mut text);
            let middle = side.saturating_sub(font.measure(text)) / 2;
            c.text(key.x + middle as i32, text_y, text, font, ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::String;

    #[test]
    fn the_country_comes_before_the_language() {
        let first = |zone: &str, language| {
            let named = |n: &u16| nieuw_os_settings_core::zones::name(*n) == Some(zone);
            let zone = settings::Zone::from_number((1..=u16::MAX).find(named).unwrap()).unwrap();
            let mut all = proposals(zone, language).map(|n| Keys::numbered(n).name);
            [all.next().unwrap_or(""), all.next().unwrap_or("")]
        };
        let us = "English (US, international)";
        assert_eq!(first("Europe/Amsterdam", "nl"), [us, us]);
        assert_eq!(
            first("Europe/Brussels", "nl")[0],
            "België, Belgique (AZERTY)"
        );
        assert_eq!(first("Europe/Brussels", "fr")[1], "Français (AZERTY)");
        assert_eq!(first("Europe/Vienna", "de")[0], "Deutsch (QWERTZ)");
        assert_eq!(
            first("Europe/Zurich", "en"),
            ["Français (Suisse)", "Deutsch (Schweiz)"]
        );
        assert_eq!(first("Asia/Tokyo", "en"), ["", ""]);
    }

    #[test]
    fn the_keys_show_what_is_printed_on_them() {
        let on = |number| signs(Keys::numbered(number)).iter().collect::<String>();
        assert_eq!(on(0), "QYZ@;");
        assert_eq!(on(5), "AYW2M");
        assert_eq!(on(8), "QZY\"Ö");
        for layout in &LAYOUTS {
            let all = signs(layout);
            assert!(!all.contains(&' '), "{}", layout.name);
        }
    }

    #[test]
    fn every_layout_is_in_the_list_once_and_a_letter_finds_it() {
        let mut shell = Shell::new(true);
        shell.open(Page::Keyboard);
        let mut all = shell.keys_in_order();
        assert_eq!(all[0], 0);
        all.sort_unstable();
        assert!((0..).zip(all).all(|(n, number)| n == number));
        let first = |shell: &Shell| Keys::numbered(shell.keys_in_order()[0]).name;
        for name in ["Čeština (QWERTY)", "Čeština (QWERTZ)", "Čeština (QWERTY)"] {
            shell.jump_keys('c');
            assert_eq!(first(&shell), name);
        }
        shell.jump_keys('#');
        assert_eq!(first(&shell), "Čeština (QWERTY)");
        // Looking is not choosing.
        assert_eq!(shell.marked_keys(), 0);
    }

    #[test]
    fn the_field_types_with_the_choice_and_forgets_it() {
        let mut shell = Shell::new(true);
        shell.open(Page::Keyboard);
        shell.choose_keys(KEYS + 29);
        shell.choose_keys(KEYS + 29);
        assert_eq!(shell.page(), Page::TryKeys);
        for action in [KeyAction::Press, KeyAction::Release] {
            let modifiers = Default::default();
            let key = PhysicalKey::A;
            let event = KeyboardEvent {
                key,
                action,
                modifiers,
            };
            shell.key(event, 1280, 720, 1);
        }
        assert_eq!(shell.setup_typed(), "α");
        shell.open(Page::ProfileName);
        assert_eq!(shell.setup_typed(), "");
        assert_eq!(shell.key_layout(false).name, "Ελληνικά");
        // Who stops keeps nothing.
        shell.open(Page::Users);
        assert_eq!(shell.key_layout(false).name, "English (US)");
    }

    /// Every chord of the desktop is at the letter, and not at the place of that letter on
    /// US English.
    #[test]
    fn the_chords_of_the_desktop_follow_the_letter() {
        use crate::scene::{trusted_shell_key, Scene};
        use PhysicalKey::*;
        let mut moved = 0;
        for (number, layout) in (0..).zip(&LAYOUTS).filter(|(_, layout)| layout.latin) {
            for (chord, letter) in [(L, "l"), (A, "a"), (D, "d"), (E, "e"), (I, "i"), (S, "s")] {
                let types = |key: &PhysicalKey| {
                    layout.text(&mut None, *key, Default::default(), &mut [0; 6]) == Some(letter)
                };
                let letters = [
                    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
                ];
                let place = letters.into_iter().find(types).unwrap();
                moved += usize::from(place != chord);
                for key in [place, chord] {
                    let mut scene = Scene::new(1280, 720, 1, [17, 29]).unwrap();
                    scene.shell.open(Page::Desktop);
                    scene.shell.setup.keys.chosen = Some(number);
                    let modifiers = ui_core::KeyboardModifiers {
                        left_super: true,
                        ..Default::default()
                    };
                    let keys =
                        scene.preview_keys(Some(nieuw_os_input_core::Event::Key(KeyboardEvent {
                            key,
                            action: KeyAction::Press,
                            modifiers,
                        })));
                    scene.shell.strike(keys.struck.unwrap());
                    let Some(nieuw_os_input_core::Event::Key(event)) = keys.event else {
                        panic!();
                    };
                    let hit = key == place;
                    assert_eq!(trusted_shell_key(event) && event.key == chord, hit);
                    scene.shell.key(event, 1280, 720, 1);
                    let page = scene.shell.page();
                    match chord {
                        L => assert_eq!(page == Page::Lock, hit, "{}", layout.name),
                        A => assert_eq!(page == Page::Launcher, hit, "{}", layout.name),
                        _ => {}
                    }
                }
            }
        }
        // The A of AZERTY.
        assert_ne!(moved, 0);
    }
    /// A chord stays the key that it was; a field types the sign at its place.
    #[test]
    fn a_named_key_still_types_the_sign_at_its_place() {
        let mut shell = Shell::new(true);
        shell.open(Page::Keyboard);
        shell.choose_keys(KEYS + 5);
        shell.choose_keys(KEYS + 5);
        for place in [PhysicalKey::Q, PhysicalKey::M, PhysicalKey::Semicolon] {
            let mut event = KeyboardEvent {
                key: place,
                action: KeyAction::Press,
                modifiers: Default::default(),
            };
            let struck = shell.name_key(&mut event);
            shell.strike(struck);
            shell.key(event, 1280, 720, 1);
        }
        assert_eq!(shell.setup_typed(), "a,m");
    }
    /// Only apps that request text let the shell consume Backspace for a pending accent.
    #[test]
    fn an_app_that_gets_no_text_gets_every_key() {
        use crate::{
            input::Queue,
            scene::{Damage, Scene},
        };
        use nieuw_os_input_core::wire::{Operation, Request};
        let accent = KeyboardEvent {
            key: PhysicalKey::LeftBracket,
            action: KeyAction::Press,
            modifiers: Default::default(),
        };
        let cover = |scene: &mut Scene, queues: &mut [Queue]| {
            scene
                .revoke_new_cover(
                    &mut Damage::new(1280, 720).unwrap(),
                    [&mut None, &mut None],
                    queues,
                    &mut crate::clipboard::Broker::new(),
                )
                .unwrap();
        };
        for (operation, keys) in [(Operation::PeekLookFocus, 2), (Operation::PeekText, 1)] {
            let mut scene = Scene::new(1280, 720, 1, [17, 29]).unwrap();
            scene.shell.open(Page::Desktop);
            scene.shell.setup.keys.chosen = Some(5);
            let mut queues = [17, 29].map(|pid| Queue::new(pid, 1, 7).unwrap());
            cover(&mut scene, &mut queues);
            let peek = Request {
                operation,
                id: 1,
                epoch: 7,
                arg0: 0,
                arg1: 0,
            };
            queues[scene.focused]
                .handle([17, 29][scene.focused], &peek.encode())
                .unwrap();
            for key in [PhysicalKey::LeftBracket, PhysicalKey::Backspace] {
                scene
                    .type_key(KeyboardEvent { key, ..accent }, &mut queues)
                    .unwrap();
            }
            assert_eq!(queues[scene.focused].waiting().count(), keys);
            // A lock by the kernel sends no input through the desktop.
            scene.type_key(accent, &mut queues).unwrap();
            let waits = operation == Operation::PeekText;
            assert_eq!(scene.shell.typing.holds_accent(), waits);
            let button = ui_core::MouseButtons::checked(1).unwrap();
            let click = ui_core::MouseEvent {
                dx: 0,
                dy: 0,
                buttons: button,
                changed: button,
                x_overflow: false,
                y_overflow: false,
            };
            for end in [
                nieuw_os_input_core::Event::Mouse {
                    input: click,
                    x: 5,
                    y: 300,
                },
                nieuw_os_input_core::Event::Cancel(nieuw_os_input_core::CancelReason::SourceLost),
            ] {
                scene
                    .accept_acknowledged_input(
                        1,
                        Some(end),
                        &mut Damage::new(1280, 720).unwrap(),
                        [&mut None, &mut None],
                        &mut queues,
                        &mut crate::clipboard::Broker::new(),
                    )
                    .unwrap();
                assert!(!scene.shell.typing.holds_accent(), "{end:?}");
                scene.type_key(accent, &mut queues).unwrap();
                assert_eq!(scene.shell.typing.holds_accent(), waits);
            }
            scene.shell.lock();
            cover(&mut scene, &mut queues);
            assert!(!scene.shell.typing.holds_accent());
        }
    }
}
