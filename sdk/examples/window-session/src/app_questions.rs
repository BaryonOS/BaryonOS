//! Init's part of a question to the person: what may this app have? See
//! ADR-APP-QUESTIONS-20261224. Init leads the question and gives no right: the display
//! service shows it, and Files has the volume service give the right on what was chosen.
//! Only a choice of the person leads to a right; every other end is "none".
use nieuw_os_sdk_runtime::clock::MONOTONIC_HZ;
use volume_core::{
    notice::Notice,
    question::{Kind, Message, CHANGED, CLOSED, GIVEN, LATER, NOTHING, OTHER, REFUSED, THIS},
    DOCUMENT_APPS,
};

/// After this many questions in a row without a right an app waits for a while. Then it may
/// ask once, and the next refusal starts a new pause.
const REFUSALS: u8 = 3;
const PAUSE: u64 = 300 * MONOTONIC_HZ;
/// After this silence of Files the question appears without a proposal.
const PROPOSAL: u64 = 2 * MONOTONIC_HZ;
/// So long Files may take to give the document that the person saw.
const GIVE: u64 = 10 * MONOTONIC_HZ;
/// An app that may not ask now cannot keep the place of another app by asking again.
const AGAIN: u64 = MONOTONIC_HZ;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum From {
    /// The number of a document app.
    App(u8),
    Files,
    Display,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum News {
    /// Not a message of a question, or not from the one who may send it.
    Foreign,
    Taken,
    /// Tell the app that it may use this document.
    Open(Notice),
    /// End this right: nobody waits for it any more.
    End(Notice),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    /// The display service says whether the app may ask now.
    Check,
    /// Files names a proposal, until this time.
    Propose(u64),
    /// The person reads it.
    Show,
    /// Files has the document of the proposal given, until this time.
    This(u64),
    /// The person looks for something else in Files.
    Other,
}
#[derive(Clone, Copy)]
struct Open {
    app: u8,
    save: bool,
    /// Opened from the reminder: the app has its answer already.
    reminder: bool,
    step: Step,
    /// The last request of this question, and the state that the person saw last.
    request: u32,
    shown: u32,
    /// What Files proposed; revision 0: nothing.
    proposal: Message,
}

pub struct Questions {
    number: u32,
    open: Option<Open>,
    refused: [u8; DOCUMENT_APPS],
    /// No question of this app before this time.
    paused: [u64; DOCUMENT_APPS],
    /// The person chose "later", and whether the app wanted to save.
    later: [Option<bool>; DOCUMENT_APPS],
    /// Not sent yet. A later message makes the one before it useless.
    to_app: [Option<Message>; DOCUMENT_APPS],
    to_files: Option<Message>,
    to_display: Option<Message>,
}
impl Default for Questions {
    fn default() -> Self {
        Self {
            number: 0,
            open: None,
            refused: [0; DOCUMENT_APPS],
            paused: [0; DOCUMENT_APPS],
            later: [None; DOCUMENT_APPS],
            to_app: [None; DOCUMENT_APPS],
            to_files: None,
            to_display: None,
        }
    }
}
impl Questions {
    /// `possible`: a person is signed in, nothing is locked, stopping or being replaced, and
    /// Files and this app run. The caller knows the sender from the kernel.
    pub fn receive(&mut self, from: From, bytes: &[u8], possible: bool, now: u64) -> News {
        let Some(m) = Message::decode(bytes) else {
            return News::Foreign;
        };
        // An answer that was under way at a lock gives nothing: a right in it ends.
        if !possible && !matches!(from, From::App(_)) {
            self.end(false, 0, now);
        }
        // The receive loop runs before the periodic poll, including at the deadline.
        self.poll(now);
        match (from, m.kind) {
            (From::App(app), Kind::Ask) if usize::from(app) < DOCUMENT_APPS => {
                self.ask(app, m.save, possible, now);
            }
            (From::Display, Kind::Remind) => {
                let app = usize::from(m.app);
                if let Some(save) = self.later[app].filter(|_| possible && self.is_free()) {
                    self.later[app] = None;
                    self.start(m.app, save, true);
                    self.propose(now);
                }
            }
            (From::Display, Kind::Checked) => {
                if let Some(open) = self.expects(m.number, |step| step == Step::Check) {
                    if m.value == 1 {
                        self.propose(now);
                    } else {
                        let paused = &mut self.paused[usize::from(open.app)];
                        *paused = (*paused).max(now + AGAIN);
                        self.end(false, 0, now);
                    }
                }
            }
            (From::Files, Kind::Proposed) => {
                if self
                    .expects(m.number, |step| matches!(step, Step::Propose(_)))
                    .is_some()
                {
                    self.show(m);
                }
            }
            (From::Display, Kind::Choice) => self.choose(m, now),
            (From::Files, Kind::Given) => return self.given(m, now),
            _ => return News::Foreign,
        }
        News::Taken
    }
    fn is_free(&self) -> bool {
        // The end of the last question goes out before the next one begins.
        self.open.is_none() && self.to_files.is_none() && self.to_display.is_none()
    }
    /// The open question when `number` answers its last request.
    fn expects(&self, number: u32, step: impl Fn(Step) -> bool) -> Option<Open> {
        self.open
            .filter(|open| open.request == number && step(open.step))
    }
    fn ask(&mut self, app: u8, save: bool, possible: bool, now: u64) {
        let at = usize::from(app);
        if self.open.is_some_and(|open| open.app == app) {
            self.to_app[at] = Some(Message {
                value: 1,
                ..Message::new(Kind::None, 0)
            });
        } else if possible && self.is_free() && now >= self.paused[at] {
            self.start(app, save, false);
            self.to_display = Some(self.request(Kind::Check, Step::Check));
        } else {
            // The same answer for every reason.
            self.to_app[at] = Some(Message::new(Kind::None, 0));
        }
    }
    fn start(&mut self, app: u8, save: bool, reminder: bool) {
        self.open = Some(Open {
            app,
            save,
            reminder,
            step: Step::Check,
            request: 0,
            shown: 0,
            proposal: Message::new(Kind::Show, 0),
        });
    }
    /// The next request of the open question, with a number that was never used.
    fn request(&mut self, kind: Kind, step: Step) -> Message {
        self.number += 1;
        let mut message = Message::new(kind, self.number);
        if let Some(open) = &mut self.open {
            (open.step, open.request) = (step, self.number);
            message.app = open.app;
        }
        message
    }
    fn propose(&mut self, now: u64) {
        self.to_files = Some(self.request(Kind::Propose, Step::Propose(now + PROPOSAL)));
    }
    /// Show the question as a new state.
    fn show(&mut self, proposal: Message) {
        let state = self.request(Kind::Show, Step::Show);
        if let Some(open) = &mut self.open {
            (open.shown, open.proposal) = (state.number, proposal);
            self.to_display = Some(
                Message {
                    save: open.save,
                    object: proposal.object,
                    revision: proposal.revision,
                    ..state
                }
                .named(proposal.name()),
            );
        }
    }
    fn choose(&mut self, m: Message, now: u64) {
        let Some(open) = self.open.filter(|open| open.shown == m.number) else {
            return;
        };
        let same = (m.object, m.revision, m.save)
            == (open.proposal.object, open.proposal.revision, open.save);
        if !same {
            return;
        }
        match m.value {
            THIS | OTHER if open.step != Step::Show => {}
            THIS if m.revision != 0 => {
                let give = self.request(Kind::Give, Step::This(now + GIVE));
                self.to_files = Some(Message {
                    kind: Kind::Give,
                    value: THIS,
                    app: open.app,
                    number: give.number,
                    ..m
                });
            }
            OTHER => {
                let give = self.request(Kind::Give, Step::Other);
                self.to_files = Some(Message {
                    value: OTHER,
                    save: open.save,
                    ..give
                });
            }
            // Also while Files has the document given or shows its list.
            NOTHING | LATER => {
                if m.value == LATER {
                    self.later[usize::from(open.app)] = Some(open.save);
                }
                self.end(true, 0, now);
            }
            CLOSED => {
                // It did not appear, or a lock ended it: the person can open it again.
                if open.reminder {
                    self.later[usize::from(open.app)] = Some(open.save);
                }
                self.end(false, 0, now);
            }
            _ => {}
        }
    }
    fn given(&mut self, m: Message, now: u64) -> News {
        let notice = Notice {
            app: m.app,
            object: m.object,
            revision: m.revision,
            again: false,
        };
        let has_right = m.value == GIVEN && m.revision != 0;
        let waits = |step| matches!(step, Step::This(_) | Step::Other);
        let Some(open) = self.expects(m.number, waits) else {
            return if has_right {
                News::End(notice)
            } else {
                News::Taken
            };
        };
        let chosen = open.step == Step::Other
            || (m.object, m.revision) == (open.proposal.object, open.proposal.revision);
        match m.value {
            GIVEN if has_right && chosen && (m.app, m.save) == (open.app, open.save) => {
                let at = usize::from(open.app);
                self.refused[at] = 0;
                // "Still open" after the notice would make the app wait for nothing.
                self.to_app[at] = None;
                self.open = None;
                self.to_display = Some(Message::new(Kind::Stop, m.number));
                return News::Open(notice);
            }
            // Another document, app or kind of right than the person chose.
            GIVEN => {
                self.end(false, 1, now);
                if has_right {
                    return News::End(notice);
                }
            }
            REFUSED => self.end(false, 1, now),
            CHANGED => self.show(Message::new(Kind::Proposed, 0)),
            _ => self.show(open.proposal),
        }
        News::Taken
    }
    /// The question is over without a right. `counts`: for the pause of the app.
    fn end(&mut self, counts: bool, value: u8, now: u64) {
        let Some(open) = self.open.take() else {
            return;
        };
        let at = usize::from(open.app);
        if counts {
            self.refused[at] = (self.refused[at] + 1).min(REFUSALS);
            if self.refused[at] == REFUSALS {
                self.paused[at] = now + PAUSE;
            }
        }
        if open.reminder && open.shown == 0 {
            // Nobody saw it, so the person can open it again.
            self.later[at] = Some(open.save);
        }
        if !open.reminder {
            self.to_app[at] = Some(Message::new(Kind::None, 0));
        }
        let stop = Message::new(Kind::Stop, open.request);
        self.to_display = Some(Message { value, ..stop });
        self.to_files = (open.step != Step::Check).then_some(stop);
    }
    /// What nobody answered in time.
    pub fn poll(&mut self, now: u64) {
        match self.open.map(|open| open.step) {
            Some(Step::Propose(until)) if now >= until => {
                self.show(Message::new(Kind::Proposed, 0));
            }
            Some(Step::This(until)) if now >= until => self.end(false, 1, now),
            _ => {}
        }
    }
    /// The screen is locked, Files has ended, or the system stops. Reminders stay.
    pub fn stop(&mut self, now: u64) {
        self.end(false, 0, now);
    }
    /// The process of this app has ended. A new one gets nothing of the old question. An app
    /// can end itself, so a question that was on the screen counts.
    pub fn app_ended(&mut self, app: u8, now: u64) {
        if let Some(open) = self.open.filter(|open| open.app == app) {
            self.end(open.shown != 0, 0, now);
        }
        if let Some(at) = self.to_app.get_mut(usize::from(app)) {
            *at = None;
            self.later[usize::from(app)] = None;
        }
    }
    /// Somebody signed out or another person signs in: a question or a reminder is never
    /// for the next person.
    pub fn person_changed(&mut self, now: u64) {
        self.end(false, 0, now);
        self.later = [None; DOCUMENT_APPS];
    }
    /// Another display service, which knows no question and no reminder.
    pub fn display_replaced(&mut self, now: u64) {
        self.person_changed(now);
        self.to_display = None;
    }
    /// A message waits for its next try.
    pub fn is_busy(&self) -> bool {
        let apps = self.to_app.iter().any(Option::is_some);
        apps || self.to_files.is_some() || self.to_display.is_some()
    }
    /// Send what waits. `send` says whether it went out; if not, the next call tries again.
    pub fn pass_on(&mut self, mut send: impl FnMut(From, &[u8]) -> bool) {
        for (app, waits) in self.to_app.iter_mut().enumerate() {
            waits.take_if(|m| send(From::App(app as u8), &m.encode()));
        }
        self.to_files.take_if(|m| send(From::Files, &m.encode()));
        self.to_display
            .take_if(|m| send(From::Display, &m.encode()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    const DOCUMENT: (u64, u64) = (2, 9);
    #[derive(Default)]
    struct Trial {
        q: Questions,
        out: Vec<(From, Message)>,
        now: u64,
    }
    impl Trial {
        fn send(&mut self, from: From, m: Message) -> News {
            let news = self.q.receive(from, &m.encode(), true, self.now);
            self.flush();
            news
        }
        fn flush(&mut self) {
            let out = &mut self.out;
            self.q.pass_on(|to, bytes| {
                out.push((to, Message::decode(bytes).expect("a valid message")));
                true
            });
        }
        fn take(&mut self, to: From, kind: Kind) -> Message {
            let at = self
                .out
                .iter()
                .position(|(t, m)| *t == to && m.kind == kind);
            let at = at.unwrap_or_else(|| panic!("no {kind:?} for {to:?}: {:?}", self.out));
            self.out.remove(at).1
        }
        fn ask(&mut self, app: u8) {
            let ask = Message {
                save: true,
                ..Message::new(Kind::Ask, 0)
            };
            assert_eq!(self.send(From::App(app), ask), News::Taken);
        }
        fn checked(&mut self) -> Message {
            self.ask(0);
            let check = self.take(From::Display, Kind::Check);
            let yes = Message {
                value: 1,
                ..Message::new(Kind::Checked, check.number)
            };
            self.send(From::Display, yes);
            self.take(From::Files, Kind::Propose)
        }
        fn shown(&mut self) -> Message {
            let propose = self.checked();
            let (object, revision) = DOCUMENT;
            let proposed = Message {
                object,
                revision,
                ..Message::new(Kind::Proposed, propose.number)
            };
            self.send(From::Files, proposed.named(b"Budget.csv"));
            self.take(From::Display, Kind::Show)
        }
        fn choose(&mut self, show: Message, value: u8) -> News {
            self.send(
                From::Display,
                Message {
                    kind: Kind::Choice,
                    value,
                    app: 0,
                    ..show
                }
                .bare(),
            )
        }
        fn give(&mut self, give: Message, value: u8, (object, revision): (u64, u64)) -> News {
            let given = Message {
                value,
                app: give.app,
                save: give.save && value == GIVEN,
                object,
                revision,
                ..Message::new(Kind::Given, give.number)
            };
            self.send(From::Files, given)
        }
        /// The question is over, and the app has "none" once.
        fn none(&mut self) {
            assert_eq!(self.take(From::App(0), Kind::None).value, 0);
            self.take(From::Display, Kind::Stop);
            self.out.clear();
            assert!(self.q.open.is_none());
        }
    }
    trait Bare {
        fn bare(self) -> Self;
    }
    impl Bare for Message {
        /// Without the name: a choice has none.
        fn bare(self) -> Self {
            Message {
                value: self.value,
                save: self.save,
                object: self.object,
                revision: self.revision,
                ..Message::new(self.kind, self.number)
            }
        }
    }
    fn notice((object, revision): (u64, u64)) -> Notice {
        Notice {
            app: 0,
            object,
            revision,
            again: false,
        }
    }

    #[test]
    fn the_person_gives_the_document_that_was_shown() {
        let mut t = Trial::default();
        let show = t.shown();
        assert_eq!((show.object, show.revision), DOCUMENT);
        assert_eq!((show.name(), show.save), (&b"Budget.csv"[..], true));
        t.choose(show, THIS);
        let give = t.take(From::Files, Kind::Give);
        assert_eq!(
            (give.value, give.object, give.revision, give.save),
            (THIS, 2, 9, true)
        );
        assert_eq!(t.give(give, GIVEN, DOCUMENT), News::Open(notice(DOCUMENT)));
        // Files and the display service cannot use the same answers again.
        t.choose(show, THIS);
        assert!(!t.out.iter().any(|(to, _)| *to == From::Files));
        assert_eq!(t.give(give, GIVEN, DOCUMENT), News::End(notice(DOCUMENT)));
        assert!(!t.out.iter().any(|(_, m)| m.kind == Kind::None));
    }
    #[test]
    fn something_else_gives_another_document_or_goes_back() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, OTHER);
        let list = t.take(From::Files, Kind::Give);
        assert_eq!((list.value, list.revision), (OTHER, 0));
        t.give(list, volume_core::question::BACK, (0, 0));
        let again = t.take(From::Display, Kind::Show);
        assert!(again.number > show.number && again.name() == b"Budget.csv");
        // The state before it is over.
        t.choose(show, OTHER);
        assert!(t.out.is_empty());
        t.choose(again, OTHER);
        let list = t.take(From::Files, Kind::Give);
        assert_eq!(t.give(list, GIVEN, (5, 3)), News::Open(notice((5, 3))));
    }
    #[test]
    fn a_document_that_changed_comes_back_without_a_proposal() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, THIS);
        let give = t.take(From::Files, Kind::Give);
        t.give(give, CHANGED, (0, 0));
        let again = t.take(From::Display, Kind::Show);
        assert_eq!((again.revision, again.name()), (0, &b""[..]));
        // There is no "this one" now.
        t.choose(again, THIS);
        assert!(t.out.is_empty());
        t.choose(again, NOTHING);
        t.none();
    }
    #[test]
    fn a_right_on_something_else_than_the_person_chose_ends() {
        for (other, app) in [((3, 9), 0), ((2, 10), 0), (DOCUMENT, 1)] {
            let mut t = Trial::default();
            let show = t.shown();
            t.choose(show, THIS);
            let give = t.take(From::Files, Kind::Give);
            let news = t.give(Message { app, ..give }, GIVEN, other);
            assert_eq!(
                news,
                News::End(Notice {
                    app,
                    ..notice(other)
                })
            );
            t.none();
        }
    }
    #[test]
    fn a_wider_or_narrower_right_than_was_shown_ends() {
        for choice in [THIS, OTHER] {
            let mut t = Trial::default();
            let show = t.shown();
            t.choose(show, choice);
            let give = t.take(From::Files, Kind::Give);
            assert!(give.save);
            let news = t.give(
                Message {
                    save: false,
                    ..give
                },
                GIVEN,
                DOCUMENT,
            );
            assert_eq!(news, News::End(notice(DOCUMENT)));
            t.none();
        }
        // The person was shown "read".
        let mut t = Trial::default();
        t.send(From::App(0), Message::new(Kind::Ask, 0));
        let check = t.take(From::Display, Kind::Check);
        let yes = Message {
            value: 1,
            ..Message::new(Kind::Checked, check.number)
        };
        t.send(From::Display, yes);
        t.now += PROPOSAL;
        t.q.poll(t.now);
        t.flush();
        let show = t.take(From::Display, Kind::Show);
        t.choose(show, OTHER);
        let list = t.take(From::Files, Kind::Give);
        assert!(!show.save && !list.save);
        let news = t.give(Message { save: true, ..list }, GIVEN, DOCUMENT);
        assert_eq!(news, News::End(notice(DOCUMENT)));
    }
    #[test]
    fn an_answer_read_after_a_lock_gives_nothing() {
        for answer in [Kind::Choice, Kind::Given] {
            let mut t = Trial::default();
            let show = t.shown();
            let (from, message, news) = if answer == Kind::Choice {
                let choice = Message {
                    kind: Kind::Choice,
                    value: THIS,
                    ..show
                };
                (From::Display, choice.bare(), News::Taken)
            } else {
                t.choose(show, THIS);
                let give = t.take(From::Files, Kind::Give);
                let given = Message {
                    kind: Kind::Given,
                    value: GIVEN,
                    ..give
                };
                (From::Files, given, News::End(notice(DOCUMENT)))
            };
            assert_eq!(t.q.receive(from, &message.encode(), false, 0), news);
            t.flush();
            assert!(!t.out.iter().any(|(_, m)| m.kind == Kind::Give));
            t.none();
            // The person did not refuse anything.
            assert_eq!(t.q.refused, [0; DOCUMENT_APPS]);
        }
    }
    #[test]
    fn a_reminder_outlives_a_lock_but_not_the_person() {
        for changes in [false, true] {
            let mut t = Trial::default();
            let show = t.shown();
            t.choose(show, LATER);
            t.none();
            if changes {
                t.q.person_changed(0);
            } else {
                t.q.stop(0);
            }
            t.send(From::Display, Message::new(Kind::Remind, 0));
            assert_eq!(t.out.is_empty(), changes);
        }
        let mut t = Trial::default();
        t.shown();
        t.q.person_changed(0);
        t.flush();
        t.none();
    }
    #[test]
    fn nothing_waits_for_an_app_that_has_its_right() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, THIS);
        let give = t.take(From::Files, Kind::Give);
        // The app asks again, and its queue is full.
        let ask = Message::new(Kind::Ask, 0).encode();
        t.q.receive(From::App(0), &ask, true, 0);
        t.q.pass_on(|to, _| to != From::App(0));
        assert_eq!(t.give(give, GIVEN, DOCUMENT), News::Open(notice(DOCUMENT)));
        assert!(!t.out.iter().any(|(to, _)| *to == From::App(0)));
    }
    #[test]
    fn every_end_without_a_choice_is_none_and_a_late_right_ends() {
        let ends: [fn(&mut Trial); 5] = [
            |t| t.q.stop(t.now),
            |t| t.q.app_ended(0, t.now),
            |t| t.q.display_replaced(t.now),
            |t| {
                t.now += GIVE;
                t.q.poll(t.now);
            },
            |t| {
                let shown = Message {
                    number: t.q.open.unwrap().shown,
                    ..t.q.open.unwrap().proposal
                };
                let choice = Message {
                    kind: Kind::Choice,
                    value: CLOSED,
                    save: true,
                    ..shown
                };
                t.send(From::Display, choice.bare());
            },
        ];
        for (at, end) in ends.into_iter().enumerate() {
            let mut t = Trial::default();
            let show = t.shown();
            t.choose(show, THIS);
            let give = t.take(From::Files, Kind::Give);
            end(&mut t);
            t.flush();
            assert!(t.q.open.is_none(), "{at}");
            t.take(From::Files, Kind::Stop);
            let told = t
                .out
                .iter()
                .any(|(to, m)| *to == From::App(0) && m.kind == Kind::None);
            // A process that ended hears nothing, and neither does the next one.
            assert_eq!(told, at != 1);
            let told = t
                .out
                .iter()
                .any(|(to, m)| *to == From::Display && m.kind == Kind::Stop);
            assert_eq!(told, at != 2);
            assert_eq!(t.give(give, GIVEN, DOCUMENT), News::End(notice(DOCUMENT)));
        }
    }
    #[test]
    fn replies_at_the_deadline_do_not_need_a_poll_first() {
        let mut t = Trial::default();
        let propose = t.checked();
        t.now += PROPOSAL;
        let late = Message {
            object: 2,
            revision: 9,
            ..Message::new(Kind::Proposed, propose.number)
        };
        t.send(From::Files, late.named(b"Budget.csv"));
        assert_eq!(t.take(From::Display, Kind::Show).revision, 0);
    }

    #[test]
    fn a_right_received_at_the_deadline_ends_before_the_next_poll() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, THIS);
        let give = t.take(From::Files, Kind::Give);
        t.now += GIVE;
        assert_eq!(t.give(give, GIVEN, DOCUMENT), News::End(notice(DOCUMENT)));
        t.none();
    }

    #[test]
    fn a_silent_files_gives_a_question_without_a_proposal() {
        let mut t = Trial::default();
        let propose = t.checked();
        t.now += PROPOSAL - 1;
        t.q.poll(t.now);
        t.flush();
        assert!(t.out.is_empty());
        t.now += 1;
        t.q.poll(t.now);
        t.flush();
        assert_eq!(t.take(From::Display, Kind::Show).revision, 0);
        let late = Message {
            object: 2,
            revision: 9,
            ..Message::new(Kind::Proposed, propose.number)
        };
        t.send(From::Files, late);
        assert!(t.out.is_empty());
    }
    #[test]
    fn the_answer_to_an_app_says_nothing_about_the_reason() {
        let mut t = Trial::default();
        t.shown();
        t.ask(1);
        let other = t.take(From::App(1), Kind::None);
        t.ask(0);
        assert_eq!(t.take(From::App(0), Kind::None).value, 1);
        t.q.stop(0);
        t.flush();
        t.out.clear();
        // Not possible now.
        let ask = Message::new(Kind::Ask, 0);
        t.q.receive(From::App(1), &ask.encode(), false, 0);
        t.flush();
        assert_eq!(t.take(From::App(1), Kind::None), other);
        // Not in front.
        t.ask(1);
        let check = t.take(From::Display, Kind::Check);
        t.send(From::Display, Message::new(Kind::Checked, check.number));
        assert_eq!(t.take(From::App(1), Kind::None), other);
        // It cannot hold the place of the other app by asking again at once.
        t.ask(1);
        assert_eq!(t.take(From::App(1), Kind::None), other);
        t.out.clear();
        t.ask(0);
        t.take(From::Display, Kind::Check);
    }
    #[test]
    fn three_refusals_start_a_pause_that_a_restart_keeps() {
        let mut t = Trial::default();
        // A lock is no refusal.
        t.shown();
        t.q.stop(0);
        t.flush();
        t.none();
        for end in [NOTHING, LATER] {
            let show = t.shown();
            t.choose(show, end);
            t.none();
        }
        // The app ends while its question is on the screen.
        t.shown();
        t.q.app_ended(0, t.now);
        t.flush();
        t.out.clear();
        t.now += PAUSE - 1;
        t.ask(0);
        assert_eq!(t.take(From::App(0), Kind::None).value, 0);
        assert!(t.out.is_empty());
        t.now += 1;
        let show = t.shown();
        t.choose(show, NOTHING);
        t.none();
        t.ask(0);
        t.take(From::App(0), Kind::None);
        assert!(t.out.is_empty(), "one more refusal is a new pause");
    }
    #[test]
    fn a_reminder_asks_again_for_the_same_process_only() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, LATER);
        t.none();
        let remind = Message::new(Kind::Remind, 0);
        t.send(From::Display, remind);
        t.take(From::Files, Kind::Propose);
        t.now += PROPOSAL;
        t.q.poll(t.now);
        t.flush();
        let show = t.take(From::Display, Kind::Show);
        assert!(show.save);
        t.choose(show, NOTHING);
        // The app had its answer at "later".
        assert!(!t.out.iter().any(|(to, _)| *to == From::App(0)));
        t.out.clear();
        // It ends before anybody saw it: the reminder is still there.
        t.now += PAUSE;
        let show = t.shown();
        t.choose(show, LATER);
        t.send(From::Display, remind);
        t.q.stop(t.now);
        t.flush();
        t.out.clear();
        t.send(From::Display, remind);
        t.take(From::Files, Kind::Propose);
        t.now += PROPOSAL;
        t.q.poll(t.now);
        t.flush();
        let show = t.take(From::Display, Kind::Show);
        t.choose(show, NOTHING);
        t.out.clear();
        // The window could not appear, because another page opened first.
        t.now += PAUSE;
        let show = t.shown();
        t.choose(show, LATER);
        for answer in [CLOSED, NOTHING] {
            t.out.clear();
            t.send(From::Display, remind);
            t.now += PROPOSAL;
            t.q.poll(t.now);
            t.flush();
            let show = t.take(From::Display, Kind::Show);
            t.choose(show, answer);
        }
        t.out.clear();
        // Once: the reminder is used.
        t.send(From::Display, remind);
        assert!(t.out.is_empty());
        t.now += PAUSE;
        let show = t.shown();
        t.choose(show, LATER);
        t.out.clear();
        t.q.app_ended(0, t.now);
        t.send(From::Display, remind);
        assert!(t.out.is_empty());
    }
    #[test]
    fn only_the_right_sender_counts_and_a_full_queue_loses_nothing() {
        let mut t = Trial::default();
        let show = t.shown();
        let choice = Message {
            kind: Kind::Choice,
            value: THIS,
            ..show
        }
        .bare();
        for from in [From::App(0), From::App(1), From::Files] {
            assert_eq!(t.send(from, choice), News::Foreign);
        }
        let given = Message {
            value: GIVEN,
            object: 2,
            revision: 9,
            ..Message::new(Kind::Given, show.number)
        };
        assert_eq!(t.send(From::App(0), given), News::Foreign);
        // Files gives a right without a choice.
        assert_eq!(t.send(From::Files, given), News::End(notice(DOCUMENT)));
        // The display service names another document or a wider right than it was shown.
        t.choose(Message { object: 3, ..show }, THIS);
        t.choose(
            Message {
                save: false,
                ..show
            },
            THIS,
        );
        assert!(t.out.is_empty());
        t.q.receive(From::Display, &choice.encode(), true, 0);
        t.q.pass_on(|_, _| false);
        t.q.stop(0);
        // The end replaces what Files never got, and no new question overtakes it.
        t.q.pass_on(|to, _| to == From::App(0));
        t.ask(1);
        t.take(From::App(1), Kind::None);
        t.take(From::Files, Kind::Stop);
        t.take(From::Display, Kind::Stop);
        assert!(t.out.is_empty());
    }
    #[test]
    fn a_right_ends_the_count_of_refusals() {
        let mut t = Trial::default();
        for _ in 0..2 {
            let show = t.shown();
            t.choose(show, NOTHING);
            t.none();
        }
        let show = t.shown();
        t.choose(show, THIS);
        let give = t.take(From::Files, Kind::Give);
        // The same choice again asks Files for nothing more.
        t.choose(show, THIS);
        t.choose(show, OTHER);
        assert!(t.out.is_empty());
        assert_eq!(t.give(give, GIVEN, DOCUMENT), News::Open(notice(DOCUMENT)));
        t.out.clear();
        let show = t.shown();
        t.choose(show, NOTHING);
        t.none();
        t.shown();
    }
    #[test]
    fn an_answer_to_an_earlier_request_does_nothing() {
        let mut t = Trial::default();
        let old = t.checked();
        t.q.stop(0);
        t.flush();
        t.none();
        let new = t.checked();
        for (number, open) in [(old.number, false), (new.number, true)] {
            let proposed = Message {
                object: 2,
                revision: 9,
                ..Message::new(Kind::Proposed, number)
            };
            t.send(From::Files, proposed);
            assert_eq!(t.q.open.unwrap().shown != 0, open);
        }
    }
    #[test]
    fn a_reminder_needs_an_open_session_and_its_own_display() {
        let mut t = Trial::default();
        let show = t.shown();
        t.choose(show, LATER);
        t.none();
        let remind = Message::new(Kind::Remind, 0);
        t.q.receive(From::Display, &remind.encode(), false, 0);
        t.flush();
        assert!(t.out.is_empty());
        t.q.display_replaced(0);
        t.send(From::Display, remind);
        assert!(t.out.is_empty());
    }
}
