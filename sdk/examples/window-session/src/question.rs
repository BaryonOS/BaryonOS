//! What the project service has the user asked, and what the user answered. Only
//! an answer of the user allows anything: every other end of a question does not.
use byuf_client::wire::{ask, op, outcome, Header, TAG};
use nieuw_os_sdk_runtime::{clock::MONOTONIC_HZ, Outgoing};

/// After this many questions in a row without an allowance the shell refuses for a
/// while without asking. Then it asks once, and the next refusal starts a new pause.
const REFUSALS: u8 = 3;
const PAUSE: u64 = 300 * MONOTONIC_HZ;
/// The service repeats an open question every ten seconds. After this silence it
/// has ended, or can no longer use an answer.
const SILENCE: u64 = 25 * MONOTONIC_HZ;
/// A longer name does not exist.
const NAME: usize = byuf_client::NAME;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Restore,
    Recover,
    Export,
}
#[derive(Clone, Copy, Debug)]
pub struct Question {
    number: u32,
    pub kind: Kind,
    /// How many saves the version lies back.
    pub back: u32,
    name: ([u8; NAME], usize),
    /// When its first whole frame was on the screen.
    seen: Option<u64>,
}
impl Question {
    pub fn visible(&self) -> bool {
        self.seen.is_some()
    }
    /// Nothing when the name could not be verified.
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name.0[..self.name.1]).unwrap_or("")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    None,
    Show,
    Gone,
}

pub struct Questions {
    service: u64,
    shown: Option<Question>,
    /// The last question that ended here, and how.
    ended: Option<(u32, u8)>,
    /// Not sent yet: the confirmation of a message, then an answer.
    confirm: Option<u32>,
    answer: Option<(u32, u8)>,
    refused: u8,
    /// No question before this time.
    paused: u64,
    /// The first look at the clock after the last message.
    heard: Option<u64>,
}
impl Questions {
    pub const fn new(service: u64) -> Self {
        Self {
            service,
            shown: None,
            ended: None,
            confirm: None,
            answer: None,
            refused: 0,
            paused: 0,
            heard: None,
        }
    }
    pub fn shown(&self) -> Option<&Question> {
        self.shown.as_ref()
    }
    /// `possible`: the client is the active window and nothing else covers it.
    pub fn receive(
        &mut self,
        sender: u64,
        caps: usize,
        tag: u64,
        payload: &[u8],
        possible: bool,
        now: u64,
    ) -> News {
        if sender != self.service || caps != 0 || tag != TAG {
            return News::None;
        }
        let Some((h, name)) = Header::decode(payload).filter(|(h, _)| h.op == op::QUESTION) else {
            return News::None;
        };
        let number = h.total;
        self.confirm = Some(number);
        self.heard = None;
        let same = self.shown.is_some_and(|q| q.number == number);
        let kind = match h.part {
            ask::RESTORE => Kind::Restore,
            ask::RECOVER => Kind::Recover,
            ask::EXPORT => Kind::Export,
            // It no longer stands.
            _ => {
                if !same {
                    return News::None;
                }
                self.shown = None;
                self.unanswered(now);
                return News::Gone;
            }
        };
        if same {
            return News::None;
        }
        if let Some(ended) = self.ended.filter(|(n, _)| *n == number) {
            self.answer = Some(ended);
            return News::None;
        }
        // The service has one question at a time, so an older one is over.
        let old = self.shown.take();
        if old.is_some() {
            self.unanswered(now);
        }
        let mut text = [0; NAME];
        let known = core::str::from_utf8(name).is_ok() && name.len() <= NAME;
        let length = if known { name.len() } else { 0 };
        text[..length].copy_from_slice(&name[..length]);
        let outcome = if now < self.paused {
            outcome::LATER
        } else if !possible {
            outcome::WITHDRAWN
        } else {
            self.shown = Some(Question {
                number,
                kind,
                back: h.offset,
                name: (text, length),
                seen: None,
            });
            return News::Show;
        };
        self.end(number, outcome);
        match old {
            Some(_) => News::Gone,
            None => News::None,
        }
    }
    /// The user refused, or the service took the question back. Its client can
    /// cause that, so it counts too.
    fn unanswered(&mut self, now: u64) {
        self.refused = (self.refused + 1).min(REFUSALS);
        if self.refused == REFUSALS {
            self.paused = now + PAUSE;
        }
    }
    fn end(&mut self, number: u32, outcome: u8) {
        self.shown = None;
        self.ended = Some((number, outcome));
        self.answer = self.ended;
    }
    /// Everything that was drawn is on the screen.
    pub fn painted(&mut self, now: u64, visible: bool) {
        if let Some(q) = &mut self.shown {
            // On a black screen the time to read starts again.
            q.seen = visible.then(|| q.seen.unwrap_or(now));
        }
    }
    /// The user chose. `false` when that came too early to be about this
    /// question: nothing counts before it was visible, and an allowance only
    /// after a second.
    pub fn choose(&mut self, allow: bool, now: u64) -> bool {
        let Some(q) = self.shown else { return false };
        let wait = if allow { MONOTONIC_HZ } else { 0 };
        if q.seen.is_none_or(|seen| now.saturating_sub(seen) < wait) {
            return false;
        }
        if allow {
            self.refused = 0;
            self.end(q.number, outcome::ALLOWED);
        } else {
            self.unanswered(now);
            self.end(q.number, outcome::REFUSED);
        }
        true
    }
    /// Drop the question of a service that is silent for too long.
    pub fn listen(&mut self, now: u64) {
        let heard = *self.heard.get_or_insert(now);
        if self.shown.is_some() && now.saturating_sub(heard) >= SILENCE {
            // The client can cause this too, by keeping the service busy.
            self.unanswered(now);
            self.withdraw();
        }
    }
    /// The service has ended.
    pub fn lost(&mut self) {
        (self.shown, self.confirm, self.answer) = (None, None, None);
    }
    /// Another process is the service, or none. It numbers its questions from 1
    /// again, so nothing of the old one may count for it. A client could cause
    /// the change, so refusals stay counted.
    pub fn replace(&mut self, service: u64) {
        self.lost();
        (self.service, self.ended, self.heard) = (service, None, None);
    }
    /// The question leaves the screen without an answer.
    pub fn withdraw(&mut self) {
        if let Some(q) = self.shown {
            self.end(q.number, outcome::WITHDRAWN);
        }
    }
    /// The next message for the service. Try once, and again later when its
    /// endpoint is full; call `sent` when it went out.
    pub fn outgoing(&self) -> Option<Outgoing> {
        let confirm = self.confirm.map(|number| (number, outcome::WAITING));
        let (total, part) = confirm.or(self.answer)?;
        let h = Header {
            op: op::ANSWER,
            part,
            total,
            ..Header::default()
        };
        Outgoing::new(TAG, &h.encode()).ok()
    }
    pub fn sent(&mut self) {
        if self.confirm.take().is_none() {
            self.answer = None;
        }
    }
}
/// A name that an app wrote, between quotation marks. Nothing in it may steer the line or
/// look like the end of the quotation.
pub(crate) fn quote(name: &str, out: &mut impl core::fmt::Write) {
    let _ = out.write_char('“');
    for c in name.chars() {
        let steers = c.is_control()
            || matches!(c, '\u{a0}' | '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}'
                | '\u{201c}'..='\u{201f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}' | '\u{feff}');
        let _ = out.write_char(if steers { '?' } else { c });
    }
    let _ = out.write_char('”');
}
