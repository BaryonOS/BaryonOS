//! Starting an app that ended, for init. Only a request of the compositor starts one:
//! an app that stops by itself never starts by itself.
use crate::{
    app_exit::{OPEN_ANSWER, OPEN_REQUEST},
    apps::MAX_APPS,
};

/// At most this many starts of one app within `WINDOW_TICKS`.
pub const STARTS: usize = 3;
pub const WINDOW_TICKS: u64 = 60 * 100;
/// The kernel may need time to take the old process down. Then the start has failed.
pub const START_TICKS: u64 = 5 * 100;

const STARTED: u8 = 0;
const FAILED: u8 = 1;
const TOO_OFTEN: u8 = 2;

/// The slot of an open request, when it is the compositor that asks.
pub fn request(from_compositor: bool, payload: &[u8], apps: usize) -> Option<usize> {
    match *payload {
        [OPEN_REQUEST, slot] if from_compositor && usize::from(slot) < apps => {
            Some(usize::from(slot))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    asked: Option<u64>,
    owed: Option<u8>,
    /// The last starts, newest first.
    at: [Option<u64>; STARTS],
}
#[derive(Debug, Default)]
pub struct Starts {
    slots: [Slot; MAX_APPS],
    /// Whose turn it is: an app that has to wait holds up no other.
    turn: usize,
}
/// The answer `bytes` is out: a process that started gets its go now.
pub fn go(bytes: &[u8], send: impl FnOnce(usize) -> bool) {
    if let &[OPEN_ANSWER, slot, STARTED] = bytes {
        // Its queue is new and empty, so a refusal means that it has ended already.
        let _ = send(usize::from(slot));
    }
}
impl Starts {
    /// `may`: the app has ended and the session goes on.
    pub fn ask(&mut self, slot: usize, may: bool, now: u64) {
        let state = &mut self.slots[slot];
        if state.asked.is_some() {
            return;
        }
        let often = state.at[STARTS - 1].is_some_and(|at| now.saturating_sub(at) < WINDOW_TICKS);
        match (may, often) {
            (false, _) => state.owed = Some(FAILED),
            (true, true) => state.owed = Some(TOO_OFTEN),
            (true, false) => {
                state.owed = None;
                state.asked = Some(now);
            }
        }
    }
    /// The next app to start.
    pub fn due(&self) -> Option<usize> {
        (0..MAX_APPS)
            .map(|n| (self.turn + n) % MAX_APPS)
            .find(|&slot| self.slots[slot].asked.is_some())
    }
    /// The kernel cannot start it yet. After `START_TICKS` the start has failed.
    pub fn wait(&mut self, slot: usize, now: u64) {
        let late = self.slots[slot]
            .asked
            .is_some_and(|at| now.saturating_sub(at) >= START_TICKS);
        if late {
            self.finish(slot, None);
        }
        self.turn = slot + 1;
    }
    /// The start is over; `at` is its time when it worked.
    pub fn finish(&mut self, slot: usize, at: Option<u64>) {
        let state = &mut self.slots[slot];
        state.asked = None;
        state.owed = Some(if at.is_some() { STARTED } else { FAILED });
        if at.is_some() {
            state.at.rotate_right(1);
            state.at[0] = at;
        }
    }
    /// The compositor has not heard yet how the last request ended. News about the new
    /// process waits for it: in another order a dead process would look alive.
    pub fn owes(&self, slot: usize) -> bool {
        self.slots[slot].owed.is_some()
    }
    /// The display was replaced: its requests and their answers are void. The limit stays.
    pub fn clear(&mut self) {
        for slot in &mut self.slots {
            (slot.asked, slot.owed) = (None, None);
        }
    }
    /// Tries each answer once; a full queue is tried again later.
    pub fn send(&mut self, mut send: impl FnMut(&[u8]) -> bool) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot
                .owed
                .is_some_and(|outcome| send(&[OPEN_ANSWER, index as u8, outcome]))
            {
                slot.owed = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    fn answers(starts: &mut Starts) -> Vec<Vec<u8>> {
        let mut seen = Vec::new();
        starts.send(|bytes| {
            seen.push(bytes.to_vec());
            true
        });
        seen
    }

    #[test]
    fn only_the_compositor_asks_and_only_for_an_app() {
        assert_eq!(request(true, &[25, 1], 2), Some(1));
        assert_eq!(request(false, &[25, 1], 2), None);
        for wrong in [&[25, 2][..], &[25], &[25, 1, 0], &[22, 1], &[23, 1], &[]] {
            assert_eq!(request(true, wrong, 2), None);
        }
    }

    #[test]
    fn an_app_starts_once_for_each_request_and_the_answer_is_not_lost() {
        let mut starts = Starts::default();
        assert_eq!(starts.due(), None);
        starts.ask(1, true, 10);
        starts.ask(1, true, 11);
        starts.ask(1, false, 11);
        assert_eq!(starts.due(), Some(1));
        assert!(answers(&mut starts).is_empty());
        starts.finish(1, Some(12));
        assert_eq!(starts.due(), None);
        starts.send(|_| false);
        assert!(starts.owes(1) && !starts.owes(0));
        assert_eq!(answers(&mut starts), [[23, 1, 0]]);
        assert!(!starts.owes(1));
        assert!(answers(&mut starts).is_empty());
    }

    #[test]
    fn only_a_started_process_gets_its_go_and_only_with_the_answer() {
        let mut starts = Starts::default();
        starts.ask(0, false, 1);
        starts.ask(1, true, 1);
        starts.finish(1, Some(2));
        let mut gone = Vec::new();
        let mut pass = |full: bool| {
            starts.send(|bytes| {
                !full && {
                    go(bytes, |slot| {
                        gone.push(slot);
                        true
                    });
                    true
                }
            })
        };
        pass(true);
        pass(false);
        pass(false);
        assert_eq!(gone, [1]);
    }

    #[test]
    fn a_request_that_cannot_be_met_is_refused() {
        let mut starts = Starts::default();
        starts.ask(0, false, 10);
        assert_eq!(starts.due(), None);
        assert_eq!(answers(&mut starts), [[23, 0, 1]]);
        starts.ask(0, true, 20);
        starts.wait(0, 20 + START_TICKS - 1);
        assert_eq!(starts.due(), Some(0));
        starts.wait(0, 20 + START_TICKS);
        assert_eq!(starts.due(), None);
        assert_eq!(answers(&mut starts), [[23, 0, 1]]);
    }

    #[test]
    fn an_app_that_has_to_wait_holds_up_no_other() {
        let mut starts = Starts::default();
        starts.ask(0, true, 1);
        starts.ask(1, true, 1);
        starts.wait(0, 2);
        assert_eq!(starts.due(), Some(1));
        starts.finish(1, Some(3));
        assert_eq!(starts.due(), Some(0));
        starts.wait(0, 1 + START_TICKS);
        assert_eq!(starts.due(), None);
        assert_eq!(answers(&mut starts), [[23, 0, 1], [23, 1, 0]]);
    }

    #[test]
    fn a_fourth_start_within_a_minute_waits_for_the_person_and_the_time() {
        let mut starts = Starts::default();
        for at in [0, 100, 200] {
            starts.ask(0, true, at);
            starts.finish(0, Some(at));
        }
        answers(&mut starts);
        // A replaced display does not lift the limit, and each app has its own.
        starts.clear();
        starts.ask(1, true, 300);
        assert_eq!(starts.due(), Some(1));
        starts.finish(1, Some(300));
        starts.ask(0, true, WINDOW_TICKS - 1);
        assert_eq!(starts.due(), None);
        assert_eq!(answers(&mut starts), [[23, 0, 2], [23, 1, 0]]);
        // Nothing starts when the time passes, only when somebody asks again.
        assert_eq!(starts.due(), None);
        starts.ask(0, true, WINDOW_TICKS);
        assert_eq!(starts.due(), Some(0));
    }

    #[test]
    fn a_replaced_display_gets_no_answer_to_a_question_of_the_old_one() {
        let mut starts = Starts::default();
        starts.ask(0, true, 1);
        starts.ask(1, false, 1);
        starts.clear();
        assert_eq!(starts.due(), None);
        assert!(answers(&mut starts).is_empty());
    }
}
