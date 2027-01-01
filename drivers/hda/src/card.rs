//! The whole sound card for one caller: start, choose an output, play, notice a plug, stop.
//!
//! [`Card::tick`] does one small step and never waits. The caller calls it on every tick, and
//! again within the same tick as long as it has time left for it.
use crate::{
    codec::{Command, Kind, Map, Route},
    stream, Access, Budget, Controller, Counts, Error, Layout, Progress, Verb,
};

/// Time limits. The specification gives no total; these are choices.
const START_US: u64 = 1_000_000;
const ANSWER_US: u64 = 20_000;
const EXPLORE_US: u64 = 5_000_000;
const STOP_US: u64 = 100_000;
/// Between two looks at the plugs while sound plays.
const PLUG_US: u64 = 500_000;

/// Order of choice: what someone plugged in comes first.
const KINDS: [Kind; 3] = [Kind::Headphones, Kind::Line, Kind::Speaker];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// Looking for codecs and outputs.
    Starting,
    /// Ready for `open`.
    Closed,
    /// A plug went in or out while sound played, so the sound was ended. `open` chooses again. It is
    /// never moved by itself: private sound must not come out of a speaker.
    Replugged,
    /// Between `open` and sound, or between `close` and silence.
    Busy,
    /// `submit` takes sound. Headphones are only named when the codec sees their plug.
    Open(Kind),
    /// Nothing can be heard: no codec has an output, or the outputs refused their settings, or the
    /// one with a plug in it did. `open` can try again when there is an output.
    NoOutput,
    /// After `stop`: the controller no longer reaches memory. A card that never had a `tick` stays
    /// as the firmware left it.
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Job {
    New,
    Start,
    /// Questions for the map of this codec.
    Explore,
    /// The way to each kind of output. One in a tick: a strange codec makes it slow.
    Route(usize),
    Closed,
    /// Plug state of each kind before the choice.
    Sense(usize),
    /// Commands of the route by number.
    Connect(usize),
    Prepare,
    /// Closed while the stream was being made ready.
    Cancel,
    Unmute(usize),
    /// This output does not work; another one comes when its stream is off.
    Drop,
    Open,
    Mute(usize),
    End,
    NoOutput,
    Stop,
    Stopped,
}

pub struct Card<A: Access> {
    controller: Controller<A>,
    job: Job,
    /// A command is under way, and whether `close` left it behind: then its answer is too old.
    asked: bool,
    stale: bool,
    replugged: bool,
    map: Map,
    codec: u8,
    explore_until: Option<u64>,
    routes: [Option<Route>; KINDS.len()],
    plugged: [bool; KINDS.len()],
    /// Outputs that did not keep a setting since `open`.
    refused: [bool; KINDS.len()],
    chosen: usize,
    sensed: u64,
    /// Which plug is asked while sound plays.
    watch: usize,
}

fn budget(time: u64) -> Budget {
    Budget {
        timeout_us: time,
        max_polls: u32::MAX,
    }
}

impl<A: Access> Card<A> {
    pub fn new(access: A, layout: Layout, generation: u64) -> Self {
        Self {
            controller: Controller::new(access, layout, generation),
            job: Job::New,
            asked: false,
            stale: false,
            replugged: false,
            map: Map::new(),
            codec: 0,
            explore_until: None,
            routes: [None; KINDS.len()],
            plugged: [false; KINDS.len()],
            refused: [false; KINDS.len()],
            chosen: 0,
            sensed: 0,
            watch: 0,
        }
    }
    pub fn status(&self) -> Status {
        match self.job {
            Job::New | Job::Start | Job::Explore | Job::Route(_) => Status::Starting,
            Job::Closed if self.replugged => Status::Replugged,
            Job::Closed => Status::Closed,
            Job::Open => Status::Open(self.kind()),
            Job::NoOutput => Status::NoOutput,
            Job::Stopped => Status::Stopped,
            _ => Status::Busy,
        }
    }
    /// Without a plug that is seen there, it could also be a speaker.
    fn kind(&self) -> Kind {
        match self.routes[self.chosen] {
            Some(route) if route.kind == Kind::Headphones && !self.plugged[self.chosen] => {
                Kind::Line
            }
            Some(route) => route.kind,
            None => Kind::Line,
        }
    }
    pub fn counts(&self) -> Counts {
        self.controller.counts()
    }
    pub fn queued(&self) -> u32 {
        self.controller.queued()
    }

    /// Chooses an output and makes it ready. `tick` until `Open`.
    pub fn open(&mut self) -> Result<(), Error> {
        let outputs = self.routes.iter().any(Option::is_some);
        if self.job != Job::Closed && !(self.job == Job::NoOutput && outputs) {
            return Err(Error::State);
        }
        self.replugged = false;
        self.refused = [false; KINDS.len()];
        self.job = Job::Sense(0);
        Ok(())
    }
    /// One period; false when it must be given again later.
    pub fn submit(&mut self, frame: impl FnMut(usize) -> u32) -> Result<bool, Error> {
        if self.job != Job::Open {
            return Err(Error::State);
        }
        self.controller.submit(frame)
    }
    /// Silence at once; what waits is dropped. `tick` until `Closed`, or it is still `NoOutput`.
    pub fn close(&mut self) -> Result<(), Error> {
        match self.job {
            // A reset of the stream must end first.
            Job::Prepare => self.job = Job::Cancel,
            Job::Open | Job::Unmute(_) => {
                self.stale |= self.asked;
                self.controller.close_stream()?;
                self.job = Job::Mute(0);
            }
            // Nothing sounds yet, and the next `open` sets everything again.
            Job::Sense(_) | Job::Connect(_) => {
                self.stale |= self.asked;
                self.job = Job::Closed;
            }
            Job::Drop => self.job = Job::Mute(0),
            Job::Closed | Job::Cancel | Job::Mute(_) | Job::End | Job::NoOutput => {}
            _ => return Err(Error::State),
        }
        Ok(())
    }
    /// Ends everything, in any state and also after an error. `tick` until `Stopped`.
    pub fn stop(&mut self) -> Result<(), Error> {
        if matches!(self.job, Job::New | Job::Stopped) {
            self.job = Job::Stopped;
            return Ok(());
        }
        self.job = Job::Stop;
        self.controller.stop(budget(STOP_US))
    }

    /// One step. An error is final, except that `stop` must still follow.
    pub fn tick(&mut self) -> Result<Status, Error> {
        if matches!(self.job, Job::Stopped | Job::NoOutput) {
            return Ok(self.status());
        }
        if self.job == Job::Stop {
            if self.controller.poll()? == Progress::Stopped {
                self.job = Job::Stopped;
            }
            return Ok(self.status());
        }
        // The answer of one question and the next question, so that a codec costs one tick for each.
        let asked = self.asked;
        self.step()?;
        if asked && !self.asked {
            self.step()?;
        }
        Ok(self.status())
    }
    fn step(&mut self) -> Result<(), Error> {
        let ready = self.controller.stream_poll()?;
        match self.job {
            Job::New => {
                self.job = Job::Start;
                self.controller.start(budget(START_US))?;
            }
            Job::Start => {
                if let Progress::Ready { .. } = self.controller.poll()? {
                    self.job = Job::Explore;
                    self.next_codec(0);
                }
            }
            Job::Explore => self.explore()?,
            Job::Route(at) => match KINDS.get(at) {
                Some(&kind) => {
                    self.routes[at] = self.map.route(kind);
                    self.job = Job::Route(at + 1);
                }
                None if self.routes.iter().any(Option::is_some) => self.job = Job::Closed,
                None => {
                    self.job = Job::Explore;
                    self.next_codec(self.codec + 1);
                }
            },
            Job::Sense(at) => self.sense(at)?,
            Job::Connect(at) => {
                let commands = self.route().and_then(|route| {
                    let commands = self.map.silence(route).chain(self.map.connect(route));
                    { commands }.nth(at)
                });
                match self.run(commands)? {
                    Step::Pending => {}
                    Step::Next => self.job = Job::Connect(at + 1),
                    Step::End => {
                        self.controller.open_stream()?;
                        self.job = Job::Prepare;
                    }
                    Step::Refused => self.refuse(),
                }
            }
            Job::Prepare if ready => self.job = Job::Unmute(0),
            Job::Cancel if ready => {
                self.controller.close_stream()?;
                self.job = Job::Mute(0);
            }
            Job::Unmute(at) => {
                let command = self
                    .route()
                    .and_then(|route| self.map.switch(route, Some(stream::TAG)).nth(at));
                match self.run(command)? {
                    Step::Pending => {}
                    Step::Next => self.job = Job::Unmute(at + 1),
                    Step::End => {
                        self.sensed = self.clock()?;
                        self.job = Job::Open;
                    }
                    Step::Refused => {
                        self.controller.close_stream()?;
                        self.job = Job::Drop;
                    }
                }
            }
            Job::Drop if self.controller.stream.is_off() => self.refuse(),
            Job::Open => self.watch()?,
            Job::Mute(at) => {
                let command = self
                    .route()
                    .and_then(|route| self.map.switch(route, None).nth(at));
                match self.run(command)? {
                    Step::Pending => {}
                    Step::Next => self.job = Job::Mute(at + 1),
                    Step::End => self.job = Job::End,
                    // It would sound on without our stream; only a stop is left.
                    Step::Refused => return Err(self.fail(Error::Response)),
                }
            }
            Job::End if self.controller.stream.is_off() => self.job = Job::Closed,
            _ => {}
        }
        Ok(())
    }

    fn clock(&mut self) -> Result<u64, Error> {
        let now = self.controller.clock();
        self.controller.record(now)
    }
    fn fail(&mut self, error: Error) -> Error {
        let _ = self.controller.record::<()>(Err(error));
        error
    }
    fn route(&self) -> Option<&Route> {
        self.routes[self.chosen].as_ref()
    }

    /// The first codec from this address on, or no output at all.
    fn next_codec(&mut self, from: u8) {
        match (from..15).find(|codec| self.controller.codecs() >> codec & 1 != 0) {
            Some(codec) => {
                self.codec = codec;
                self.map.reset();
                self.explore_until = None;
            }
            None => self.job = Job::NoOutput,
        }
    }
    fn explore(&mut self) -> Result<(), Error> {
        let now = self.clock()?;
        let until = *self
            .explore_until
            .get_or_insert(now.saturating_add(EXPLORE_US));
        if !self.asked && now > until {
            self.next_codec(self.codec + 1);
            return Ok(());
        }
        let Some((node, verb)) = self.map.question() else {
            self.job = Job::Route(0);
            return Ok(());
        };
        match self.ask(node, verb)? {
            Answer::Pending => {}
            Answer::Value(value) => self.map.answer(value),
            Answer::Silent => self.next_codec(self.codec + 1),
        }
        Ok(())
    }

    fn sense(&mut self, at: usize) -> Result<(), Error> {
        let Some(route) = self.routes.get(at) else {
            self.choose();
            return Ok(());
        };
        if let Some(route) = route.filter(|route| route.detects) {
            match self.ask(route.pin(), Verb::PinSense)? {
                Answer::Pending => return Ok(()),
                Answer::Value(value) => self.plugged[at] = value >> 31 != 0,
                Answer::Silent => return Err(self.fail(Error::Response)),
            }
        } else {
            self.plugged[at] = false;
        }
        self.job = Job::Sense(at + 1);
        Ok(())
    }
    fn choose(&mut self) {
        let works = |&at: &usize| self.routes[at].is_some() && !self.refused[at];
        // Who plugged headphones in does not expect another output, also when they do not work.
        // Without a plug anything will do: a plug that is not reported still gives sound.
        let choice = match self.plugged.iter().position(|&plugged| plugged) {
            Some(first) => Some(first).filter(works),
            None => [2, 1, 0].into_iter().find(works),
        };
        self.job = match choice {
            Some(chosen) => {
                self.chosen = chosen;
                Job::Connect(0)
            }
            None => Job::NoOutput,
        };
    }
    /// A codec that does not keep a setting for this output may have another one.
    fn refuse(&mut self) {
        self.refused[self.chosen] = true;
        self.choose();
    }

    /// While sound plays: one plug after the other, twice a second.
    fn watch(&mut self) -> Result<(), Error> {
        let now = self.clock()?;
        if !self.asked && self.watch == 0 && now.saturating_sub(self.sensed) < PLUG_US {
            return Ok(());
        }
        let Some(route) = self.routes.get(self.watch) else {
            self.watch = 0;
            self.sensed = now;
            return Ok(());
        };
        if let Some(route) = route.filter(|route| route.detects) {
            match self.ask(route.pin(), Verb::PinSense)? {
                Answer::Pending => return Ok(()),
                Answer::Value(value) if value >> 31 != u32::from(self.plugged[self.watch]) => {
                    self.replugged = true;
                    self.watch = 0;
                    return self.close();
                }
                Answer::Value(_) => {}
                Answer::Silent => return Err(self.fail(Error::Response)),
            }
        }
        self.watch += 1;
        Ok(())
    }

    fn run(&mut self, command: Option<Command>) -> Result<Step, Error> {
        let Some(command) = command else {
            return Ok(Step::End);
        };
        Ok(match self.ask(command.node, command.verb)? {
            Answer::Pending => Step::Pending,
            Answer::Silent => return Err(self.fail(Error::Response)),
            Answer::Value(value) => match command.expect {
                Some((mask, expected)) if value & mask != expected => Step::Refused,
                _ => Step::Next,
            },
        })
    }
    /// Sends the command of this step once, and gives its answer when it is there. A command that
    /// `close` left behind is ended first.
    fn ask(&mut self, node: u8, verb: Verb) -> Result<Answer, Error> {
        if !self.asked {
            self.controller
                .command(self.codec, node, verb, budget(ANSWER_US))?;
            self.asked = true;
        }
        let answer = match self.controller.poll()? {
            Progress::Response(value) => Answer::Value(value),
            Progress::Silent => Answer::Silent,
            _ => return Ok(Answer::Pending),
        };
        self.asked = false;
        Ok(match answer {
            // No answer at all stays an error: the controller sends this codec nothing more.
            Answer::Value(_) if core::mem::take(&mut self.stale) => Answer::Pending,
            answer => answer,
        })
    }
}

enum Answer {
    Pending,
    Value(u32),
    Silent,
}
enum Step {
    Pending,
    Next,
    End,
    Refused,
}
