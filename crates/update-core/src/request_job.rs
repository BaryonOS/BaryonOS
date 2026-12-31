//! How the kernel writes the request for a recovery start (issue #1832, D1), pure so the
//! host tests it. The sign-in service starts it with a call without arguments; every
//! place and every byte comes from here. The kernel only moves the steps to the disk and
//! gives their results back.
use crate::{recovery_request, Header, RECOVERY_REQUEST, REQUEST_SECTORS, SECTOR};

pub const BLOCK: usize = REQUEST_SECTORS as usize * SECTOR;

/// Result codes of the call, with the values of `capability_core::Error`.
pub const ASKED: i64 = 0;
pub const AGAIN: i64 = -8;
pub const FAILED: i64 = -9;

/// How long one step may wait for a free disk, in ticks of 10 ms. The computer does not
/// stop while it does. A step that the disk has is under the limits of every request.
pub const WAIT: u64 = 1_000;
/// Nobody collected the result by then, so a new question looks at the disk again.
pub const FORGET: u64 = 2_000;
/// How many questions one start of the computer takes. The computer does not stop during a
/// question, so without a limit a sign-in service that keeps asking could keep it on.
pub const QUESTIONS: u8 = 8;
/// The volume service gets the free disk before the next step.
const GAP: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Sector 0 of the store.
    Header,
    /// The whole block, before anything is written.
    Look,
    Write,
    Flush,
    /// The whole block again.
    Check,
}

impl Step {
    /// First sector within the store and number of sectors; 0 of them is a flush.
    pub const fn sectors(self) -> (u32, u32) {
        match self {
            Self::Header => (crate::HEADER_SECTOR, 1),
            Self::Look | Self::Write | Self::Check => (RECOVERY_REQUEST, REQUEST_SECTORS),
            Self::Flush => (0, 0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Wants(Step),
    Runs(Step),
    Done(bool),
}

#[derive(Debug)]
pub struct Job {
    state: State,
    /// The one write of this start was given to the disk. It is never taken back: after a
    /// lost answer nobody knows whether the disk has it.
    wrote: bool,
    generation: u64,
    questions: u8,
    /// When the state changed, except by the start of a step. So no limit counts the time
    /// that the disk works on a step.
    since: u64,
}

impl Job {
    pub const fn new() -> Self {
        Self {
            state: State::Idle,
            wrote: false,
            generation: 0,
            questions: 0,
            since: 0,
        }
    }

    /// The call. It starts the job, and a later one collects its result once. When the
    /// computer is `stopping`, a job that runs may end but no other one starts.
    pub fn call(&mut self, now: u64, stopping: bool) -> i64 {
        if matches!(self.state, State::Done(_)) && now > self.since.saturating_add(FORGET) {
            self.state = State::Idle;
        }
        match self.state {
            State::Idle if stopping || self.questions == QUESTIONS => FAILED,
            State::Idle => {
                self.questions += 1;
                self.since = now;
                self.state = State::Wants(Step::Header);
                AGAIN
            }
            State::Wants(_) | State::Runs(_) => AGAIN,
            State::Done(asked) => {
                self.state = State::Idle;
                if asked {
                    ASKED
                } else {
                    FAILED
                }
            }
        }
    }

    /// The step that waits for the disk. One that waited too long ends the job.
    pub fn next(&mut self, now: u64) -> Option<Step> {
        let State::Wants(step) = self.state else {
            return None;
        };
        if now > self.since.saturating_add(WAIT) {
            self.fail(now);
            return None;
        }
        (now >= self.since.saturating_add(GAP)).then_some(step)
    }

    /// The step that the disk has now.
    pub fn runs(&self) -> Option<Step> {
        match self.state {
            State::Runs(step) => Some(step),
            _ => None,
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.state, State::Wants(_) | State::Runs(_))
    }

    /// The disk has the step of [`Self::next`].
    pub fn sent(&mut self) {
        if let State::Wants(step) = self.state {
            self.wrote |= step == Step::Write;
            self.state = State::Runs(step);
        }
    }

    /// The disk or its record allows no further step.
    pub fn fail(&mut self, now: u64) {
        if self.active() {
            self.since = now;
            self.state = State::Done(false);
        }
    }

    /// What to write, and what the block has to hold afterwards.
    pub fn block(&self) -> [u8; BLOCK] {
        let mut block = [0; BLOCK];
        block[..SECTOR].copy_from_slice(&recovery_request::encode(self.generation));
        block
    }

    /// The disk completed the step that runs. `data` are the bytes that it read.
    pub fn finished(&mut self, data: &[u8], now: u64) {
        let State::Runs(step) = self.state else {
            return;
        };
        self.since = now;
        self.state = match step {
            Step::Header => {
                let header = data.try_into().ok().and_then(|b| Header::decode(b).ok());
                match header.map_or(0, |header| header.generation) {
                    0 => State::Done(false),
                    generation => {
                        self.generation = generation;
                        State::Wants(Step::Look)
                    }
                }
            }
            // Also when it is there already: it can come from a write without a flush.
            Step::Look if data == self.block() => State::Wants(Step::Flush),
            Step::Look if self.wrote => State::Done(false),
            Step::Look => State::Wants(Step::Write),
            Step::Write => State::Wants(Step::Flush),
            Step::Flush => State::Wants(Step::Check),
            Step::Check => State::Done(data == self.block()),
        };
    }
}

impl Default for Job {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Header as StoreHeader, *};
    use std::vec::Vec;
    use Step::*;

    /// A store of which only the header and the request are looked at.
    struct Disk {
        header: [u8; SECTOR],
        block: [u8; BLOCK],
        steps: Vec<Step>,
        now: u64,
        /// How long the disk works on a step.
        takes: u64,
        /// The step that fails, and whether the disk did it all the same.
        fails: Option<(Step, bool)>,
    }
    impl Disk {
        fn new(generation: u64) -> Self {
            let header = StoreHeader {
                active: 0,
                generation,
            };
            Self {
                header: header.encode(),
                block: [0; BLOCK],
                steps: Vec::new(),
                now: 0,
                takes: 1,
                fails: None,
            }
        }
        /// One call and everything that follows from it.
        fn ask(&mut self, job: &mut Job) -> i64 {
            self.steps.clear();
            assert_eq!(job.call(self.now, false), AGAIN);
            while job.active() {
                assert_eq!(job.next(self.now), None);
                self.now += GAP;
                let step = job.next(self.now).unwrap();
                assert_eq!(job.call(self.now, false), AGAIN);
                self.steps.push(step);
                job.sent();
                self.now += self.takes;
                assert_eq!(
                    (job.next(self.now), job.call(self.now, false)),
                    (None, AGAIN)
                );
                let fails = self.fails.filter(|(at, _)| *at == step);
                if step == Write && fails.is_none_or(|(_, done)| done) {
                    self.block = job.block();
                }
                match (fails, step) {
                    (Some(_), _) => job.fail(self.now),
                    (None, Header) => job.finished(&self.header, self.now),
                    (None, Look | Check) => job.finished(&self.block, self.now),
                    (None, Write | Flush) => job.finished(&[], self.now),
                }
            }
            job.call(self.now, false)
        }
    }

    #[test]
    fn a_request_is_written_once_and_read_back() {
        let (mut disk, mut job) = (Disk::new(7), Job::new());
        assert_eq!(disk.ask(&mut job), ASKED);
        assert_eq!(disk.steps, [Header, Look, Write, Flush, Check]);
        assert_eq!(disk.block[..SECTOR], recovery_request::encode(7));
        assert!(disk.block[SECTOR..].iter().all(|byte| *byte == 0));
        // Asked again, also by a service that started again: no second write.
        for _ in 0..2 {
            assert_eq!(disk.ask(&mut job), ASKED);
            assert_eq!(disk.steps, [Header, Look, Flush, Check]);
        }
        // Somebody took it away: this start writes no second one.
        disk.block = [0; BLOCK];
        assert_eq!(disk.ask(&mut job), FAILED);
        assert_eq!(disk.steps, [Header, Look]);
        // Another start finds its own block or replaces what is there.
        disk.block[4095] = 1;
        assert_eq!(disk.ask(&mut Job::new()), ASKED);
        assert_eq!(disk.steps, [Header, Look, Write, Flush, Check]);
    }

    #[test]
    fn an_old_result_answers_nobody() {
        for (age, answer) in [(FORGET, FAILED), (FORGET + 1, AGAIN)] {
            let mut job = Job::new();
            job.call(5, false);
            job.fail(10);
            assert_eq!(job.call(10 + age, false), answer);
        }
    }

    #[test]
    fn a_computer_that_stops_takes_no_new_question() {
        let mut job = Job::new();
        assert_eq!((job.call(0, true), job.active()), (FAILED, false));
        // One that runs may end, and its answer still arrives, once.
        assert_eq!(job.call(1, false), AGAIN);
        assert_eq!((job.call(2, true), job.active()), (AGAIN, true));
        job.state = State::Done(true);
        assert_eq!(job.call(3, true), ASKED);
        assert_eq!((job.call(4, true), job.active()), (FAILED, false));
        // Also when nobody came for the answer in time.
        job.state = State::Done(true);
        assert_eq!(job.call(4 + 2 * FORGET, true), FAILED);
        assert!(!job.active());
    }

    #[test]
    fn who_keeps_asking_does_not_keep_the_computer_on() {
        let (mut disk, mut job) = (Disk::new(7), Job::new());
        for _ in 0..QUESTIONS {
            assert_eq!(disk.ask(&mut job), ASKED);
        }
        for _ in 0..3 {
            assert_eq!((job.call(disk.now, false), job.active()), (FAILED, false));
        }
    }

    #[test]
    fn a_disk_that_is_never_free_ends_the_job() {
        let mut job = Job::new();
        job.call(10, false);
        assert_eq!(job.next(10 + WAIT), Some(Header));
        assert_eq!((job.next(11 + WAIT), job.active()), (None, false));
        assert_eq!(job.call(11 + WAIT, false), FAILED);
    }

    #[test]
    fn a_slow_disk_still_gives_its_answer() {
        let (mut disk, mut job) = (Disk::new(7), Job::new());
        disk.takes = 2 * FORGET;
        assert_eq!(disk.ask(&mut job), ASKED);
        disk.fails = Some((Flush, true));
        assert_eq!(disk.ask(&mut job), FAILED);
    }

    #[test]
    fn a_header_that_is_not_exact_writes_nothing() {
        let mut damaged = Disk::new(7);
        damaged.header[8] ^= 1;
        let mut lost = Disk::new(7);
        lost.header = [0; SECTOR];
        for mut disk in [Disk::new(0), damaged, lost] {
            let mut job = Job::new();
            assert_eq!(disk.ask(&mut job), FAILED);
            assert_eq!(disk.steps, [Header]);
            assert!(!job.wrote);
        }
    }

    #[test]
    fn a_disk_that_fails_never_gives_a_yes_or_a_second_write() {
        for step in [Header, Look, Write, Flush, Check] {
            for done in [false, true] {
                let (mut disk, mut job) = (Disk::new(7), Job::new());
                disk.fails = Some((step, done));
                assert_eq!(disk.ask(&mut job), FAILED, "{step:?}");
                assert_eq!(disk.steps.last(), Some(&step));
                // The disk works again. A write whose answer was lost is only looked for.
                disk.fails = None;
                let written = matches!(step, Write | Flush | Check);
                let there = !written || step != Write || done;
                assert_eq!(disk.ask(&mut job), if there { ASKED } else { FAILED });
                assert_eq!(disk.steps.contains(&Write), !written, "{step:?} {done}");
            }
        }
    }

    #[test]
    fn a_read_that_brings_something_else_is_no_yes() {
        let mut job = Job::new();
        job.call(0, false);
        for (now, (step, data)) in [
            (Header, &Disk::new(7).header[..]),
            (Look, &[0; BLOCK][..]),
            (Write, &[]),
            (Flush, &[]),
        ]
        .into_iter()
        .enumerate()
        {
            let now = (now as u64 + 1) * GAP;
            assert_eq!(job.next(now), Some(step));
            job.sent();
            job.finished(data, now);
        }
        job.sent();
        // Only the first sector: the rest of the block is unknown.
        let block = job.block();
        job.finished(&block[..SECTOR], 9);
        assert_eq!(job.call(9, false), FAILED);
    }
}
