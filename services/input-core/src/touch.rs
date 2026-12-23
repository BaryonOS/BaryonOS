//! Bounded touch contacts and the rule that decides who may see them.
//!
//! The compositor owns one [`Router`]. A contact gets its owner when the finger
//! lands and never changes owner. Touch follows the rules of the pointer: a
//! trusted cover (lock, sign-in, overlay) keeps every contact from every app,
//! and an app that loses the point under the finger loses the whole press.
use crate::Error;

/// Contacts beyond this are a protocol error, never silently dropped fingers.
pub const MAX_CONTACTS: usize = 10;
const TIME_BITS: u32 = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Down = 1,
    Move = 2,
    Up = 3,
    /// The contact ended without a release, for example a resting palm.
    /// Ignore it for a contact that is not down.
    Cancel = 4,
}

/// One change of one contact. Positions are display pixels from the source and
/// body-local pixels in an app delivery. `Cancel` carries no position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    pub contact: u8,
    pub phase: Phase,
    pub x: u32,
    pub y: u32,
    /// Milliseconds since the last source synchronisation, never since boot.
    pub time_ms: u64,
}

impl Touch {
    /// Two little-endian words, canonical in both directions.
    pub fn encode(self) -> Result<[u64; 2], Error> {
        let words = [
            u64::from(self.x) | (u64::from(self.y) << 32),
            u64::from(self.contact)
                | ((self.phase as u64) << 8)
                | self
                    .time_ms
                    .checked_mul(1 << (64 - TIME_BITS))
                    .ok_or(Error::Malformed)?,
        ];
        Self::decode(words).map(|_| words)
    }

    pub fn decode([position, detail]: [u64; 2]) -> Result<Self, Error> {
        let phase = match (detail >> 8) as u8 {
            1 => Phase::Down,
            2 => Phase::Move,
            3 => Phase::Up,
            4 if position == 0 => Phase::Cancel,
            _ => return Err(Error::Malformed),
        };
        let contact = detail as u8;
        if usize::from(contact) >= MAX_CONTACTS {
            return Err(Error::Malformed);
        }
        Ok(Self {
            contact,
            phase,
            x: position as u32,
            y: (position >> 32) as u32,
            time_ms: detail >> (64 - TIME_BITS),
        })
    }
}

/// A live app body that the compositor resolved for the point under a finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    pub client: u64,
    /// Changes whenever queued input of this client is cancelled, so a missed
    /// [`Router::cancel_app`] cannot continue an old press.
    pub generation: u64,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Surface {
    fn local(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        let (x, y) = (x.checked_sub(self.x)?, y.checked_sub(self.y)?);
        (x < self.width && y < self.height).then_some((x, y))
    }
}

/// Topmost thing under one point, from the same hit test as the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Nothing,
    Shell,
    App(Surface),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipient {
    Shell,
    App(u64),
}

/// Apply the cancellations first, then the delivery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Routed {
    /// Every contact of this app is gone; cancel its queued input.
    pub cancelled_app: Option<u64>,
    /// Every contact of the shell is gone; release its press.
    pub cancelled_shell: bool,
    pub delivery: Option<(Recipient, Touch)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Contact {
    Free,
    /// Not reported since the last synchronisation; it may be on the glass.
    Unknown,
    /// On the glass, but without an owner until it lifts.
    Swallowed,
    Shell,
    App {
        /// As it was when the finger landed. Any change ends the press.
        surface: Surface,
        /// App-local number, so that an app cannot count fingers elsewhere.
        number: u8,
    },
}

pub struct Router {
    width: u32,
    height: u32,
    edge: u32,
    contacts: [Contact; MAX_CONTACTS],
    time_ms: u64,
    covered: bool,
    synchronized: bool,
}

impl Router {
    /// `edge` is the band along each side where a contact belongs to the shell.
    /// No app can turn it off. Fingers already on the glass get no owner.
    pub fn new(width: u32, height: u32, edge: u32) -> Result<Self, Error> {
        let mut router = Self {
            width: 0,
            height: 0,
            edge: 0,
            contacts: [Contact::Unknown; MAX_CONTACTS],
            time_ms: 0,
            covered: true,
            synchronized: true,
        };
        router.resize(width, height, edge)?;
        Ok(router)
    }

    /// Display size or rotation changed: every press ends.
    pub fn resize(&mut self, width: u32, height: u32, edge: u32) -> Result<Routed, Error> {
        if edge == 0 || edge > width.min(height) / 4 {
            return Err(Error::Configuration);
        }
        (self.width, self.height, self.edge) = (width, height, edge);
        Ok(self.release(true))
    }

    /// The stream restarted or lost touches, and its clock may start again.
    /// Call for every `Event::Cancel` of the input service and after an error.
    /// A finger still on the glass has no owner until it lifts; the source must
    /// report it as `Move`, never as a new `Down`.
    pub fn synchronize(&mut self) -> Routed {
        let routed = self.release(true);
        self.contacts.fill(Contact::Unknown);
        self.time_ms = 0;
        self.synchronized = true;
        routed
    }

    /// Call at once when a trusted cover appears or goes, without waiting for
    /// a finger to move. Any change ends every contact, so a press can never
    /// begin on one side of the cover and finish on the other.
    pub fn set_covered(&mut self, covered: bool) -> Routed {
        if self.covered == covered {
            return Routed::default();
        }
        self.covered = covered;
        self.release(true)
    }

    /// Call when this app loses focus, closes or has its input cancelled.
    pub fn cancel_app(&mut self, client: u64) {
        if self.app().is_some_and(|(holder, _)| holder == client) {
            self.release(false);
        }
    }

    /// The caller must treat an error as loss of the source: cancel the input
    /// of the shell and of every app, then call [`Router::synchronize`].
    ///
    /// `covered` is the present answer of the shell and `hit` its present hit
    /// test; neither may come from an app or from an earlier event.
    pub fn route(
        &mut self,
        touch: Touch,
        covered: bool,
        hit: impl FnOnce(u32, u32) -> Target,
    ) -> Result<Routed, Error> {
        if !self.synchronized {
            return Err(Error::NotSynchronized);
        }
        let index = usize::from(touch.contact);
        let known = index < MAX_CONTACTS
            && touch.time_ms >= self.time_ms
            && match touch.phase {
                Phase::Cancel => touch.x == 0 && touch.y == 0,
                _ => touch.x < self.width && touch.y < self.height,
            }
            && match self.contacts[index] {
                Contact::Free => touch.phase == Phase::Down,
                Contact::Unknown => true,
                _ => touch.phase != Phase::Down,
            };
        if !known {
            self.release(true);
            self.synchronized = false;
            return Err(Error::StreamLost);
        }
        self.time_ms = touch.time_ms;
        let mut routed = self.set_covered(covered);
        if touch.phase == Phase::Down {
            (self.contacts[index], routed.delivery) = self.claim(touch, hit);
            return Ok(routed);
        }
        let contact = self.contacts[index];
        if matches!(touch.phase, Phase::Up | Phase::Cancel) {
            self.contacts[index] = Contact::Free;
        }
        match contact {
            Contact::Shell => routed.delivery = Some((Recipient::Shell, touch)),
            Contact::App { surface, number } => {
                let client = surface.client;
                let target = match touch.phase {
                    Phase::Cancel => None,
                    _ => Some(hit(touch.x, touch.y)),
                };
                let place = match target {
                    None => Some((0, 0)),
                    Some(Target::App(s)) if s.client == client => {
                        if s.generation != surface.generation {
                            // The app was already told; do not cancel it twice.
                            self.release(false);
                            return Ok(routed);
                        }
                        (s == surface).then(|| s.local(touch.x, touch.y)).flatten()
                    }
                    Some(_) => None,
                };
                if let Some((x, y)) = place {
                    routed.delivery = Some(to_app(client, number, x, y, touch));
                } else {
                    // Same as a pointer that leaves the body, or a body that moves
                    // under it, mid-press: the app
                    // learns that the press ended, not where the finger went.
                    self.release(false);
                    routed.cancelled_app = Some(client);
                }
            }
            // Still down after the synchronisation: from now on a known finger.
            Contact::Unknown if touch.phase == Phase::Move => {
                self.contacts[index] = Contact::Swallowed;
            }
            Contact::Free | Contact::Unknown | Contact::Swallowed => {}
        }
        Ok(routed)
    }

    fn claim(
        &mut self,
        touch: Touch,
        hit: impl FnOnce(u32, u32) -> Target,
    ) -> (Contact, Option<(Recipient, Touch)>) {
        let Touch { x, y, .. } = touch;
        let shell = (Contact::Shell, Some((Recipient::Shell, touch)));
        let inner = |at: u32, size: u32| at >= self.edge && at < size - self.edge;
        if self.covered || !inner(x, self.width) || !inner(y, self.height) {
            return shell;
        }
        let surface = match hit(x, y) {
            Target::Shell => return shell,
            Target::Nothing => return (Contact::Swallowed, None),
            Target::App(surface) => surface,
        };
        let holder = self.app();
        // Like the pointer, one app at a time: a second finger cannot press in
        // another app while the first app still holds one.
        let (Some((left, top)), true) = (
            surface.local(x, y),
            holder.is_none_or(|(client, _)| client == surface.client),
        ) else {
            return (Contact::Swallowed, None);
        };
        if holder.is_some_and(|(_, generation)| generation != surface.generation) {
            self.release(false);
        }
        let mut used = 0u16;
        for contact in &self.contacts {
            if let Contact::App { number, .. } = contact {
                used |= 1 << number;
            }
        }
        let number = used.trailing_ones() as u8;
        (
            Contact::App { surface, number },
            Some(to_app(surface.client, number, left, top, touch)),
        )
    }

    /// The one app that holds a contact, with its input generation.
    fn app(&self) -> Option<(u64, u64)> {
        self.contacts.iter().find_map(|contact| match contact {
            Contact::App { surface, .. } => Some((surface.client, surface.generation)),
            _ => None,
        })
    }

    /// Fingers stay on the glass, so they are swallowed rather than freed.
    fn release(&mut self, shell: bool) -> Routed {
        let mut routed = Routed::default();
        for contact in &mut self.contacts {
            match *contact {
                Contact::App { surface, .. } => routed.cancelled_app = Some(surface.client),
                Contact::Shell if shell => routed.cancelled_shell = true,
                _ => continue,
            }
            *contact = Contact::Swallowed;
        }
        routed
    }
}

fn to_app(client: u64, contact: u8, x: u32, y: u32, touch: Touch) -> (Recipient, Touch) {
    let local = Touch {
        contact,
        x,
        y,
        ..touch
    };
    (Recipient::App(client), local)
}
