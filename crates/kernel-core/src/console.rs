//! ADR-SECRET-ENTRY-20261231: who has the screen and the keyboard. Pure, so the host tests
//! it. The kernel does the work that belongs to a change: discard input and the unfinished
//! picture, and blank the screen. That a change is one step rests on one processor that
//! holds KERNEL with interrupts off.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The process that asks for every secret.
    Entry,
    Desktop,
}

/// The two input processes, in the order in which a key passes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Source,
    Policy,
}

/// How long the input processes may take to erase what they hold, in kernel ticks.
pub const CLEAN_TICKS: u64 = 200;

/// One console. Each change gives it a new number; what belongs to an older one counts no
/// more. There is no side for "nobody": without ENTRY the screen stays blank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Console {
    side: Side,
    number: u64,
    /// The tick of the change.
    since: u64,
    /// ENTRY runs. Without it no session opens.
    entry: bool,
    /// This input process erased everything from before this number.
    source: bool,
    policy: bool,
    /// The kernel overwrote the whole screen since this number.
    blank: bool,
    /// Ctrl+Alt+Delete came, and no lock followed yet.
    attention: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The session may not open: ENTRY does not run, or a lock was asked.
    Entry,
    /// No number is left. The kernel stops the machine: an old number may never count again.
    Exhausted,
}

impl Console {
    pub const fn new() -> Self {
        Self {
            side: Side::Entry,
            number: 1,
            since: 0,
            entry: false,
            source: false,
            policy: false,
            blank: false,
            attention: false,
        }
    }
    pub const fn side(&self) -> Side {
        self.side
    }
    pub const fn number(&self) -> u64 {
        self.number
    }
    /// What the processes may know: `nieuw_os_sdk_runtime::console::Console`.
    pub const fn word(&self) -> u64 {
        self.number << 3
            | matches!(self.side, Side::Entry) as u64
            | (self.source as u64) << 1
            | ((self.policy && self.blank) as u64) << 2
    }
    fn change(&mut self, side: Side, now: u64) -> Result<(), Refused> {
        // First, so that a refusal leaves nobody with the input or the picture of before.
        (self.source, self.policy, self.blank) = (false, false, false);
        self.side = Side::Entry;
        self.number = self.number.checked_add(1).ok_or(Refused::Exhausted)?;
        self.since = now;
        self.side = side;
        Ok(())
    }
    /// Only in the kernel step that opens a session. Nothing else gives it to the desktop.
    pub fn session_opened(&mut self, now: u64) -> Result<(), Refused> {
        if !self.entry || self.attention {
            return Err(Refused::Entry);
        }
        self.change(Side::Desktop, now)
    }
    /// At a lock, at the end of a session, and when the desktop or an input process ends or
    /// starts again.
    pub fn take_back(&mut self, now: u64) -> Result<(), Refused> {
        self.attention = false;
        self.change(Side::Entry, now)
    }
    /// ENTRY started or ended. This alone does not move the console from the desktop. The kernel
    /// also calls `take_back` when ENTRY ends, because the group ends together.
    pub fn entry_runs(&mut self, runs: bool, now: u64) -> Result<(), Refused> {
        self.entry = runs;
        match self.side {
            Side::Entry => self.change(Side::Entry, now),
            Side::Desktop => Ok(()),
        }
    }
    /// An input process says up to which number it is clean. An answer for an older number
    /// came too late, one for a later number is a lie, and that of the second process says
    /// nothing while the first can still send it a key. All of these change nothing.
    pub fn cleaned(&mut self, input: Input, number: u64) {
        if number == self.number {
            match input {
                Input::Source => self.source = true,
                Input::Policy => self.policy |= self.source,
            }
        }
    }
    /// The input processes did not answer in time: their group starts again.
    pub fn overdue(&self, now: u64) -> bool {
        !self.policy && now.saturating_sub(self.since) > CLEAN_TICKS
    }
    /// The screen is slow memory, so the kernel blanks it in parts, and nobody draws before
    /// the last one.
    pub fn blanked(&mut self, number: u64) {
        self.blank |= number == self.number;
    }
    /// Ctrl+Alt+Delete. It also counts during a change to the desktop.
    pub fn ask_attention(&mut self) {
        self.attention |= self.side == Side::Desktop;
    }
    /// The kernel has to lock now. It stays so until the lock took the console back.
    pub const fn lock_due(&self) -> bool {
        self.attention
    }
    pub fn may_draw(&self, side: Side) -> bool {
        self.blank && side == self.side
    }
    /// Messages between an owner and the policy process, in both directions. The kernel asks
    /// this before it looks at the channel, or its state would tell the rhythm of typing.
    pub fn may_talk(&self, side: Side) -> bool {
        // As the word says it.
        self.policy && self.blank && side == self.side
    }
}
impl Default for Console {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{Desktop, Entry};

    fn running() -> Console {
        let mut c = Console::new();
        c.entry_runs(true, 0).unwrap();
        c
    }
    fn settle(c: &mut Console) {
        c.cleaned(Input::Source, c.number());
        c.cleaned(Input::Policy, c.number());
        c.blanked(c.number());
    }
    fn nothing(c: &Console) -> bool {
        [Entry, Desktop]
            .iter()
            .all(|side| !c.may_draw(*side) && !c.may_talk(*side))
    }

    #[test]
    fn it_starts_at_entry_and_only_a_session_gives_it_to_the_desktop() {
        let mut c = running();
        assert!(nothing(&c) && c.side() == Entry);
        settle(&mut c);
        assert!(c.may_draw(Entry) && c.may_talk(Entry));
        assert!(!c.may_draw(Desktop) && !c.may_talk(Desktop));
        c.take_back(1).unwrap();
        assert_eq!(c.side(), Entry);
        c.session_opened(2).unwrap();
        assert_eq!(c.side(), Desktop);
        settle(&mut c);
        assert!(c.may_draw(Desktop) && c.may_talk(Desktop));
        assert!(!c.may_draw(Entry) && !c.may_talk(Entry));
    }

    #[test]
    fn after_every_change_nobody_has_anything_until_all_answers_for_it_are_there() {
        const EVENTS: usize = 8;
        // Every order of five events, from every state that they reach.
        for order in 0..EVENTS.pow(5) {
            let mut c = running();
            for step in 0..5 {
                let before = c;
                let result = match order / EVENTS.pow(step) % EVENTS {
                    0 => c.session_opened(0),
                    1 => c.take_back(0),
                    2 => c.entry_runs(false, 0),
                    3 => c.entry_runs(true, 0),
                    4 => {
                        c.cleaned(Input::Source, c.number());
                        Ok(())
                    }
                    5 => {
                        c.cleaned(Input::Policy, c.number());
                        Ok(())
                    }
                    6 => {
                        c.ask_attention();
                        Ok(())
                    }
                    _ => {
                        c.blanked(c.number());
                        Ok(())
                    }
                };
                if c.number() == before.number() {
                    assert_eq!(c.side(), before.side());
                    if result.is_err() {
                        assert_eq!(c, before);
                    }
                } else {
                    assert_eq!(c.number(), before.number() + 1);
                    assert!(nothing(&c));
                    let fresh = c;
                    for input in [Input::Source, Input::Policy] {
                        c.cleaned(input, before.number());
                    }
                    c.blanked(before.number());
                    assert_eq!(c, fresh);
                }
                // The desktop never gets it otherwise.
                if c.side() == Desktop && before.side() == Entry {
                    assert!(
                        before.entry && result.is_ok() && order / EVENTS.pow(step) % EVENTS == 0
                    );
                }
                assert!(!c.may_talk(Entry) || !c.may_talk(Desktop));
                assert!(!c.may_draw(Entry) || !c.may_draw(Desktop));
                assert!(!c.policy || c.source);
            }
        }
    }

    #[test]
    fn a_late_a_false_or_an_early_answer_opens_nothing() {
        let mut c = running();
        c.session_opened(0).unwrap();
        for wrong in [0, c.number() - 1, c.number() + 1, u64::MAX] {
            c.cleaned(Input::Source, wrong);
            c.cleaned(Input::Policy, wrong);
            c.blanked(wrong);
            assert!(nothing(&c));
        }
        // POLICY is not clean while SOURCE can still send it a key.
        c.cleaned(Input::Policy, c.number());
        c.cleaned(Input::Source, c.number());
        assert!(nothing(&c));
        c.cleaned(Input::Policy, c.number());
        assert!(!c.may_talk(Desktop) && c.word() & 4 == 0);
        c.blanked(c.number());
        assert!(c.may_talk(Desktop) && c.word() & 4 != 0);
    }

    #[test]
    fn input_processes_that_do_not_answer_are_overdue() {
        let mut c = running();
        c.take_back(1000).unwrap();
        assert!(!c.overdue(1000 + CLEAN_TICKS) && c.overdue(1001 + CLEAN_TICKS));
        c.cleaned(Input::Source, c.number());
        assert!(c.overdue(1001 + CLEAN_TICKS));
        c.cleaned(Input::Policy, c.number());
        assert!(!c.overdue(u64::MAX));
    }

    #[test]
    fn no_session_opens_without_entry() {
        let mut c = Console::new();
        assert_eq!(c.session_opened(0), Err(Refused::Entry));
        c.entry_runs(true, 0).unwrap();
        c.session_opened(0).unwrap();
        settle(&mut c);
        // Its end alone does not move the console; the kernel takes it back.
        c.entry_runs(false, 0).unwrap();
        assert!(c.may_draw(Desktop) && c.may_talk(Desktop));
        c.take_back(0).unwrap();
        assert_eq!(c.session_opened(0), Err(Refused::Entry));
        assert_eq!(c.side(), Entry);
    }

    #[test]
    fn ctrl_alt_delete_during_a_change_is_not_lost() {
        let mut c = running();
        c.ask_attention();
        assert!(!c.lock_due(), "ENTRY has the console already");
        c.session_opened(0).unwrap();
        c.ask_attention();
        settle(&mut c);
        assert!(c.lock_due());
        assert_eq!(c.session_opened(0), Err(Refused::Entry));
        assert!(c.lock_due());
        c.take_back(0).unwrap();
        assert!(!c.lock_due() && c.side() == Entry);
        c.session_opened(0).unwrap();
        assert!(!c.lock_due());
    }

    #[test]
    fn without_a_number_nobody_gets_anything() {
        for change in [Console::session_opened, Console::take_back] {
            let mut c = running();
            c.session_opened(0).unwrap();
            c.number = u64::MAX;
            settle(&mut c);
            assert_eq!(change(&mut c, 0), Err(Refused::Exhausted));
            assert!(c.side() == Entry && nothing(&c));
        }
    }
}
