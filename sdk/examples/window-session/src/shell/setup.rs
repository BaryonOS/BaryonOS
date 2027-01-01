//! First use: the language, the place of the clock and its time. The choices are shown at
//! once, stay in memory until the account is stored, and are saved after it.
use super::keys::Keyboards;
use super::*;
use crate::places::{self, Hit, Names};
use core::cell::Cell;
use settings::{Correction, Language, Region, Zone};

/// Answers below the field. A language suggests at most three places.
const ANSWERS: usize = 4;
/// Bytes for the texts of all answers; an answer without room is not shown.
const LABELS: usize = 256;
/// How often the settings service may leave a change without an answer. There are three
/// changes, and each may lose its answer once.
pub(super) const TRIES: u8 = 4;
/// Languages in the row of the last page: those of the country and the present one.
const TONGUES: usize = 5;
/// The actions of these pages: what is chosen, and three controls of their own.
pub(super) const CHOICE: u8 = 160;
const CHOICE_END: u8 = 188;
const LANGUAGE: u8 = CHOICE + 2;
const MORE: u8 = 189;
const LATER: u8 = 190;
/// On the keyboard page.
pub(super) const EXPLAIN: u8 = LATER;
pub(super) const FIELD: u8 = 191;
/// The name of each of `settings::LANGUAGES` in that language.
#[rustfmt::skip]
const NAMES: [&str; 24] = [
    "Български", "Čeština", "Dansk", "Deutsch", "Ελληνικά", "English", "Español", "Eesti",
    "Suomi", "Français", "Gaeilge", "Hrvatski", "Magyar", "Italiano", "Lietuvių", "Latviešu",
    "Malti", "Nederlands", "Polski", "Português", "Română", "Slovenčina", "Slovenščina", "Svenska",
];

/// "1/n 2/n …" for each number of pages that a list can have.
#[rustfmt::skip]
const LEAVES: [&str; 16] = [
    "1/1",
    "1/2 2/2",
    "1/3 2/3 3/3",
    "1/4 2/4 3/4 4/4",
    "1/5 2/5 3/5 4/5 5/5",
    "1/6 2/6 3/6 4/6 5/6 6/6",
    "1/7 2/7 3/7 4/7 5/7 6/7 7/7",
    "1/8 2/8 3/8 4/8 5/8 6/8 7/8 8/8",
    "1/9 2/9 3/9 4/9 5/9 6/9 7/9 8/9 9/9",
    "1/10 2/10 3/10 4/10 5/10 6/10 7/10 8/10 9/10 10/10",
    "1/11 2/11 3/11 4/11 5/11 6/11 7/11 8/11 9/11 10/11 11/11",
    "1/12 2/12 3/12 4/12 5/12 6/12 7/12 8/12 9/12 10/12 11/12 12/12",
    "1/13 2/13 3/13 4/13 5/13 6/13 7/13 8/13 9/13 10/13 11/13 12/13 13/13",
    "1/14 2/14 3/14 4/14 5/14 6/14 7/14 8/14 9/14 10/14 11/14 12/14 13/14 14/14",
    "1/15 2/15 3/15 4/15 5/15 6/15 7/15 8/15 9/15 10/15 11/15 12/15 13/15 14/15 15/15",
    "1/16 2/16 3/16 4/16 5/16 6/16 7/16 8/16 9/16 10/16 11/16 12/16 13/16 14/16 15/16 16/16",
];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Stage {
    Off,
    /// What is shown is not stored, and goes when the person stops.
    Choosing,
    /// The account may be stored: the list of accounts decides.
    Unknown,
    /// The account is stored and these choices follow it.
    Saving,
    /// Settings asks for the place or the time: one choice, stored at once.
    Settings,
}
#[derive(Clone, Copy)]
enum Answer {
    Place(Zone),
    Time(Correction),
}
pub(super) struct Setup {
    pub(super) stage: Stage,
    /// What was shown before the first page.
    pub(super) before: (Region, Correction),
    /// The language of the firmware, for a person who has not chosen one.
    firmware: Language,
    /// The proposed language comes first, and stays there when another one is chosen.
    lead: Language,
    /// The person went on with the language that was shown.
    agreed: bool,
    /// How often the person asked for more languages.
    pub(super) turned: usize,
    /// Which page of the list is shown and how many there are, from the last layout.
    leaf: Cell<(u8, u8)>,
    /// The explanation of the keyboard page is asked where it has no room of its own.
    pub(super) explains: bool,
    /// How often saving failed.
    pub(super) failed: u8,
    pub(super) keys: Keyboards,
    typed: TextBuf<40>,
    answers: [Option<Answer>; ANSWERS],
    /// The texts of the answers; on the check the time and the place.
    /// Each ends a line. One buffer, because the shell lives on the stack.
    labels: TextBuf<LABELS>,
}
impl Setup {
    pub(super) fn proposal(&self) -> &str {
        self.labels.as_str()
    }
    pub(super) const fn new() -> Self {
        Self {
            stage: Stage::Off,
            before: (Region::DEFAULT, Correction::NONE),
            firmware: Language::NONE,
            lead: Language::NONE,
            agreed: false,
            turned: 0,
            leaf: Cell::new((0, 0)),
            explains: false,
            failed: 0,
            keys: Keyboards::NONE,
            typed: TextBuf::new(),
            answers: [None; ANSWERS],
            labels: TextBuf::new(),
        }
    }
}
/// The pages that a row in Settings opens too.
const fn in_settings(page: Page) -> bool {
    matches!(
        page,
        Page::Place | Page::Time | Page::Keyboard | Page::TryKeys
    )
}
/// The pages of this file.
pub(super) const fn choice_page(page: Page) -> bool {
    matches!(
        page,
        Page::Language | Page::Place | Page::Check | Page::Time | Page::Keyboard | Page::TryKeys
    )
}
fn name(language: Language) -> &'static str {
    NAMES
        .get(usize::from(language.number()).wrapping_sub(1))
        .unwrap_or(&"")
}
fn shown_language() -> Language {
    Language::from_code(UI.language_tag()).unwrap_or_default()
}
/// The languages of this image.
fn offered() -> impl Iterator<Item = Language> {
    (1..=NAMES.len() as u8)
        .filter_map(Language::from_number)
        .filter(|language| labels::languages().any(|tag| Some(tag) == language.code()))
}
fn name_place(out: &mut TextBuf<LABELS>, names: &Names, hit: Hit) {
    let place = names.place(hit.zone).unwrap_or("");
    let country = names.country(hit.zone);
    let (open, close) = match hit.town {
        Some(town) => {
            for letter in town.chars().map(places::drawn).chain([' ']) {
                let _ = out.write_char(letter);
            }
            ("(", ")")
        }
        None => ("", ""),
    };
    let _ = match country {
        Some(country) => writeln!(out, "{open}{place}, {country}{close}"),
        None => writeln!(out, "{open}{place}{close}"),
    };
}
/// Minutes since midnight: 14:30, 14.30, 1430 or 9:05. `None` while it is not a time.
fn minutes(text: &str) -> Option<i64> {
    let text = text.trim();
    let mark = |c: char| !c.is_ascii_digit();
    let (hour, minute) = match text.split_once(mark) {
        Some(parts) => parts,
        None => text.split_at_checked(text.len().checked_sub(2)?)?,
    };
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || minute.contains(mark) {
        return None;
    }
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

impl<B: AuthBroker, E: ProfileEnrolment> Shell<B, E> {
    /// First use starts in this language when nobody has chosen one and the image has it.
    pub fn propose_language(&mut self, firmware: Option<Language>) {
        let known = firmware.filter(|firmware| offered().any(|language| language == *firmware));
        self.setup.firmware = known.unwrap_or_default();
    }
    /// Whether Settings opened this page.
    pub(crate) fn asked_by_settings(&self) -> bool {
        self.setup.stage == Stage::Settings && in_settings(self.page)
    }
    /// Whether `page` belongs to first use now.
    pub(super) fn first_use(&self, page: Page) -> bool {
        onboarding(page) && !(self.setup.stage == Stage::Settings && in_settings(page))
    }
    /// The place, the time or the keyboard layout from its row in Settings.
    pub(super) fn ask_from_settings(&mut self, page: Page) {
        if self.setup.stage != Stage::Off {
            // The choices of first use are stored first.
            self.set_settings_notice(UI.fs_saving());
            return;
        }
        // The time can only be compared in a place.
        let page = if page == Page::Time && self.settings.region.zone == Zone::None {
            Page::Place
        } else {
            page
        };
        if page == Page::Time && !self.clock_valid {
            self.set_settings_notice(UI.clock_unset());
        } else {
            self.setup.stage = Stage::Settings;
            self.open(page);
            self.pressed_at = Some(self.now_ms);
        }
    }
    /// Back to the row that opened this page.
    pub(super) fn return_to_settings(&mut self) {
        let target = match self.page {
            Page::Time => settings::Target::SetClock,
            Page::Keyboard | Page::TryKeys => settings::Target::Keyboard,
            _ => settings::Target::TimeZone,
        };
        self.open(Page::Settings);
        self.settings.select(settings::TIME_LANGUAGE);
        self.focus = (self.settings)
            .control_focus(target, self.settings_view())
            .unwrap_or_else(|| settings::category_focus(settings::TIME_LANGUAGE));
        self.pressed_at = Some(self.now_ms);
    }
    /// Part of every change of page.
    pub(super) fn enter_setup(&mut self) {
        if self.setup.stage == Stage::Settings && !self.asked_by_settings() {
            self.setup.stage = Stage::Off;
            // Only a stored choice stays.
            self.setup.keys.chosen = self.setup.keys.start;
        }
        let choosing = self.first_use(self.page) && self.reset == Reset::Off && !self.asks_keys();
        if choosing && self.setup.stage == Stage::Off {
            self.setup.stage = Stage::Choosing;
            self.setup.agreed = false;
            self.show_stored(self.settings.region, self.settings.correction);
        } else if !choosing && self.setup.stage == Stage::Choosing {
            self.end_setup();
        }
        if choosing && self.setup.stage == Stage::Unknown {
            // Another first use after an account that was not certain.
            self.setup.stage = Stage::Choosing;
        }
        self.setup.typed.clear();
        self.setup.explains = false;
        if self.page == Page::Check && self.clock_valid && !self.can_correct() {
            self.focus = 1;
        }
        if self.page == Page::Language {
            self.setup.lead = shown_language();
            self.setup.turned = 0;
        }
        if self.page == Page::Keyboard {
            self.propose_keys();
            self.setup.turned = 0;
        }
        self.answer_setup();
    }
    /// What is stored, with the language of the firmware when none is.
    fn proposed(&self, mut region: Region) -> Region {
        if region.language == Language::NONE {
            region.language = self.setup.firmware;
        }
        region
    }
    /// What first use shows before the person chooses anything.
    fn show_stored(&mut self, region: Region, correction: Correction) {
        self.setup.before = (region, correction);
        self.settings.correction = correction;
        let proposed = self.proposed(region);
        if proposed != self.settings.region {
            self.show_region(proposed);
        }
    }
    /// Back to what is stored.
    fn end_setup(&mut self) {
        self.setup.stage = Stage::Off;
        self.setup.failed = 0;
        let layout = self.key_layout(true);
        // A choice of the sign-in page counts for the whole start, saved or not.
        self.setup.keys.chosen = self.setup.keys.start;
        let (region, correction) = self.setup.before;
        self.settings.correction = correction;
        self.show_region(region);
        self.layout_changed_from(layout);
    }
    /// What the settings service confirmed. The choices of a person who has not finished
    /// stay on the screen.
    pub(super) fn stored_region(&mut self, region: Region, correction: Correction) {
        // A choice of the sign-in page has only a layout of its own.
        let keys_only = self.setup.keys.start.is_some();
        if keys_only || matches!(self.setup.stage, Stage::Off | Stage::Settings) {
            self.settings.correction = correction;
            self.show_region(region);
            if self.setup.stage == Stage::Settings {
                // The answers in the present language, with the letters of this page.
                self.answer_setup();
            }
        } else if self.setup.stage == Stage::Choosing
            && !self.setup.agreed
            && matches!(self.page, Page::Welcome | Page::Language)
            && self.settings.region == self.proposed(self.setup.before.0)
            && self.settings.correction == self.setup.before.1
        {
            // A proposal is not a choice, so what was stored before comes first.
            self.show_stored(region, correction);
            self.enter_setup();
        }
        if !matches!(self.setup.stage, Stage::Off | Stage::Settings) {
            // No page of the first start asks about the names, so the stored choice counts.
            self.settings.region.hide_documents = region.hide_documents;
            self.setup.before = (region, correction);
        }
    }
    /// The account is stored: save what the person chose with it, one change at a time.
    pub(super) fn save_setup(&mut self) {
        if self.setup.stage != Stage::Saving {
            return;
        }
        let region = self.settings.region;
        let first_use = self.setup.keys.start.is_none();
        let Some(client) = self.service.as_mut() else {
            self.setup.stage = Stage::Off;
            return;
        };
        if client.busy() || !client.has_record() && client.reads_again() {
            return;
        }
        if !client.has_record() {
            // Nothing can be saved, and a later answer must not save it unseen.
            self.lose_setup();
        } else if first_use && client.region() != region {
            self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                self.settings.input,
                self.settings.timers,
                region,
                "",
            );
        } else if first_use && client.correction() != self.settings.correction {
            self.service_out = client.correct(self.service_now, self.settings.correction);
        } else if let Some(keys) = self
            .setup
            .keys
            .chosen
            .filter(|&k| client.keyboard() != Some(k))
        {
            self.service_out = client.choose_keyboard(self.service_now, keys);
        } else {
            self.setup.stage = Stage::Off;
            self.setup.failed = 0;
            self.setup.keys.chosen = None;
            self.setup.keys.start = None;
        }
    }
    /// The save of the account had no answer. The choices wait for the list of accounts.
    pub(super) fn doubt_setup(&mut self) {
        if self.setup.stage == Stage::Choosing {
            self.setup.stage = Stage::Unknown;
        }
    }
    /// Whether the account exists after all.
    pub(super) fn settle_setup(&mut self, stored: bool) {
        if self.setup.stage != Stage::Unknown {
        } else if stored {
            self.setup.stage = Stage::Saving;
            self.save_setup();
        } else {
            self.end_setup();
        }
    }
    /// A change without an answer can still be stored: what is read next decides.
    pub(super) fn retry_setup(&mut self) {
        if self.setup.stage != Stage::Saving {
            return;
        }
        self.setup.failed += 1;
        if self.setup.failed >= TRIES {
            self.lose_setup();
        }
    }
    /// The choices could not be saved: show what is stored and say so.
    pub(super) fn lose_setup(&mut self) {
        if self.setup.stage == Stage::Saving {
            self.end_setup();
            self.declined = true;
            self.unsaved = true;
            self.set_settings_notice(UI.settings_not_saved());
        }
    }

    /// The texts of the page, after a key, a choice or another minute.
    pub(super) fn answer_setup(&mut self) {
        match self.page {
            Page::Place => self.find_places(),
            Page::Time => self.find_times(),
            Page::Check => {
                let clock = self.clock;
                let end = if self.clock_utc { 9 } else { 5 };
                let labels = &mut self.setup.labels;
                labels.set(core::str::from_utf8(&clock[..end]).unwrap_or("--:--"));
                if !self.lock_date.as_str().is_empty() {
                    let _ = write!(labels, ", {}", self.lock_date.as_str());
                }
                let _ = labels.write_char('\n');
                let zone = self.settings.region.zone;
                if zone == Zone::None {
                    let _ = labels.write_str(UI.place_none());
                } else {
                    name_place(labels, &Names::open(), Hit { zone, town: None });
                }
            }
            // The page before it can have had other letters.
            Page::Settings => self.name_rows(),
            Page::Keyboard | Page::TryKeys => self.tell_keys(),
            _ => {}
        }
    }
    /// The line of a keyboard page: what is proposed, and for which country or language, or
    /// what a choice does.
    fn tell_keys(&mut self) {
        let from_settings = self.asked_by_settings();
        if self.page == Page::TryKeys {
            let line = if !self.key_layout(false).latin {
                UI.keyboard_no_latin()
            } else if from_settings && self.setup.keys.chosen != Some(self.used_keys()) {
                UI.keyboard_same_password()
            } else {
                ""
            };
            return self.setup.labels.set(line);
        }
        if from_settings {
            return self.setup.labels.set(UI.keyboard_all());
        }
        if self.asks_keys() {
            let kept = self.reset == Reset::Off;
            return self.setup.labels.set(if kept {
                UI.keyboard_start_only()
            } else {
                UI.keyboard_here_only()
            });
        }
        let (number, country) = self.proposed_keys();
        let labels = &mut self.setup.labels;
        labels.clear();
        let layout = keys::name(ui_core::Layout::numbered(number));
        let _ = write!(labels, "{}: {layout}", UI.keyboard_proposed());
        let zone = self.settings.region.zone;
        let names = Names::open();
        let place = names.country(zone).or_else(|| names.place(zone));
        let _ = match place.filter(|_| country) {
            Some(place) => write!(labels, " ({place})"),
            None => write!(labels, " ({})", name(shown_language())),
        };
    }
    /// "2/6" on the button that turns the list.
    pub(crate) fn leaf(&self, action: u8) -> Option<&'static str> {
        let (at, of) = self.setup.leaf.get();
        let row = LEAVES.get(usize::from(of).checked_sub(1)?)?;
        (action == MORE && matches!(self.page, Page::Language | Page::Keyboard))
            .then(|| row.split(' ').nth(usize::from(at)))?
    }
    fn find_places(&mut self) {
        let setup = &mut self.setup;
        let names = Names::open();
        let asked = !setup.typed.as_str().trim().is_empty();
        let mut found = names.find(setup.typed.as_str());
        let mut usual = places::suggestions(UI.language_tag());
        setup.labels.clear();
        for answer in &mut setup.answers {
            let hit = if asked {
                found.next()
            } else {
                usual.next().map(|zone| Hit { zone, town: None })
            };
            *answer = hit.and_then(|hit| {
                name_place(&mut setup.labels, &names, hit);
                // A longer character than fits is left out.
                let whole = setup.labels.as_bytes().len() + 4 <= LABELS;
                whole.then_some(Answer::Place(hit.zone))
            });
        }
        if asked && setup.answers[0].is_none() {
            self.notice.set(UI.place_unknown());
        }
    }
    /// The times that the person can mean: today, and also yesterday or tomorrow for a
    /// clock that is up to fourteen hours off.
    fn find_times(&mut self) {
        self.setup.answers = [None; ANSWERS];
        self.setup.labels.clear();
        let typed = self.setup.typed.as_str();
        let (Some(clock), Some(minutes)) = (self.unix, minutes(typed)) else {
            if typed.bytes().filter(u8::is_ascii_digit).count() > 3 {
                self.notice.set(UI.time_unknown());
            }
            return;
        };
        let zone = self.settings.region.zone;
        let local = clock + zone.offset(clock);
        let today = local - local.rem_euclid(86_400) + minutes * 60;
        let mut found = [0, -1, 1].map(|day| {
            let right = today + day * 86_400;
            let near = Correction::between(local, right)?;
            // Summer time can begin or end between the two.
            Correction::between(clock + zone.offset(clock + near.seconds()), right)
        });
        // The smallest correction is the most likely one.
        found.sort_unstable_by_key(|c| c.map_or(u8::MAX, |c| c.quarters().unsigned_abs()));
        for (at, correction) in found.into_iter().flatten().enumerate() {
            let right = clock + correction.seconds();
            let time = right + zone.offset(right);
            let label = &mut self.setup.labels;
            let _ = write!(label, "{:02}:{:02}, ", time / 3600 % 24, time / 60 % 60);
            write_long_date(label, time);
            let _ = label.write_char('\n');
            self.setup.answers[at] = Some(Answer::Time(correction));
        }
    }
    /// The languages of the last page: of the chosen country, and the present one.
    fn tongues(&self) -> [Option<Language>; TONGUES] {
        let now = shown_language();
        let zone = self.settings.region.zone;
        let near = offered().filter(|l| l.code().is_some_and(|tag| places::spoken(zone, tag)));
        let mut out = [None; TONGUES];
        let list = near.take(TONGUES - 1);
        let mut here = false;
        let mut at = 0;
        for language in list {
            here |= language == now;
            out[at] = Some(language);
            at += 1;
        }
        if !here {
            out[at] = Some(now);
        }
        out
    }
    /// Whether this control stands for the present language.
    pub(crate) fn chosen_language(&self, action: u8) -> bool {
        matches!(self.page, Page::Language | Page::Check)
            && action == LANGUAGE + shown_language().number()
    }
    /// The time can be set right when the computer has one, and a place to compare it with.
    pub(super) fn can_correct(&self) -> bool {
        self.clock_valid && self.settings.region.zone != Zone::None
    }
    pub(super) fn setup_typed(&self) -> &str {
        self.setup.typed.as_str()
    }
    pub(super) fn type_setup(&mut self, backspace: bool, byte: Option<u8>) {
        self.setup.typed.edit(backspace, byte);
    }
    /// The field to try the keys holds the last signs, and nothing of it is kept.
    pub(super) fn try_text(&mut self, text: &str) {
        if self.setup.typed.room() < text.len() {
            self.setup.typed.clear();
        }
        let _ = self.setup.typed.write_str(text);
    }
    /// Enter in the field goes to the first answer and does not choose it.
    pub(super) fn focus_answers(&mut self) {
        if self.setup.answers[0].is_some() {
            self.keyboard = None;
            // The button for the board stands between them.
            self.focus = 2;
        } else if self.page == Page::Time {
            self.notice.set(UI.time_unknown());
        }
    }
    pub(super) fn choose_setup(&mut self, action: u8) {
        let mut region = self.settings.region;
        match (self.page, action) {
            (Page::Keyboard, EXPLAIN) => {
                self.setup.explains ^= true;
                // The same button while the text is shown, then the first layout.
                self.focus = 0;
            }
            (Page::Language | Page::Keyboard, MORE) => {
                self.setup.turned += 1;
                self.focus = 0;
            }
            (Page::Place, LATER) => {
                region.zone = Zone::None;
                if self.asked_by_settings() {
                    return self.store_choice(region, self.settings.correction);
                }
                // The time in no place is UTC, and cannot be put right.
                self.settings.correction = Correction::NONE;
                self.show_region(region);
                self.open(Page::Check);
            }
            (Page::Place | Page::Time, CHOICE..=CHOICE_END) => {
                let at = usize::from(action - CHOICE);
                let mut correction = self.settings.correction;
                match self.setup.answers.get(at).copied().flatten() {
                    Some(Answer::Place(zone)) => region.zone = zone,
                    Some(Answer::Time(right)) => correction = right,
                    None => return,
                }
                if self.asked_by_settings() {
                    return self.store_choice(region, correction);
                }
                self.settings.correction = correction;
                self.show_region(region);
                self.open(Page::Check);
            }
            (Page::Check, CHOICE) if self.can_correct() => self.open(Page::Time),
            (Page::Check, action) if action == CHOICE + 1 => self.open(Page::Place),
            (Page::Language | Page::Check, LANGUAGE..=CHOICE_END) => {
                let Some(language) = Language::from_number(action - LANGUAGE) else {
                    return;
                };
                if language == shown_language() {
                    // A second press goes on: to the next page, or to every language.
                    if self.page == Page::Check {
                        self.open(Page::Language);
                    } else {
                        self.next();
                    }
                    return;
                }
                region.language = language;
                self.show_region(region);
                self.answer_setup();
            }
            _ => {}
        }
    }
    /// The choice of a page that Settings opened: back there, and stored.
    fn store_choice(&mut self, region: Region, correction: Correction) {
        let place = self.page == Page::Place;
        self.return_to_settings();
        // What is on the screen may be about to change, or not be stored.
        let sure = !self.unsaved && !self.service.as_ref().is_some_and(settings::Client::busy);
        if place && !(sure && region == self.settings.region) {
            self.change_setting(
                None,
                self.settings.theme(),
                self.motion(),
                self.pointer,
                self.settings.input,
                self.settings.timers,
                region,
                "",
            );
        }
        if !place && !(sure && correction == self.settings.correction) {
            self.change_alone(Choice::Correct(correction));
        }
    }
    /// The present language counts as chosen once the person goes on.
    pub(super) fn after_language(&mut self) {
        self.settings.region.language = shown_language();
        self.setup.agreed = true;
        self.open(if self.settings.region.zone == Zone::None {
            Page::Place
        } else {
            Page::Check
        });
    }

    /// Room for the longest of `languages`, with the mark of the present one.
    fn language_width(&self, languages: impl Iterator<Item = Language>, scale: u32) -> u32 {
        let body = self.font(Size::Body, Weight::Regular, scale);
        let widest = languages.map(|l| body.measure(name(l))).max().unwrap_or(0);
        widest + (24 + self.wide(16)) * scale
    }
    pub(super) fn setup_controls(
        &self,
        p: Rect,
        scale: u32,
    ) -> [Option<Control<'_>>; settings::MAX_CONTROLS] {
        let s = scale as i32;
        let high = self.row(scale) * scale;
        let (gap, step) = (8 * s, high as i32 + 4 * s);
        let down = self.text_rows(p.width, scale).2;
        let top = if self.compact_setup(p, scale, down) {
            80
        } else if self.detail().is_empty() {
            84 + down
        } else {
            112 + down
        };
        let first = p.y + (top * scale) as i32;
        let notice = self.notice_bounds(p, scale).y;
        let row = |y| Rect::new(p.x + 28 * s, y, p.width - 56 * scale, high);
        let control = |bounds, label, icon, action| {
            Some(Control {
                bounds,
                label,
                icon,
                action,
            })
        };
        let board = self.keyboard.is_some();
        let keys = self.keys_cells();
        // Two rows of buttons when there is room, otherwise one.
        let one = notice - high as i32 - gap;
        let two = one - high as i32 - gap;
        let below = if self.page == Page::Time || self.asks_keys() || first + 5 * step > two {
            one
        } else {
            two
        };
        let end = if board { notice } else { below };
        let mut out = [None; settings::MAX_CONTROLS];
        let mut n = 0;
        let mut add = |entry| {
            out[n] = entry;
            n += 1;
        };
        match self.page {
            Page::TryKeys => {
                add(control(
                    row(first),
                    UI.keyboard_try_kept(),
                    Icon::Key,
                    FIELD,
                ));
            }
            Page::Language | Page::Keyboard => {
                let listed = self.page == Page::Keyboard;
                let cell = if listed {
                    let body = self.font(Size::Body, Weight::Regular, scale);
                    let widest = keys.iter().map(|(name, _)| body.measure(name)).max();
                    widest.unwrap_or(0) + self.caps_width(scale) + (24 + self.wide(16)) * scale
                } else {
                    let body = self.font(Size::Body, Weight::Regular, scale);
                    let more = body.measure(UI.more_languages()) + body.measure("16/16");
                    self.language_width(offered(), scale).max(more + 24 * scale)
                } + 8 * scale;
                let room = row(0).width + 8 * scale;
                let columns = (room / cell).max(1);
                let rows = ((end - first) / step).max(1) as u32;
                let count = if listed {
                    keys.len()
                } else {
                    offered().count()
                };
                let fit = ((columns * rows) as usize).min(settings::MAX_CONTROLS - 3);
                let turns = count > fit;
                let each = if turns { (fit - 1).max(1) } else { fit };
                let leaves = if turns { count.div_ceil(each) } else { 1 };
                let leaf = self.setup.turned % leaves;
                self.setup.leaf.set((leaf as u8, leaves as u8));
                let skip = leaf * each;
                let lead = Some(self.setup.lead);
                let list = offered().filter(|l| Some(*l) == lead);
                let list = list.chain(offered().filter(|l| Some(*l) != lead));
                let list = list.map(|l| (name(l), LANGUAGE + l.number()));
                let list = list.filter(|_| !listed);
                let list = list.chain(keys.into_iter().filter(|_| listed));
                let hidden = listed && self.setup.explains;
                let cells = list.skip(skip).take(if hidden { 0 } else { each });
                let more = (turns && !hidden).then_some((UI.more_languages(), MORE));
                for (at, (label, action)) in cells.chain(more).enumerate() {
                    let at = at as u32;
                    let wide = room / columns;
                    let mut bounds = row(first + (at / columns) as i32 * step);
                    bounds.x += (at % columns * wide) as i32;
                    bounds.width = wide - 8 * scale;
                    add(control(bounds, label, Icon::Check, action));
                }
            }
            Page::Place | Page::Time => {
                let mut field = row(first);
                let label = if self.page == Page::Place {
                    UI.place_search()
                } else {
                    UI.time_type()
                };
                if !board {
                    let key = (self.wide(20).max(28) + 24) * scale;
                    field.width -= key + 8 * scale;
                    let right = field.x + (field.width + 8 * scale) as i32;
                    let key = Rect::new(right, first, key, high);
                    add(control(field, label, Icon::Search, FIELD));
                    add(control(key, UI.on_screen_keyboard(), Icon::Key, 34));
                } else {
                    add(control(field, label, Icon::Search, FIELD));
                }
                let answers = self
                    .setup
                    .answers
                    .iter()
                    .zip(self.setup.labels.as_str().lines());
                for (at, (_, label)) in answers.take_while(|(a, _)| a.is_some()).enumerate() {
                    let y = first + high as i32 + gap + at as i32 * step;
                    if y + high as i32 > end {
                        break;
                    }
                    let action = CHOICE + at as u8;
                    add(control(row(y), label, Icon::Check, action));
                }
            }
            _ => {
                let mut labels = self.setup.labels.as_str().lines();
                let mut label = || labels.next().unwrap_or("");
                let (time, place) = (label(), label());
                // Without a clock its row says nothing, and the text above needs the room.
                let mut first = first;
                if self.clock_valid {
                    add(control(row(first), time, Icon::Check, CHOICE));
                    first += step;
                }
                add(control(row(first), place, Icon::Check, CHOICE + 1));
                let tongues = self.tongues();
                let list = tongues.iter().flatten().copied();
                let count = list.clone().count() as u32;
                let room = row(0).width + 8 * scale;
                let fits = self.language_width(list.clone(), scale) + 8 * scale <= room / count;
                // Without room for the others every language is one press further.
                let list = list.filter(|l| fits || *l == shown_language());
                let wide = if fits { room / count } else { room };
                for (at, language) in list.enumerate() {
                    let mut bounds = row(first + step);
                    bounds.x += (at as u32 * wide) as i32;
                    bounds.width = wide - 8 * scale;
                    let action = LANGUAGE + language.number();
                    add(control(bounds, name(language), Icon::Check, action));
                }
            }
        }
        if board {
            return out;
        }
        if self.page == Page::Keyboard && (top == 80 || self.setup.explains) {
            let mark = Rect::new(
                p.x + (p.width - 28 * scale - high) as i32,
                p.y + 8 * s,
                high,
                high,
            );
            add(control(mark, UI.keyboard_compare(), Icon::Key, EXPLAIN));
        }
        let from = n;
        let from_settings = self.asked_by_settings();
        let mut add = |entry| {
            out[n] = entry;
            n += 1;
        };
        match self.page {
            Page::Place => add(control(
                row(below),
                if from_settings {
                    UI.place_none()
                } else {
                    UI.place_later()
                },
                Icon::ChevronRight,
                LATER,
            )),
            Page::Time => {}
            Page::TryKeys => add(control(row(below), UI.keyboard_yes(), Icon::Check, 16)),
            _ => add(control(row(below), UI.setup_next(), Icon::ChevronRight, 16)),
        }
        add(control(row(one), UI.editor_back(), Icon::ChevronLeft, 17));
        if from_settings {
            if below != two && self.page == Page::TryKeys {
                // The words of the first can need more than half.
                self.fit_row(&mut out[from..], p, scale);
            } else if below != two && self.page != Page::Time {
                halve(&mut out, n - 2, scale);
            }
            return out;
        }
        if self.asks_keys() {
            // Back is the way to the password, and there is nothing else to cancel.
            halve(&mut out, from, scale);
            return out;
        }
        add(control(row(one), UI.editor_cancel(), Icon::Close, 18));
        if self.page == Page::Time || below == two {
            halve(&mut out, n - 2, scale);
        } else {
            self.fit_row(&mut out[from..], p, scale);
        }
        out
    }
    /// The sign before a row: a place, a time, or none for a language.
    pub(super) fn setup_symbol(&self, action: u8) -> Option<Symbol> {
        match (self.page, action) {
            (_, ASK_KEYS) => Some(Symbol::Keyboard),
            (Page::Place, CHOICE..=CHOICE_END) => Some(Symbol::Location),
            (Page::Time, CHOICE..=FIELD) => Some(Symbol::Clock),
            (Page::Check, CHOICE) => Some(Symbol::Clock),
            (Page::Check, _) if action == CHOICE + 1 => Some(Symbol::Location),
            _ => None,
        }
    }
    pub(super) fn is_language(&self, action: u8) -> bool {
        matches!(self.page, Page::Language | Page::Check)
            && (LANGUAGE + 1..=CHOICE_END).contains(&action)
            || matches!(self.page, Page::Language | Page::Keyboard) && action == MORE
    }
}
