//! One owner of one app->compositor endpoint pair. Positive completion means
//! a validated COMMIT reply or explicit retained-backing coverage reply, not
//! pageflip, persistence or GUI quality. Retain does not claim a new blit.
use crate::{
    u64at, Documents, Error as ServiceError, Geometry, Header, Opened, Operation, Rectangle, Reply,
    BATCH_MAX_TILES, BATCH_VERSION, CHUNK, HEADER, MAX_MESSAGE, MAX_RETAIN_TILES, TAG, VERSION,
};
use nieuw_os_catalog_client::{Delivery, Transport, MAX_POLL_BUDGET};
use nieuw_os_sdk_runtime::{
    Error as RuntimeError, Outgoing, ReceiveEndpoint, Received, SendEndpoint,
};

/// Reply wait in PIT ticks (100 Hz) for transports that can block. The
/// compositor expires a staged tile at `begin + 200` and drops an undeliverable
/// reply after `start + 200`, both on its pass clock. 150 keeps the client's
/// Delivery error first while the Begin-to-wait gap and that pass skew stay
/// below 50 ticks (measured worst reply 8 ticks locally, ~20 estimated hosted).
pub const REPLY_DEADLINE_TICKS: u64 = 150;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Configuration,
    Closed,
    NotReady,
    Exhausted,
    InvalidTile,
    Interrupted {
        delivery: Delivery,
        runtime: Option<RuntimeError>,
        cleanup: Option<RuntimeError>,
    },
    Protocol {
        cleanup: Option<RuntimeError>,
    },
    Service {
        error: ServiceError,
        cleanup: Option<RuntimeError>,
    },
}
/// Actual transport attempts and successfully acknowledged surface work.
/// `sent_bytes` counts published SUR1 payload bytes, excluding the IPC envelope.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SurfaceCounts {
    pub send_calls: u64,
    pub receive_calls: u64,
    pub sent_messages: u64,
    pub sent_bytes: u64,
    pub committed_tiles: u64,
    pub solid_tiles: u64,
    pub retained_runs: u64,
    pub retained_tiles: u64,
    pub completed_frames: u64,
    /// Largest batch duration in transport clock ticks: from the deadline read
    /// before the first Begin to the batch's positive reply (version 2 only).
    pub max_batch_ticks: u64,
}
/// One tile of a batch, validated exactly like a `Session::blit` tile.
#[derive(Clone, Copy, Debug)]
pub struct BatchTile<'a> {
    pub tile: u64,
    pub rectangle: Rectangle,
    pub pixels: &'a [u8],
}
pub struct Session<T> {
    transport: T,
    peer: u64,
    epoch: u64,
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    budget: usize,
    next_request: u64,
    geometry: Option<Geometry>,
    frame: u64,
    next_tile: u64,
    /// Mirrors `Receiver`: sparse frames only after one complete frame.
    complete: bool,
    closed: bool,
    retained: bool,
    retained_base: Option<u64>,
    /// SUR1 version 2: blit transactions go out in batches with one reply.
    batched: bool,
    /// Last confirmed cursor wire code; `None` until `enable_cursor`.
    cursor_role: Option<u32>,
    counts: SurfaceCounts,
}
impl<T: Transport> Session<T> {
    /// The caller transfers the endpoint pair only on successful construction.
    /// Copyable handle representations must not be owned by another session.
    pub fn new(
        transport: T,
        peer: u64,
        epoch: u64,
        send: SendEndpoint,
        receive: ReceiveEndpoint,
        budget: usize,
    ) -> Result<Self, Error> {
        if peer == 0
            || epoch == 0
            || send.handle() == receive.handle()
            || budget == 0
            || budget > MAX_POLL_BUDGET
        {
            return Err(Error::Configuration);
        }
        Ok(Self {
            transport,
            peer,
            epoch,
            send,
            receive,
            budget,
            next_request: 1,
            geometry: None,
            frame: 0,
            next_tile: 0,
            complete: false,
            closed: false,
            retained: false,
            retained_base: None,
            batched: false,
            cursor_role: None,
            counts: SurfaceCounts::default(),
        })
    }
    pub const fn counts(&self) -> SurfaceCounts {
        self.counts
    }
    /// Confirmed `(frame, next_tile)`; a batch moves it only after its reply.
    pub const fn cursor(&self) -> (u64, u64) {
        (self.frame, self.next_tile)
    }
    const fn version(&self) -> u16 {
        if self.batched {
            BATCH_VERSION
        } else {
            VERSION
        }
    }
    pub const fn retained_base(&self) -> Option<u64> {
        self.retained_base
    }
    /// Explicit peer-profile opt-in, after authenticated INFO and before paint.
    /// Unsupported or ambiguous peer responses still close the session.
    pub fn enable_retained(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.geometry.ok_or(Error::NotReady)?;
        if self.frame != 0 || self.next_tile != 0 {
            return Err(Error::Configuration);
        }
        self.retained = true;
        Ok(())
    }
    /// Opt in to SUR1 version 2 (batched commit replies) after authenticated
    /// INFO and before paint. It needs the transport's reply deadline (ABI
    /// 1.10 `ipc_wait`): without one the session stays per-tile and this
    /// returns `Configuration`, so batching never runs without its deadline.
    pub fn enable_batched(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.geometry.ok_or(Error::NotReady)?;
        if self.frame != 0
            || self.next_tile != 0
            || !matches!(
                self.transport.reply_deadline(REPLY_DEADLINE_TICKS),
                Ok(Some(_))
            )
        {
            return Err(Error::Configuration);
        }
        self.batched = true;
        Ok(())
    }
    /// Explicit peer-profile opt-in to SUR1 `Cursor` (ADR-CURSOR-APP-ROLE-20261217),
    /// after authenticated INFO. Only for a compositor known to support it.
    pub fn enable_cursor(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.geometry.ok_or(Error::NotReady)?;
        self.cursor_role.get_or_insert(0);
        Ok(())
    }
    /// Ask the compositor to draw cursor wire `code` over this surface. It
    /// sends only on change and waits for the reply; the compositor decides
    /// when the role shows. Compositor-owned codes are refused locally.
    pub fn set_cursor(&mut self, code: u32) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        let current = self.cursor_role.ok_or(Error::Configuration)?;
        if crate::CURSOR_COMPOSITOR_OWNED.contains(&code) {
            return Err(Error::Configuration);
        }
        if code == current {
            return Ok(());
        }
        let header = Header {
            operation: Operation::Cursor,
            request: self.fresh()?,
            epoch: self.epoch,
            frame: 0,
            tile: 0,
            arg0: code,
            arg1: 0,
        };
        let mut published = false;
        self.send(&header.encode_version(self.version()), &mut published, None)?;
        self.receive(header)?;
        self.cursor_role = Some(code);
        Ok(())
    }
    /// Answer the compositor's request for list `list` with these names.
    pub fn send_documents(&mut self, list: u64, names: &Documents) -> Result<(), Error> {
        let body = &names.body[..names.length];
        self.tell(Operation::Documents, list, 0, names.count as u32, body)
    }
    /// Say what became of line `line`, from 1, of list `list`.
    pub fn document_opened(&mut self, list: u64, line: u64, opened: Opened) -> Result<(), Error> {
        self.tell(Operation::DocumentOpened, list, line, opened as u32, &[])
    }
    fn tell(
        &mut self,
        operation: Operation,
        frame: u64,
        tile: u64,
        arg0: u32,
        body: &[u8],
    ) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        self.geometry.ok_or(Error::NotReady)?;
        let header = Header {
            operation,
            request: self.fresh()?,
            epoch: self.epoch,
            frame,
            tile,
            arg0,
            arg1: body.len() as u32,
        };
        let mut message = [0; MAX_MESSAGE];
        message[..HEADER].copy_from_slice(&header.encode_version(self.version()));
        message[HEADER..HEADER + body.len()].copy_from_slice(body);
        let mut published = false;
        self.send(&message[..HEADER + body.len()], &mut published, None)?;
        self.receive(header)?;
        Ok(())
    }
    pub fn is_closed(&self) -> bool {
        self.closed
    }
    pub fn close(&mut self) -> Result<(), RuntimeError> {
        self.close_owner(false)
    }
    /// Only explicit manifest retirement tolerates an already-closed recorded
    /// leaf. Normalize BadHandle separately for each close, retaining any other
    /// failure from either owner operation; no positive tile ACK is invented.
    pub fn retire(&mut self) -> Result<(), RuntimeError> {
        self.close_owner(true)
    }
    /// Ends this session and leaves both endpoints open, for a session of a later
    /// epoch on the same pair. Only between requests; a closed session gives none.
    pub fn release(&mut self) -> bool {
        let open = !self.closed;
        self.closed |= open;
        open
    }
    fn close_owner(&mut self, externally_retired: bool) -> Result<(), RuntimeError> {
        if self.closed {
            return Ok(());
        }
        self.closed = true;
        self.retained_base = None;
        let normalize = |result| match result {
            Err(RuntimeError::Kernel(-4)) if externally_retired => Ok(()),
            other => other,
        };
        let send = normalize(self.transport.close(self.send.handle()));
        let receive = normalize(self.transport.close(self.receive.handle()));
        send.and(receive)
    }
    fn fresh(&mut self) -> Result<u64, Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        if self.next_request == u64::MAX {
            let _ = self.close();
            return Err(Error::Exhausted);
        }
        let request = self.next_request;
        self.next_request += 1;
        Ok(request)
    }
    fn exhausted(&mut self) -> Error {
        let _ = self.close();
        Error::Exhausted
    }
    fn add_count(&mut self, value: u64, amount: u64) -> Result<u64, Error> {
        value.checked_add(amount).ok_or_else(|| self.exhausted())
    }
    fn advance(&mut self, frame: u64, next_tile: u64, geometry: Geometry) -> Result<(), Error> {
        if next_tile == geometry.tiles() {
            self.counts.completed_frames = self.add_count(self.counts.completed_frames, 1)?;
            if self.retained {
                self.retained_base = Some(frame);
            }
            self.complete = true;
        }
        self.frame = frame;
        self.next_tile = next_tile;
        Ok(())
    }
    fn preflight_advance(&mut self, next_tile: u64, geometry: Geometry) -> Result<(), Error> {
        if next_tile == geometry.tiles() {
            self.add_count(self.counts.completed_frames, 1)?;
        }
        Ok(())
    }
    fn protocol(&mut self) -> Error {
        let cleanup = self.close().err();
        Error::Protocol { cleanup }
    }
    // Share teardown across the many failure sites in size-limited native apps.
    #[inline(never)]
    fn interrupted(&mut self, delivery: Delivery, runtime: Option<RuntimeError>) -> Error {
        let cleanup = self.close().err();
        Error::Interrupted {
            delivery,
            runtime,
            cleanup,
        }
    }
    /// Fails once the transport clock reaches a batch deadline. `published`
    /// is batch-scoped: any sent message of the batch makes it `Enqueued`.
    fn before(&mut self, deadline: u64, published: bool) -> Result<(), Error> {
        let delivery = if published {
            Delivery::Enqueued
        } else {
            Delivery::NotEnqueued
        };
        match self.transport.reply_deadline(0) {
            Ok(Some(now)) if now < deadline => Ok(()),
            Ok(_) => Err(self.interrupted(delivery, None)),
            Err(error) => Err(self.interrupted(delivery, Some(error))),
        }
    }
    /// `deadline` is a batch deadline: every `EAGAIN` retry checks it.
    fn send(
        &mut self,
        payload: &[u8],
        published: &mut bool,
        deadline: Option<u64>,
    ) -> Result<(), Error> {
        let message = Outgoing::new(TAG, payload).map_err(|_| Error::InvalidTile)?;
        for _ in 0..self.budget {
            let send_calls = self.add_count(self.counts.send_calls, 1)?;
            let sent_messages = self.add_count(self.counts.sent_messages, 1)?;
            let sent_bytes = self.add_count(self.counts.sent_bytes, payload.len() as u64)?;
            self.counts.send_calls = send_calls;
            match self.transport.send(self.send, &message) {
                Ok(()) => {
                    self.counts.sent_messages = sent_messages;
                    self.counts.sent_bytes = sent_bytes;
                    *published = true;
                    return Ok(());
                }
                Err(error) if error.is_again() => {
                    if let Some(at) = deadline {
                        self.before(at, *published)?;
                    }
                }
                Err(error) => {
                    let delivery = if matches!(error, RuntimeError::Kernel(_)) {
                        if *published {
                            Delivery::Enqueued
                        } else {
                            Delivery::NotEnqueued
                        }
                    } else {
                        Delivery::Unknown
                    };
                    return Err(self.interrupted(delivery, Some(error)));
                }
            }
            if let Err(error) = self.transport.yield_now() {
                return Err(self.interrupted(
                    if *published {
                        Delivery::Enqueued
                    } else {
                        Delivery::NotEnqueued
                    },
                    Some(error),
                ));
            }
        }
        Err(self.interrupted(
            if *published {
                Delivery::Enqueued
            } else {
                Delivery::NotEnqueued
            },
            None,
        ))
    }
    fn receive_reply(&mut self, expected: Header) -> Result<Reply, Error> {
        // One absolute deadline per reply; the poll budget stays the second bound.
        let deadline = match self.transport.reply_deadline(REPLY_DEADLINE_TICKS) {
            Ok(deadline) => deadline,
            Err(error) => return Err(self.interrupted(Delivery::Enqueued, Some(error))),
        };
        let message = self.receive_message(deadline)?;
        let version = self.version();
        Reply::decode_version(message.payload(), expected, version).map_err(|_| self.protocol())
    }
    /// One authenticated, capless SUR1 message from the peer, or a failure.
    fn receive_message(&mut self, deadline: Option<u64>) -> Result<Received, Error> {
        let message: Received = {
            let mut found = None;
            let mut expired = false;
            for _ in 0..self.budget {
                self.counts.receive_calls = self.add_count(self.counts.receive_calls, 1)?;
                match self.transport.receive(self.receive) {
                    Ok(message) => {
                        found = Some(message);
                        break;
                    }
                    Err(error) if error.is_again() => {}
                    Err(error) => return Err(self.interrupted(Delivery::Enqueued, Some(error))),
                }
                // The receive after an elapsed wait is the final pass.
                if expired {
                    break;
                }
                let waited = match deadline {
                    None => self.transport.yield_now(),
                    Some(at) => self
                        .transport
                        .wait_receive(self.receive, at)
                        .map(|ready| expired = !ready),
                };
                if let Err(error) = waited {
                    return Err(self.interrupted(Delivery::Enqueued, Some(error)));
                }
            }
            match found {
                Some(message) => message,
                None => return Err(self.interrupted(Delivery::Enqueued, None)),
            }
        };
        if message.cap_count() != 0 {
            let mut cap_error = None;
            for i in 0..message.cap_count() {
                if let Some(cap) = message.cap(i) {
                    if let Err(error) = self.transport.close(cap.handle) {
                        cap_error.get_or_insert(error);
                    }
                }
            }
            let cleanup = self.close().err().or(cap_error);
            return Err(Error::Protocol { cleanup });
        }
        if message.sender() != self.peer || message.tag() != TAG {
            return Err(self.protocol());
        }
        Ok(message)
    }
    fn receive(&mut self, expected: Header) -> Result<Reply, Error> {
        let reply = self.receive_reply(expected)?;
        if let Err(error) = reply.status() {
            let cleanup = self.close().err();
            return Err(Error::Service { error, cleanup });
        }
        Ok(reply)
    }
    pub fn geometry(&mut self) -> Result<Geometry, Error> {
        let request = self.fresh()?;
        let header = Header {
            operation: Operation::Info,
            request,
            epoch: self.epoch,
            frame: 0,
            tile: 0,
            arg0: 0,
            arg1: 0,
        };
        let mut published = false;
        self.send(&header.encode(), &mut published, None)?;
        let reply = self.receive(header)?;
        let geometry = reply.geometry().map_err(|_| self.protocol())?;
        if self.geometry.is_some_and(|old| old != geometry) {
            return Err(self.protocol());
        }
        self.geometry = Some(geometry);
        Ok(geometry)
    }
    /// Explicit native acceptance diagnostic, before the first tile. This
    /// publishes a canonical BEGIN whose x lies just outside the assigned
    /// local surface. Only the real peer's correlated COMMIT/Grid refusal
    /// permits continued use. No positive tile ACK or local paint is implied.
    /// Ordinary blit/geometry service failures still close the endpoint pair.
    pub fn verify_isolation_probe(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        let geometry = self.geometry.ok_or(Error::NotReady)?;
        if self.frame != 0 || self.next_tile != 0 {
            return Err(Error::InvalidTile);
        }
        let rectangle = geometry.rectangle(0).map_err(|_| self.protocol())?;
        let mut header = Header {
            operation: Operation::Begin,
            request: self.fresh()?,
            epoch: self.epoch,
            frame: 1,
            tile: 0,
            arg0: u32::from(geometry.assigned.width),
            arg1: rectangle.y,
        };
        let mut begin = [0; HEADER + 8];
        begin[..HEADER].copy_from_slice(&header.encode_version(self.version()));
        begin[48..50].copy_from_slice(&rectangle.width.to_le_bytes());
        begin[50..52].copy_from_slice(&rectangle.height.to_le_bytes());
        begin[52..56].copy_from_slice(&(rectangle.bytes() as u32).to_le_bytes());
        let mut published = false;
        self.send(&begin, &mut published, None)?;
        header.operation = Operation::Commit;
        header.arg0 = 0;
        header.arg1 = 0;
        let reply = self.receive_reply(header)?;
        match reply.status() {
            Err(ServiceError::Grid) => Ok(()),
            Err(error) => Err(Error::Service {
                error,
                cleanup: self.close().err(),
            }),
            Ok(()) => Err(self.protocol()),
        }
    }
    /// Retain only already confirmed live backing, with complete grid coverage.
    /// The caller must preserve the complete baseline and account for every
    /// tile changed since it; the peer independently refuses such changed
    /// tiles. A failed/unknown reply closes this session; there is no replay.
    pub fn retain(&mut self, frame: u64, tile: u64, count: u32) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        let geometry = self.geometry.ok_or(Error::NotReady)?;
        if !self.retained {
            return Err(Error::Configuration);
        }
        let base = self.retained_base.ok_or(Error::NotReady)?;
        let next_tile = tile
            .checked_add(u64::from(count))
            .ok_or(Error::InvalidTile)?;
        if frame == 0
            || !(1..=MAX_RETAIN_TILES).contains(&count)
            || next_tile > geometry.tiles()
            || frame < self.frame
            || (frame == self.frame && tile != self.next_tile)
            || (frame > self.frame && tile != 0)
        {
            return Err(Error::InvalidTile);
        }
        let retained_runs = self.add_count(self.counts.retained_runs, 1)?;
        let retained_tiles = self.add_count(self.counts.retained_tiles, u64::from(count))?;
        self.preflight_advance(next_tile, geometry)?;
        let request = self.fresh()?;
        let header = Header {
            operation: Operation::Retain,
            request,
            epoch: self.epoch,
            frame,
            tile,
            arg0: count,
            arg1: 0,
        };
        let mut bytes = [0; HEADER + 8];
        bytes[..HEADER].copy_from_slice(&header.encode_version(self.version()));
        bytes[HEADER..].copy_from_slice(&base.to_le_bytes());
        let mut published = false;
        self.send(&bytes, &mut published, None)?;
        let reply = self.receive(header)?;
        if reply.retained_tiles() != count || reply.pixels() != 0 {
            return Err(self.protocol());
        }
        self.counts.retained_runs = retained_runs;
        self.counts.retained_tiles = retained_tiles;
        self.advance(frame, next_tile, geometry)
    }
    /// In a batched session this is a batch of one tile.
    pub fn blit(
        &mut self,
        frame: u64,
        tile: u64,
        rectangle: Rectangle,
        pixels: &[u8],
    ) -> Result<(), Error> {
        let tile = BatchTile {
            tile,
            rectangle,
            pixels,
        };
        if self.batched {
            return self.blit_batch(frame, &[tile]);
        }
        if self.closed {
            return Err(Error::Closed);
        }
        let geometry = self.geometry.ok_or(Error::NotReady)?;
        if self.invalid(geometry, frame, None, tile) {
            return Err(Error::InvalidTile);
        }
        let solid = self.solid(pixels);
        let committed_tiles = self.add_count(self.counts.committed_tiles, 1)?;
        let solid_tiles = if solid {
            self.add_count(self.counts.solid_tiles, 1)?
        } else {
            self.counts.solid_tiles
        };
        self.preflight_advance(tile.tile + 1, geometry)?;
        let request = self.fresh()?;
        let mut published = false;
        let header = self.send_tile(request, frame, tile, 0, &mut published, None)?;
        let reply = self.receive(header)?;
        if reply.pixels() as usize != pixels.len() / 4 {
            return Err(self.protocol());
        }
        self.counts.committed_tiles = committed_tiles;
        self.counts.solid_tiles = solid_tiles;
        self.advance(frame, tile.tile + 1, geometry)
    }
    /// `previous` is the batch's earlier tile; the first tile is checked
    /// against the confirmed cursor, later ones stay in its frame and order.
    fn invalid(&self, geometry: Geometry, frame: u64, previous: Option<u64>, t: BatchTile) -> bool {
        frame == 0
            || geometry.rectangle(t.tile).ok() != Some(t.rectangle)
            || t.pixels.len() != t.rectangle.bytes()
            || t.pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
            || match previous {
                Some(previous) if self.complete => t.tile <= previous,
                Some(previous) => t.tile != previous + 1,
                None => {
                    frame < self.frame
                        || (frame == self.frame
                            && if self.complete {
                                t.tile < self.next_tile
                            } else {
                                t.tile != self.next_tile
                            })
                        || (frame > self.frame && !self.complete && t.tile != 0)
                }
            }
    }
    fn solid(&self, pixels: &[u8]) -> bool {
        self.retained
            && pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel == &pixels[..4])
    }
    /// Begin or SolidBegin, the chunks, then Commit with `arg0` (1 defers the
    /// reply). Returns the Commit header that binds a per-tile reply.
    fn send_tile(
        &mut self,
        request: u64,
        frame: u64,
        tile: BatchTile,
        arg0: u32,
        published: &mut bool,
        deadline: Option<u64>,
    ) -> Result<Header, Error> {
        let (rectangle, pixels, version) = (tile.rectangle, tile.pixels, self.version());
        let solid = self.solid(pixels);
        let mut header = Header {
            operation: if solid {
                Operation::SolidBegin
            } else {
                Operation::Begin
            },
            request,
            epoch: self.epoch,
            frame,
            tile: tile.tile,
            arg0: rectangle.x,
            arg1: rectangle.y,
        };
        let mut begin = [0; HEADER + 12];
        begin[..HEADER].copy_from_slice(&header.encode_version(version));
        begin[48..50].copy_from_slice(&rectangle.width.to_le_bytes());
        begin[50..52].copy_from_slice(&rectangle.height.to_le_bytes());
        begin[52..56].copy_from_slice(&(pixels.len() as u32).to_le_bytes());
        if solid {
            begin[56..60].copy_from_slice(&pixels[..4]);
        }
        self.send(
            &begin[..if solid { HEADER + 12 } else { HEADER + 8 }],
            published,
            deadline,
        )?;
        if !solid {
            header.operation = Operation::Chunk;
            for (index, part) in pixels.chunks(CHUNK).enumerate() {
                header.arg0 = (index * CHUNK) as u32;
                header.arg1 = part.len() as u32;
                let mut message = [0; MAX_MESSAGE];
                message[..HEADER].copy_from_slice(&header.encode_version(version));
                message[HEADER..HEADER + part.len()].copy_from_slice(part);
                self.send(&message[..HEADER + part.len()], published, deadline)?;
            }
        }
        header.operation = Operation::Commit;
        header.arg0 = arg0;
        header.arg1 = 0;
        self.send(&header.encode_version(version), published, deadline)?;
        header.arg0 = 0;
        Ok(header)
    }
    /// SUR1 version 2: send 1..=`BATCH_MAX_TILES` tiles of one frame, each
    /// validated like `blit`, and wait for one reply. Every tile but the last
    /// defers its reply. One deadline, read before the first Begin, bounds
    /// every send retry, every later tile's start and the reply wait. Only a
    /// positive reply that names the closing tile and carries the batch's
    /// pixel total confirms the tiles; any other outcome confirms none of them
    /// and closes the session.
    pub fn blit_batch(&mut self, frame: u64, tiles: &[BatchTile]) -> Result<(), Error> {
        if self.closed {
            return Err(Error::Closed);
        }
        let geometry = self.geometry.ok_or(Error::NotReady)?;
        if !self.batched {
            return Err(Error::Configuration);
        }
        let Some(last) = tiles.last() else {
            return Err(Error::InvalidTile);
        };
        if tiles.len() > BATCH_MAX_TILES {
            return Err(Error::InvalidTile);
        }
        // Membership is fixed and every tile checked before the first send.
        let (mut solids, mut total) = (0u64, 0u64);
        for (index, tile) in tiles.iter().enumerate() {
            let previous = index.checked_sub(1).map(|i| tiles[i].tile);
            if self.invalid(geometry, frame, previous, *tile)
                // The frame's last tile always closes the batch.
                || (tile.tile + 1 == geometry.tiles() && index + 1 != tiles.len())
            {
                return Err(Error::InvalidTile);
            }
            // Cannot overflow: `invalid` bounds each tile to the geometry, and
            // there are at most `BATCH_MAX_TILES` tiles.
            solids += u64::from(self.solid(tile.pixels));
            total += tile.pixels.len() as u64 / 4;
        }
        let committed_tiles = self.add_count(self.counts.committed_tiles, tiles.len() as u64)?;
        let solid_tiles = self.add_count(self.counts.solid_tiles, solids)?;
        self.preflight_advance(last.tile + 1, geometry)?;
        let mut requests = [0; BATCH_MAX_TILES];
        for request in &mut requests[..tiles.len()] {
            *request = self.fresh()?;
        }
        let deadline = match self.transport.reply_deadline(REPLY_DEADLINE_TICKS) {
            Ok(Some(at)) => at,
            Ok(None) => return Err(self.interrupted(Delivery::NotEnqueued, None)),
            Err(error) => return Err(self.interrupted(Delivery::NotEnqueued, Some(error))),
        };
        let mut published = false;
        for (index, tile) in tiles.iter().enumerate() {
            if index > 0 {
                self.before(deadline, published)?;
            }
            let defer = u32::from(index + 1 != tiles.len());
            self.send_tile(
                requests[index],
                frame,
                *tile,
                defer,
                &mut published,
                Some(deadline),
            )?;
        }
        let message = self.receive_message(Some(deadline))?;
        let payload = message.payload();
        // Exactly one reply per batch, bound by (request, tile) to a sent tile.
        let index = if payload.len() == HEADER {
            let (request, tile) = (u64at(payload, 8), u64at(payload, 32));
            (0..tiles.len()).find(|i| requests[*i] == request && tiles[*i].tile == tile)
        } else {
            None
        };
        let Some(index) = index else {
            return Err(self.protocol());
        };
        let expected = Header {
            operation: Operation::Commit,
            request: requests[index],
            epoch: self.epoch,
            frame,
            tile: tiles[index].tile,
            arg0: 0,
            arg1: 0,
        };
        let reply =
            Reply::decode_version(payload, expected, BATCH_VERSION).map_err(|_| self.protocol())?;
        if let Err(error) = reply.status() {
            let cleanup = self.close().err();
            return Err(Error::Service { error, cleanup });
        }
        if index + 1 != tiles.len() || u64::from(reply.pixels()) != total {
            return Err(self.protocol());
        }
        // Evidence only: a failed clock read leaves the maximum unchanged.
        if let Ok(Some(now)) = self.transport.reply_deadline(0) {
            let ticks = now.saturating_sub(deadline - REPLY_DEADLINE_TICKS);
            self.counts.max_batch_ticks = self.counts.max_batch_ticks.max(ticks);
        }
        self.counts.committed_tiles = committed_tiles;
        self.counts.solid_tiles = solid_tiles;
        for tile in tiles {
            self.advance(frame, tile.tile + 1, geometry)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod counter_tests {
    use super::*;
    use nieuw_os_sdk_runtime::Handle;

    struct NoIo {
        closed: usize,
    }
    impl Transport for NoIo {
        fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), RuntimeError> {
            panic!("overflow must fail before send")
        }
        fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
            panic!("overflow must fail before receive")
        }
        fn yield_now(&mut self) -> Result<(), RuntimeError> {
            panic!("overflow must not yield")
        }
        fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
            self.closed += 1;
            Ok(())
        }
    }
    fn session() -> Session<NoIo> {
        let mut session = Session::new(
            NoIo { closed: 0 },
            2,
            11,
            SendEndpoint::from_handle(Handle::from_raw(0x1_0000_0001).unwrap()),
            ReceiveEndpoint::from_handle(Handle::from_raw(0x1_0000_0002).unwrap()),
            1,
        )
        .unwrap();
        session.geometry = Some(Geometry {
            width: 800,
            height: 600,
            epoch: 11,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width: 32,
                height: 8,
            },
        });
        session.retained = true;
        session.retained_base = Some(7);
        session.frame = 7;
        session.next_tile = 1;
        session
    }
    fn closed(session: &Session<NoIo>) {
        assert!(session.is_closed());
        assert_eq!(session.retained_base(), None);
        assert_eq!(session.transport.closed, 2);
    }
    #[test]
    fn transport_counter_overflow_fails_before_calls_and_clears_baseline() {
        for field in 0..3 {
            let mut session = session();
            match field {
                0 => session.counts.send_calls = u64::MAX,
                1 => session.counts.sent_messages = u64::MAX,
                _ => session.counts.sent_bytes = u64::MAX,
            }
            assert_eq!(session.geometry(), Err(Error::Exhausted));
            closed(&session);
        }
        let mut session = session();
        session.counts.receive_calls = u64::MAX;
        assert!(matches!(
            session.receive_reply(Header {
                operation: Operation::Info,
                request: 1,
                epoch: 11,
                frame: 0,
                tile: 0,
                arg0: 0,
                arg1: 0,
            }),
            Err(Error::Exhausted)
        ));
        closed(&session);
    }
    #[test]
    fn work_counter_overflow_fails_before_publication_and_clears_baseline() {
        for field in 0..3 {
            let mut session = session();
            match field {
                0 => session.counts.committed_tiles = u64::MAX,
                1 => session.counts.solid_tiles = u64::MAX,
                _ => session.counts.completed_frames = u64::MAX,
            }
            let rect = session.geometry.unwrap().rectangle(0).unwrap();
            assert_eq!(session.blit(8, 0, rect, &[0; 1024]), Err(Error::Exhausted));
            closed(&session);
            assert_eq!(session.counts.send_calls, 0);
        }
        for field in 0..3 {
            let mut session = session();
            match field {
                0 => session.counts.retained_runs = u64::MAX,
                1 => session.counts.retained_tiles = u64::MAX,
                _ => session.counts.completed_frames = u64::MAX,
            }
            assert_eq!(session.retain(8, 0, 1), Err(Error::Exhausted));
            closed(&session);
            assert_eq!(session.counts.send_calls, 0);
        }
    }
}

#[cfg(test)]
mod wait_tests {
    use super::*;
    use nieuw_os_sdk_runtime::Handle;

    /// A reply endpoint that never answers. `ready` turns every wait into a
    /// spurious wake instead of an elapsed deadline.
    struct Silent {
        now: u64,
        ready: bool,
        receives: u64,
        waits: u64,
        yields: u64,
    }
    impl Transport for Silent {
        fn send(&mut self, _: SendEndpoint, _: &Outgoing) -> Result<(), RuntimeError> {
            Ok(())
        }
        fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
            self.receives += 1;
            Err(RuntimeError::Kernel(-8))
        }
        fn yield_now(&mut self) -> Result<(), RuntimeError> {
            self.yields += 1;
            Ok(())
        }
        fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
            Ok(())
        }
        fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
            Ok(Some(self.now + ticks))
        }
        fn wait_receive(&mut self, _: ReceiveEndpoint, at: u64) -> Result<bool, RuntimeError> {
            self.waits += 1;
            if self.ready {
                self.now += 1;
            } else {
                self.now = self.now.max(at);
            }
            Ok(self.ready)
        }
    }
    fn geometry(ready: bool, budget: usize) -> Session<Silent> {
        let transport = Silent {
            now: 1000,
            ready,
            receives: 0,
            waits: 0,
            yields: 0,
        };
        let mut session = Session::new(
            transport,
            2,
            11,
            SendEndpoint::from_handle(Handle::from_raw(0x1_0000_0001).unwrap()),
            ReceiveEndpoint::from_handle(Handle::from_raw(0x1_0000_0002).unwrap()),
            budget,
        )
        .unwrap();
        assert_eq!(
            session.geometry(),
            Err(Error::Interrupted {
                delivery: Delivery::Enqueued,
                runtime: None,
                cleanup: None,
            })
        );
        assert!(session.is_closed());
        session
    }
    #[test]
    fn silent_reply_fails_at_the_deadline_after_one_final_receive() {
        let t = geometry(false, MAX_POLL_BUDGET).transport;
        assert_eq!(t.now, 1000 + REPLY_DEADLINE_TICKS);
        assert_eq!((t.waits, t.receives, t.yields), (1, 2, 0));
    }
    #[test]
    fn spurious_wakes_stay_bounded_by_the_poll_budget() {
        let t = geometry(true, 5).transport;
        assert_eq!((t.waits, t.receives, t.yields), (5, 5, 0));
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use nieuw_os_sdk_runtime::Handle;

    /// A reply endpoint that never answers. Each send call advances the clock
    /// by `step`; once `again_after` (or `fail_after`) sends were accepted,
    /// later sends meet `EAGAIN` (or a kernel error).
    #[derive(Default)]
    struct Clocked {
        now: u64,
        step: u64,
        no_deadline: bool,
        again_after: Option<u64>,
        fail_after: Option<u64>,
        sends: u64,
        accepted: u64,
        /// Accepted payloads per SUR1 version (index 1 and 2).
        versions: [u64; 3],
        /// Operation, tile and `arg0` of the last accepted payload.
        last: (u16, u64, u32),
        /// `reply_deadline(150)` reads, accepted sends at the last one, and
        /// `reply_deadline(0)` clock reads.
        deadline_reads: u64,
        deadline_read_at: u64,
        clock_reads: u64,
        receives: u64,
        waits: u64,
        yields: u64,
        wait_at: Option<u64>,
    }
    impl Transport for Clocked {
        fn send(&mut self, _: SendEndpoint, message: &Outgoing) -> Result<(), RuntimeError> {
            self.sends += 1;
            self.now += self.step;
            if self.again_after.is_some_and(|n| self.accepted >= n) {
                return Err(RuntimeError::Kernel(-8));
            }
            if self.fail_after.is_some_and(|n| self.accepted >= n) {
                return Err(RuntimeError::Kernel(-2));
            }
            self.accepted += 1;
            // The SUR1 payload starts at envelope byte 64.
            let p = &message.as_bytes()[64..];
            self.versions[usize::from(u16::from_le_bytes([p[4], p[5]])).min(2)] += 1;
            self.last = (
                u16::from_le_bytes([p[6], p[7]]),
                u64at(p, 32),
                u32::from_le_bytes([p[40], p[41], p[42], p[43]]),
            );
            Ok(())
        }
        fn receive(&mut self, _: ReceiveEndpoint) -> Result<Received, RuntimeError> {
            self.receives += 1;
            Err(RuntimeError::Kernel(-8))
        }
        fn yield_now(&mut self) -> Result<(), RuntimeError> {
            self.yields += 1;
            Ok(())
        }
        fn close(&mut self, _: Handle) -> Result<(), RuntimeError> {
            Ok(())
        }
        fn reply_deadline(&mut self, ticks: u64) -> Result<Option<u64>, RuntimeError> {
            if ticks == 0 {
                self.clock_reads += 1;
            } else {
                self.deadline_reads += 1;
                self.deadline_read_at = self.accepted;
            }
            Ok((!self.no_deadline).then_some(self.now + ticks))
        }
        fn wait_receive(&mut self, _: ReceiveEndpoint, at: u64) -> Result<bool, RuntimeError> {
            self.waits += 1;
            self.wait_at = Some(at);
            self.now = self.now.max(at);
            Ok(false)
        }
    }
    /// Past authenticated INFO, four 1024-byte tiles, clock at 1000.
    fn clocked(transport: Clocked, budget: usize) -> Session<Clocked> {
        let mut session = Session::new(
            Clocked {
                now: 1000,
                ..transport
            },
            2,
            11,
            SendEndpoint::from_handle(Handle::from_raw(0x1_0000_0001).unwrap()),
            ReceiveEndpoint::from_handle(Handle::from_raw(0x1_0000_0002).unwrap()),
            budget,
        )
        .unwrap();
        session.geometry = Some(Geometry {
            width: 800,
            height: 600,
            epoch: 11,
            assigned: Rectangle {
                x: 8,
                y: 24,
                width: 64,
                height: 16,
            },
        });
        session
    }
    const PIXELS: [u8; 1024] = [0; 1024];
    const COMMIT: u16 = Operation::Commit as u16;
    const ENQUEUED: Error = Error::Interrupted {
        delivery: Delivery::Enqueued,
        runtime: None,
        cleanup: None,
    };
    /// Enables batching, then sends tiles `0..count` of frame 1 as one batch.
    /// Each tile is seven messages: Begin, five chunks and Commit.
    fn batch(session: &mut Session<Clocked>, count: usize) -> Result<(), Error> {
        let geometry = session.geometry.unwrap();
        session.enable_batched().unwrap();
        session.transport.deadline_reads = 0;
        let tiles = [0, 1, 2].map(|tile| BatchTile {
            tile,
            rectangle: geometry.rectangle(tile).unwrap(),
            pixels: &PIXELS,
        });
        session.blit_batch(1, &tiles[..count])
    }
    fn unconfirmed(session: &Session<Clocked>) {
        assert!(session.is_closed());
        assert_eq!((session.frame, session.next_tile), (0, 0));
        assert_eq!(session.counts().committed_tiles, 0);
    }
    #[test]
    fn b1_batch_reply_wait_uses_the_deadline_read_before_the_first_begin() {
        let mut session = clocked(
            Clocked {
                step: 1,
                ..Clocked::default()
            },
            MAX_POLL_BUDGET,
        );
        assert_eq!(batch(&mut session, 2), Err(ENQUEUED));
        unconfirmed(&session);
        let t = &session.transport;
        assert_eq!((t.accepted, t.versions), (14, [0, 0, 14]));
        assert_eq!(t.last, (COMMIT, 1, 0));
        // One deadline read, before any send; one clock read before tile 1.
        assert_eq!(
            (t.deadline_reads, t.deadline_read_at, t.clock_reads),
            (1, 0, 1)
        );
        // The sends moved the clock to 1014; a deadline read after the closing
        // Commit would be 1164.
        assert_eq!(t.wait_at, Some(1000 + REPLY_DEADLINE_TICKS));
        assert_eq!(t.now, 1000 + REPLY_DEADLINE_TICKS);
        assert_eq!((t.waits, t.receives, t.yields), (1, 2, 0));
    }
    #[test]
    fn b2_eagain_retries_end_at_the_batch_deadline_before_the_poll_budget() {
        let mut session = clocked(
            Clocked {
                step: 10,
                again_after: Some(7),
                ..Clocked::default()
            },
            MAX_POLL_BUDGET,
        );
        assert_eq!(batch(&mut session, 2), Err(ENQUEUED));
        unconfirmed(&session);
        let t = &session.transport;
        // Tile 0 was accepted; tile 1's Begin met EAGAIN from 1080 until 1150.
        assert_eq!((t.accepted, t.sends, t.yields), (7, 15, 7));
        assert_eq!(t.now, 1000 + REPLY_DEADLINE_TICKS);
        // One read before tile 1, one per EAGAIN; no reply wait.
        assert_eq!((t.deadline_reads, t.clock_reads), (1, 9));
        assert_eq!((t.receives, t.waits), (0, 0));
    }
    #[test]
    fn b2a_no_later_tile_starts_after_the_batch_deadline() {
        let mut session = clocked(
            Clocked {
                step: 22,
                ..Clocked::default()
            },
            MAX_POLL_BUDGET,
        );
        assert_eq!(batch(&mut session, 3), Err(ENQUEUED));
        unconfirmed(&session);
        let t = &session.transport;
        // The sends stop at tile 0's deferred Commit, sent at 1154.
        assert_eq!((t.accepted, t.sends), (7, 7));
        assert_eq!(t.last, (COMMIT, 0, 1));
        assert_eq!(t.clock_reads, 1);
        assert_eq!((t.receives, t.waits, t.yields), (0, 0, 0));
    }
    #[test]
    fn b2b_delivery_is_enqueued_once_any_message_of_the_batch_was_sent() {
        let mut session = clocked(
            Clocked {
                step: 10,
                again_after: Some(0),
                ..Clocked::default()
            },
            MAX_POLL_BUDGET,
        );
        assert_eq!(
            batch(&mut session, 2),
            Err(Error::Interrupted {
                delivery: Delivery::NotEnqueued,
                runtime: None,
                cleanup: None,
            })
        );
        unconfirmed(&session);
        assert_eq!(
            (session.transport.accepted, session.transport.sends),
            (0, 15)
        );
        let mut session = clocked(
            Clocked {
                fail_after: Some(7),
                ..Clocked::default()
            },
            MAX_POLL_BUDGET,
        );
        assert_eq!(
            batch(&mut session, 2),
            Err(Error::Interrupted {
                delivery: Delivery::Enqueued,
                runtime: Some(RuntimeError::Kernel(-2)),
                cleanup: None,
            })
        );
        unconfirmed(&session);
        assert_eq!(session.transport.accepted, 7);
    }
    #[test]
    fn b4_without_a_reply_deadline_enable_batched_fails_and_the_session_stays_per_tile() {
        let mut session = clocked(
            Clocked {
                no_deadline: true,
                ..Clocked::default()
            },
            3,
        );
        assert_eq!(session.enable_batched(), Err(Error::Configuration));
        assert!(!session.batched && !session.is_closed());
        let rectangle = session.geometry.unwrap().rectangle(0).unwrap();
        let tile = BatchTile {
            tile: 0,
            rectangle,
            pixels: &PIXELS,
        };
        assert_eq!(session.blit_batch(1, &[tile]), Err(Error::Configuration));
        assert_eq!(session.transport.sends, 0);
        // The per-tile exchange still runs, in version 1, polling for its reply.
        assert_eq!(session.blit(1, 0, rectangle, &PIXELS), Err(ENQUEUED));
        let t = &session.transport;
        assert_eq!(t.versions, [0, 7, 0]);
        assert_eq!((t.waits, t.receives, t.yields), (0, 3, 3));
        // Control: the same transport with a deadline enables batching.
        let mut session = clocked(Clocked::default(), 3);
        assert_eq!(session.enable_batched(), Ok(()));
        assert!(session.batched);
    }
    #[test]
    fn b4a_a_failed_batch_deadline_read_fails_closed_before_any_send() {
        let mut session = clocked(Clocked::default(), 3);
        session.enable_batched().unwrap();
        session.transport.no_deadline = true;
        let tile = BatchTile {
            tile: 0,
            rectangle: session.geometry.unwrap().rectangle(0).unwrap(),
            pixels: &PIXELS,
        };
        let not_enqueued = Error::Interrupted {
            delivery: Delivery::NotEnqueued,
            runtime: None,
            cleanup: None,
        };
        assert_eq!(session.blit_batch(1, &[tile]), Err(not_enqueued));
        unconfirmed(&session);
        assert_eq!(session.transport.sends, 0);
    }
    #[test]
    fn v1_blit_reads_one_reply_deadline_after_its_commit_and_no_clock() {
        let mut session = clocked(Clocked::default(), MAX_POLL_BUDGET);
        let rectangle = session.geometry.unwrap().rectangle(0).unwrap();
        assert_eq!(session.blit(1, 0, rectangle, &PIXELS), Err(ENQUEUED));
        let t = &session.transport;
        assert_eq!((t.versions, t.last), ([0, 7, 0], (COMMIT, 0, 0)));
        assert_eq!(
            (t.deadline_reads, t.deadline_read_at, t.clock_reads),
            (1, 7, 0)
        );
        assert_eq!(t.wait_at, Some(1000 + REPLY_DEADLINE_TICKS));
    }
}
