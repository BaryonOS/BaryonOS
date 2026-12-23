//! One finger's gestures from routed touch. Runs separately in each recipient;
//! it sees only contacts that the router already gave to that recipient.
//!
//! A second finger never completes a tap, hold or swipe, so a resting palm or a
//! pinch cannot press anything. Recipients that need more fingers read the
//! touches themselves. Every gesture needs a pointer or keyboard equivalent.
use crate::{
    touch::{Phase, Touch, MAX_CONTACTS},
    Error,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

/// Area and band of the display. Only the shell has edges; an app has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edges {
    pub width: u32,
    pub height: u32,
    /// The same band as the router.
    pub band: u32,
    /// Inward distance at release that completes the swipe.
    pub commit: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Movement in pixels that still counts as holding still.
    pub slop: u32,
    /// Hold time of a long press. A person may need a longer one.
    pub hold_ms: u64,
    pub edges: Option<Edges>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Tap {
        x: u32,
        y: u32,
    },
    LongPress {
        x: u32,
        y: u32,
    },
    /// Finger movement since the last report; content follows the finger.
    Scroll {
        dx: i32,
        dy: i32,
    },
    /// The release can carry the last movement.
    ScrollEnd {
        dx: i32,
        dy: i32,
    },
    /// Progress to show before the release. Moving back lowers `travel`. A quick
    /// flick can end without any.
    EdgeSwipe {
        edge: Edge,
        travel: u32,
    },
    EdgeSwipeEnd {
        edge: Edge,
        completed: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    /// Down and still within the slop.
    Pending {
        since: u64,
    },
    Scroll,
    Swipe(Edge),
    /// Nothing more until every finger is up.
    Done,
}

#[derive(Clone, Debug)]
pub struct Recognizer {
    config: Config,
    state: State,
    down: u16,
    start: (u32, u32),
    last: (u32, u32),
}

impl Recognizer {
    pub fn new(config: Config) -> Result<Self, Error> {
        let edges = config.edges.is_none_or(|e| {
            e.band != 0 && e.band <= e.width.min(e.height) / 4 && e.commit > config.slop
        });
        if config.slop == 0 || config.hold_ms == 0 || !edges {
            return Err(Error::Configuration);
        }
        Ok(Self {
            config,
            state: State::Idle,
            down: 0,
            start: (0, 0),
            last: (0, 0),
        })
    }

    /// The router or queue cancelled everything: undo a shown swipe or scroll.
    pub fn cancel(&mut self) -> Option<Gesture> {
        self.down = 0;
        let end = self.interrupt();
        self.state = State::Idle;
        end
    }

    /// Time when `tick` completes a long press, for the recipient's timer.
    pub fn deadline(&self) -> Option<u64> {
        match self.state {
            State::Pending { since } => Some(since.saturating_add(self.config.hold_ms)),
            _ => None,
        }
    }

    /// `now_ms` is on the clock of the touches. Feed every waiting touch first:
    /// a release that is still queued must not become a long press.
    pub fn tick(&mut self, now_ms: u64) -> Option<Gesture> {
        if self.deadline().is_none_or(|deadline| now_ms < deadline) {
            return None;
        }
        self.state = State::Done;
        let (x, y) = self.start;
        Some(Gesture::LongPress { x, y })
    }

    pub fn feed(&mut self, touch: Touch) -> Option<Gesture> {
        if usize::from(touch.contact) >= MAX_CONTACTS {
            return None;
        }
        let bit = 1u16 << touch.contact;
        if touch.phase == Phase::Down {
            let first = self.down == 0;
            self.down |= bit;
            if !first {
                return self.interrupt();
            }
            self.start = (touch.x, touch.y);
            self.last = self.start;
            self.state = State::Pending {
                since: touch.time_ms,
            };
            return None;
        }
        if self.down & bit == 0 {
            return None;
        }
        let gesture = match touch.phase {
            Phase::Cancel => self.interrupt(),
            _ => self.advance(touch),
        };
        if touch.phase != Phase::Move {
            self.down &= !bit;
            if self.down == 0 {
                self.state = State::Idle;
            }
        }
        gesture
    }

    fn interrupt(&mut self) -> Option<Gesture> {
        let end = match self.state {
            State::Scroll => Some(Gesture::ScrollEnd { dx: 0, dy: 0 }),
            State::Swipe(edge) => Some(Gesture::EdgeSwipeEnd {
                edge,
                completed: false,
            }),
            _ => None,
        };
        self.state = State::Done;
        end
    }

    fn advance(&mut self, touch: Touch) -> Option<Gesture> {
        let at = (touch.x, touch.y);
        let up = touch.phase == Phase::Up;
        if matches!(self.state, State::Pending { .. }) {
            if self.start.0.abs_diff(at.0).max(self.start.1.abs_diff(at.1)) <= self.config.slop {
                // The hold also completes when the recipient's timer came late.
                // Movement outside the slop never does: an earlier part of it
                // may be missing, and a drag must not open anything.
                if let Some(press) = self.tick(touch.time_ms) {
                    return Some(press);
                }
                let (x, y) = self.start;
                return up.then_some(Gesture::Tap { x, y });
            }
            self.state = match self.edge(at) {
                Some(edge) => State::Swipe(edge),
                None => State::Scroll,
            };
        }
        match self.state {
            State::Swipe(edge) => {
                let travel = self.travel(edge, at);
                Some(if up {
                    Gesture::EdgeSwipeEnd {
                        edge,
                        completed: self.config.edges.is_some_and(|e| travel >= e.commit),
                    }
                } else {
                    Gesture::EdgeSwipe { edge, travel }
                })
            }
            State::Scroll => {
                let (dx, dy) = (delta(self.last.0, at.0), delta(self.last.1, at.1));
                self.last = at;
                if up {
                    Some(Gesture::ScrollEnd { dx, dy })
                } else {
                    (dx != 0 || dy != 0).then_some(Gesture::Scroll { dx, dy })
                }
            }
            _ => None,
        }
    }

    /// The edge where this finger started, if it now moves mostly inward.
    fn edge(&self, at: (u32, u32)) -> Option<Edge> {
        let edges = self.config.edges?;
        let (x, y) = self.start;
        let (across, along) = (self.start.0.abs_diff(at.0), self.start.1.abs_diff(at.1));
        let near = |distance: u32| distance < edges.band;
        [
            (Edge::Left, near(x), across, along),
            (
                Edge::Right,
                near((edges.width - 1).saturating_sub(x)),
                across,
                along,
            ),
            (Edge::Top, near(y), along, across),
            (
                Edge::Bottom,
                near((edges.height - 1).saturating_sub(y)),
                along,
                across,
            ),
        ]
        .into_iter()
        .find(|&(edge, near, inward, aside)| near && inward > aside && self.travel(edge, at) != 0)
        .map(|(edge, ..)| edge)
    }

    fn travel(&self, edge: Edge, (x, y): (u32, u32)) -> u32 {
        match edge {
            Edge::Left => x.saturating_sub(self.start.0),
            Edge::Right => self.start.0.saturating_sub(x),
            Edge::Top => y.saturating_sub(self.start.1),
            Edge::Bottom => self.start.1.saturating_sub(y),
        }
    }
}

fn delta(from: u32, to: u32) -> i32 {
    let moved = i64::from(to) - i64::from(from);
    moved.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
