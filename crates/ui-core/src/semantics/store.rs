//! Compositor side of SEM1 (U04 design sections 6 and 7): the latest committed
//! tree per surface, and the events the compositor derives by comparing
//! committed trees. Applications never emit events, so they cannot fake focus
//! or describe another surface. Pure data: no capability, syscall or IPC.

use super::{decode, Assembler, Error, Live, Node, States};

/// Initial event queue bound (design section 7).
pub const QUEUE: usize = 64;

/// What the compositor keeps of one committed node to detect changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub id: u32,
    pub parent: u32,
    pub states: States,
    pub live: Live,
    /// shortcut: 64-bit FNV-1a of label, value and selection; a collision misses
    /// one change event, upgrade to a byte comparison if that is ever observed.
    pub text: u64,
}

/// A derived accessibility event (design section 7, table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// `node` 0 means the surface no longer has a focused node; SEM1 ids are
    /// non-zero.
    Focus {
        surface: u32,
        node: u32,
    },
    /// The node's label, value or selection changed: the broker rereads the
    /// whole node, its accessible name included.
    Value {
        surface: u32,
        node: u32,
    },
    /// `bits` are the state bits whose value differs from the last
    /// committed tree the broker could have read.
    State {
        surface: u32,
        node: u32,
        bits: u32,
    },
    Structure {
        surface: u32,
        generation: u64,
    },
    /// A `live` node changed; the broker reads its text from the session view.
    Announcement {
        surface: u32,
        node: u32,
        politeness: Live,
    },
    Window {
        surface: u32,
    },
    Resync {
        epoch: u64,
    },
}

/// The bounded event queue with the coalescing rules of design section 7.
pub struct Queue {
    events: [Event; QUEUE],
    len: usize,
    epoch: u64,
}

impl Queue {
    pub const fn new(epoch: u64) -> Self {
        Self {
            events: [Event::Resync { epoch: 0 }; QUEUE],
            len: 0,
            epoch,
        }
    }
    /// A new session epoch replaces every pending event with one `Resync`.
    /// Use [`discard_session`] to also clear the stored snapshots.
    pub fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.resync();
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn pending(&self) -> &[Event] {
        &self.events[..self.len]
    }
    /// Takes the oldest event.
    pub fn pop(&mut self) -> Option<Event> {
        if self.len == 0 {
            return None;
        }
        let first = self.events[0];
        self.events.copy_within(1..self.len, 0);
        self.len -= 1;
        Some(first)
    }
    /// Queues `event`, coalescing it; on overflow one `Resync` replaces all.
    pub fn push(&mut self, event: Event) {
        // A pending Resync makes the broker reread the whole view after it
        // takes it, which already covers every later change.
        if self.len == 1 && matches!(self.events[0], Event::Resync { .. }) {
            if let Event::Resync { .. } = event {
                self.resync();
            }
            return;
        }
        match event {
            Event::Focus { .. } => self.retain(|e| !matches!(e, Event::Focus { .. })),
            Event::Value { .. } if self.pending().contains(&event) => return,
            Event::State {
                surface,
                node,
                bits,
            } => {
                let mut emptied = None;
                for (index, e) in self.events[..self.len].iter_mut().enumerate() {
                    if let Event::State {
                        surface: s,
                        node: n,
                        bits: b,
                    } = e
                    {
                        if *s == surface && *n == node {
                            // Net change: a bit toggled twice is unchanged.
                            *b ^= bits;
                            if *b == 0 {
                                emptied = Some(index);
                                break;
                            }
                            return;
                        }
                    }
                }
                if let Some(index) = emptied {
                    self.events.copy_within(index + 1..self.len, index);
                    self.len -= 1;
                    return;
                }
            }
            Event::Structure {
                surface,
                generation,
            } => {
                for e in &mut self.events[..self.len] {
                    if let Event::Structure {
                        surface: s,
                        generation: g,
                    } = e
                    {
                        if *s == surface {
                            *g = generation;
                            return;
                        }
                    }
                }
            }
            Event::Window { surface } => self.retain(|e| *e != Event::Window { surface }),
            Event::Announcement {
                politeness: Live::Assertive,
                ..
            } => self.retain(|e| {
                !matches!(
                    e,
                    Event::Announcement {
                        politeness: Live::Polite,
                        ..
                    }
                )
            }),
            Event::Resync { .. } => return self.resync(),
            _ => {}
        }
        if self.len == QUEUE {
            return self.resync();
        }
        self.events[self.len] = event;
        self.len += 1;
    }
    fn resync(&mut self) {
        self.events[0] = Event::Resync { epoch: self.epoch };
        self.len = 1;
    }
    fn retain(&mut self, keep: impl Fn(&Event) -> bool) {
        let mut kept = 0;
        for index in 0..self.len {
            if keep(&self.events[index]) {
                self.events[kept] = self.events[index];
                kept += 1;
            }
        }
        self.len = kept;
    }
}

/// The latest complete, validated SEM1 tree of one surface. A refused
/// message or commit leaves the stored tree untouched (N-A2).
pub struct SurfaceTree<'b> {
    surface: u32,
    size: (u32, u32),
    assembler: Assembler<'b>,
    committed: &'b mut [u8],
    length: usize,
    generation: u64,
    summaries: &'b mut [Summary],
    count: usize,
}

/// Discard the session view at lock or an epoch change. The caller supplies
/// every surface in the session and the new epoch from the trusted binding.
/// A retained surface still requires a generation newer than any it began.
/// This clears the supplied buffers only and makes no physical erasure guarantee.
pub fn discard_session(trees: &mut [SurfaceTree<'_>], queue: &mut Queue, epoch: u64) {
    for tree in trees {
        tree.assembler.discard();
        tree.committed.fill(0);
        tree.summaries.fill(Summary::default());
        tree.length = 0;
        tree.generation = 0;
        tree.count = 0;
    }
    queue.set_epoch(epoch);
}

impl<'b> SurfaceTree<'b> {
    /// `scratch` and `committed` hold one snapshot body each; `summaries`
    /// bounds the node count.
    pub fn new(
        surface: u32,
        size: (u32, u32),
        scratch: &'b mut [u8],
        committed: &'b mut [u8],
        summaries: &'b mut [Summary],
    ) -> Self {
        Self {
            surface,
            size,
            assembler: Assembler::new(scratch),
            committed,
            length: 0,
            generation: 0,
            summaries,
            count: 0,
        }
    }
    pub fn begin(&mut self, generation: u64, byte_count: u32) -> Result<(), Error> {
        self.assembler.begin(generation, byte_count)
    }
    pub fn chunk(&mut self, generation: u64, offset: u32, data: &[u8]) -> Result<(), Error> {
        self.assembler.chunk(generation, offset, data)
    }
    /// Validates the assembled body into `nodes` (caller scratch, which bounds
    /// the node count), then stores it and queues the derived events.
    pub fn commit<'s>(
        &'s mut self,
        generation: u64,
        nodes: &mut [Node<'s>],
        queue: &mut Queue,
    ) -> Result<(), Error> {
        let Self {
            surface,
            size,
            assembler,
            committed,
            length,
            generation: stored,
            summaries,
            count,
        } = self;
        let body = assembler.commit(generation)?;
        let new_count = decode(body, *size, nodes)?;
        if new_count > summaries.len() || body.len() > committed.len() {
            return Err(Error::Capacity);
        }
        derive(
            *surface,
            generation,
            &summaries[..*count],
            &nodes[..new_count],
            queue,
        );
        for (summary, node) in summaries.iter_mut().zip(&nodes[..new_count]) {
            *summary = summarize(node);
        }
        committed[..body.len()].copy_from_slice(body);
        *length = body.len();
        *count = new_count;
        *stored = generation;
        Ok(())
    }
    /// The committed body, for the session view; empty before the first commit.
    pub fn body(&self) -> &[u8] {
        &self.committed[..self.length]
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

fn derive(surface: u32, generation: u64, old: &[Summary], new: &[Node], queue: &mut Queue) {
    let focused = |s: &Summary| s.states.contains(States::FOCUSED);
    let old_focus = old.iter().find(|s| focused(s)).map(|s| s.id);
    let mut new_focus = None;
    let mut structure = old.len() != new.len();
    for node in new {
        let now = summarize(node);
        if focused(&now) {
            new_focus = Some(now.id);
        }
        let Some(before) = old.iter().find(|s| s.id == now.id) else {
            structure = true;
            if now.live != Live::Off {
                queue.push(Event::Announcement {
                    surface,
                    node: now.id,
                    politeness: now.live,
                });
            }
            continue;
        };
        // A node moved to another parent changes the hierarchy the broker read.
        structure |= before.parent != now.parent;
        let bits = before.states.bits() ^ now.states.bits();
        if bits != 0 {
            queue.push(Event::State {
                surface,
                node: now.id,
                bits,
            });
        }
        if before.text != now.text {
            queue.push(match now.live {
                Live::Off => Event::Value {
                    surface,
                    node: now.id,
                },
                politeness => Event::Announcement {
                    surface,
                    node: now.id,
                    politeness,
                },
            });
        }
    }
    if structure {
        queue.push(Event::Structure {
            surface,
            generation,
        });
    }
    if new_focus != old_focus {
        queue.push(Event::Focus {
            surface,
            node: new_focus.unwrap_or(0),
        });
    }
}

fn summarize(node: &Node) -> Summary {
    let mut hash = Fnv::new();
    hash.write(node.label.as_bytes());
    hash.write(&[0xff]);
    // The presence byte keeps an empty value apart from no value.
    if let Some(value) = node.value {
        hash.write(&[1]);
        hash.write(value.as_bytes());
    }
    hash.write(&[0xff]);
    if let Some((start, end)) = node.selection {
        hash.write(&start.to_le_bytes());
        hash.write(&end.to_le_bytes());
    }
    Summary {
        id: node.id,
        parent: node.parent,
        states: node.states,
        live: node.live,
        text: hash.0,
    }
}

struct Fnv(u64);
impl Fnv {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}
