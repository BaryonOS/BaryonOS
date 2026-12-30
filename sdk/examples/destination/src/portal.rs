#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! S09 R5 test-only transfer portal of kernel case 39 (`dest-export`,
//! S09-DESTINATION-SERVICE.md 4.3, 7): receives SEND on operation lane 1
//! from the dialog, exports volume domain 0 with `volume_core::archive::export`
//! through its read-only volume binding (4.1/4.2), and uploads the stream as
//! one entry with CREATE, APPEND and SEAL on that lane. It exists only with
//! `test-dest-id`, like the dialog.
//!
//! Startup words: 32 volume epoch, 56 RECV on its destination reply endpoint,
//! 64 RECV on its dialog-to-portal endpoint, 72 SEND on the volume domain-0
//! ingress, 80 RECV on its volume reply endpoint, 160 dialog PID, 168
//! destination service PID, 176 volume service PID. Report words: 600 entry,
//! 608 length, 616 trailer FNV, 648 failure (0 none); 40 status 1 on a pass,
//! 2 on a failure, so the kernel fails the run.
//! Case 42 instead reads sealed entry 2, verifies and restores it to a new
//! volume. Words 608 and 616 report restored and conflicting slot masks.
//! Word 680 counts the three volume binding refusals (N19 or N20).
//! Case 43 has no volume binding. Its VERIFY of entry 2 reports the source
//! generation and object count in words 608 and 616, respectively.
//!
//! `export-tail` (case 40) keeps the portal for the UNBIND and revoke tail and
//! adds its own refusal probes (see `tail`); report word 656 is their count.
//! `export-badseal` (red control) flips the first archive byte before APPEND,
//! so only the SEAL verifier can refuse the entry (code 318, Corrupt).
//! N15 reports APPEND Full in word 600. Finishing the export instead fails with 911.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("dest-portal is only for the Baryon OS x86_64-unknown-none target");

#[path = "../../volume-docs/src/support.rs"]
mod support;

use destination_core::{wire::SIZE, Status as DestStatus};
#[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
use destination_native::export::Upload;
use destination_native::export::{Lane, GENERATION};
use nieuw_os_sdk_runtime::{native, Handle, Outgoing, ReceiveEndpoint, Rights, SendEndpoint};
#[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
use volume_core::archive::{self, Sink};
#[cfg(not(feature = "export-verify"))]
use volume_core::{
    client::{Client, Transport},
    wire, Status,
};

const POLL_LIMIT: usize = 2_000_000;
/// The destination wire tag of the service and the dialog.
const TAG: u64 = 1;
#[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
const LABEL: &[u8] = b"dest-export";

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| fail(10))
}

/// Codes: 10 bad handle; 12 no message; 14 a hand-over that is not exactly
/// SEND on one lane from the dialog; 15 panic; 100 + n a destination status
/// -n of CREATE, 200 + n of APPEND during the export, 300 + n of SEAL.
/// 400 + n reports volume status -n when export fails without an APPEND refusal.
fn fail(code: u64) -> ! {
    support::put(648, code);
    support::put(40, 2);
    native::exit(0)
}

/// Sends `message`, retrying only while the queue is full.
fn send(endpoint: SendEndpoint, message: &Outgoing) -> bool {
    for _ in 0..POLL_LIMIT {
        match native::send(endpoint, message) {
            Ok(()) => return true,
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return false,
        }
    }
    false
}

/// The next message on `endpoint` from `sender`, or `None` on any shape error.
fn reply(endpoint: ReceiveEndpoint, sender: u64, tag: u64) -> Option<[u8; SIZE]> {
    for _ in 0..POLL_LIMIT {
        match native::receive(endpoint) {
            Ok(message) => {
                let caps = message.cap_count() != 0;
                if caps {
                    let _ = native::close_received_caps(&message);
                }
                if caps
                    || message.sender() != sender
                    || message.tag() != tag
                    || message.payload().len() != SIZE
                {
                    return None;
                }
                let mut body = [0; SIZE];
                body.copy_from_slice(message.payload());
                return Some(body);
            }
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return None,
        }
    }
    None
}

/// The bound operation lane; replies come on the portal's own endpoint.
struct DestLane {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

impl Lane for DestLane {
    fn call(&mut self, request: &[u8; SIZE]) -> Result<[u8; SIZE], DestStatus> {
        let message = Outgoing::new(TAG, request).map_err(|_| DestStatus::Protocol)?;
        if !send(self.send, &message) {
            return Err(DestStatus::Protocol);
        }
        reply(self.receive, self.service, TAG).ok_or(DestStatus::Protocol)
    }
}

/// The volume service through the domain-0 binding.
#[cfg(not(feature = "export-verify"))]
struct Volume {
    send: SendEndpoint,
    receive: ReceiveEndpoint,
    service: u64,
}

#[cfg(not(feature = "export-verify"))]
impl Transport for Volume {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let message = Outgoing::new(wire::TAG, request).map_err(|_| Status::Protocol)?;
        if !send(self.send, &message) {
            return Err(Status::Protocol);
        }
        for _ in 0..POLL_LIMIT {
            match native::receive(self.receive) {
                Ok(reply) => {
                    let caps = reply.cap_count() != 0;
                    if caps {
                        let _ = native::close_received_caps(&reply);
                    }
                    if caps
                        || reply.sender() != self.service
                        || reply.tag() != wire::TAG
                        || reply.payload().len() != wire::SIZE
                    {
                        // Never resend: the request may have been handled.
                        return Err(Status::Unknown);
                    }
                    let mut body = [0; wire::SIZE];
                    body.copy_from_slice(reply.payload());
                    return Ok(body);
                }
                Err(error) if error.is_again() => {
                    let _ = native::yield_now();
                }
                Err(_) => return Err(Status::Unknown),
            }
        }
        Err(Status::Unknown)
    }
}

/// The archive stream into the entry; the first destination failure is kept.
#[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
struct Entry {
    upload: Upload<DestLane>,
    error: Option<DestStatus>,
    /// Bytes put so far (the red control alters byte 0 only).
    #[cfg(feature = "export-badseal")]
    offset: u64,
}

#[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
impl Sink for Entry {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Status> {
        #[cfg(feature = "export-badseal")]
        let bytes = {
            let skip = usize::from(self.offset == 0 && !bytes.is_empty());
            self.offset += bytes.len() as u64;
            if skip == 1 {
                self.upload.put(&[bytes[0] ^ 1]).map_err(|status| {
                    self.error = Some(status);
                    Status::Io
                })?;
            }
            &bytes[skip..]
        };
        self.upload.put(bytes).map_err(|status| {
            self.error = Some(status);
            Status::Io
        })
    }
}

fn code(base: u64, status: DestStatus) -> u64 {
    base + (-(status as i32)) as u64
}

// FINAL_A in volume-docs: slot 1 holds the same 129-byte note after restore.
#[cfg(not(feature = "export-verify"))]
const PROBE_SLOT: u64 = 1;

#[cfg(not(feature = "export-verify"))]
fn snapshot(client: &mut Client<Volume>) -> (volume_core::client::Stat, [u8; 129]) {
    let stat = client.stat(PROBE_SLOT).unwrap_or_else(|_| fail(901));
    let mut bytes = [0; 129];
    if stat.length != bytes.len()
        || client.read(PROBE_SLOT, stat.revision, stat.length, |at, part| {
            bytes[at..at + part.len()].copy_from_slice(part);
        }) != Ok(bytes.len())
    {
        fail(902);
    }
    (stat, bytes)
}

#[cfg(not(feature = "export-verify"))]
fn probe_binding(client: &mut Client<Volume>) {
    let before = snapshot(client);
    let revision = before.0.revision;
    #[cfg(not(feature = "export-restore"))]
    {
        // Zero streamed bytes exercises BEGIN alone, even on an unexpected grant.
        if client.write_partial(PROBE_SLOT, revision, b"Probe", 1, 0, |_, _| fail(903))
            != Err(Status::Access)
        {
            fail(903);
        }
        if client.meta(PROBE_SLOT, revision, 0, 0, 0) != Err((Status::Access, 0)) {
            fail(904);
        }
    }
    if client.delete(PROBE_SLOT, revision) != Err((Status::Access, 0)) {
        fail(905);
    }
    #[cfg(feature = "export-restore")]
    {
        if client.rename(PROBE_SLOT, revision, b"Probe") != Err(Status::Access) {
            fail(906);
        }
        // A valid COMMIT without a matching BEGIN, outside the client's ID sequence.
        let mut commit = wire::Header::new(wire::COMMIT, u64::MAX, client.epoch, PROBE_SLOT);
        commit.revision = revision;
        commit.aux = before.0.length as u64;
        if client.exchange(&commit, &[]).map(|(reply, _)| reply.status) != Ok(Status::Access as i32)
        {
            fail(907);
        }
    }
    if snapshot(client) != before {
        fail(908);
    }
    support::put(680, 3);
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    let dest_reply = ReceiveEndpoint::from_handle(handle(support::word(56)));
    let hand = ReceiveEndpoint::from_handle(handle(support::word(64)));
    #[cfg(feature = "export-verify")]
    if support::word(72) != 0 || support::word(80) != 0 || support::word(176) != 0 {
        fail(650);
    }
    #[cfg(not(feature = "export-verify"))]
    let volume = Volume {
        send: SendEndpoint::from_handle(handle(support::word(72))),
        receive: ReceiveEndpoint::from_handle(handle(support::word(80))),
        service: support::word(176),
    };
    let (dialog, service) = (support::word(160), support::word(168));
    // 4.3: the dialog hands over SEND on one lane and tells the generation.
    let mut given = None;
    for _ in 0..POLL_LIMIT {
        match native::receive(hand) {
            Ok(message) => {
                given = Some(message);
                break;
            }
            // Only an empty queue is worth waiting for.
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => fail(12),
        }
    }
    let given = given.unwrap_or_else(|| fail(12));
    let lane = match given.cap(0) {
        Some(cap)
            if given.cap_count() == 1
                && cap.rights == Rights::SEND
                && given.sender() == dialog
                && given.tag() == TAG
                && given.payload() == GENERATION.to_le_bytes() =>
        {
            SendEndpoint::from_handle(cap.handle)
        }
        _ => {
            let _ = native::close_received_caps(&given);
            fail(14)
        }
    };
    let destination = DestLane {
        send: lane,
        receive: dest_reply,
        service,
    };
    #[cfg(feature = "export-verify")]
    verify(destination);
    #[cfg(feature = "export-restore")]
    restore(destination, volume);
    #[cfg(not(any(feature = "export-restore", feature = "export-verify")))]
    {
        #[cfg(feature = "export-tail")]
        let mut probes = tail::before(dest_reply, hand, &volume, lane);
        let mut client = Client::new(volume, support::word(32), 1);
        probe_binding(&mut client);
        let upload = Upload::create(destination, GENERATION, LABEL)
            .unwrap_or_else(|status| fail(code(100, status)));
        let mut entry = Entry {
            upload,
            error: None,
            #[cfg(feature = "export-badseal")]
            offset: 0,
        };
        if let Err(status) = archive::export(&mut client, 0, &mut entry) {
            match entry.error {
                // N15 succeeds only on a real APPEND refusal, before SEAL.
                #[cfg(feature = "export-full")]
                Some(DestStatus::Full) if status == Status::Io => {
                    support::put(600, DestStatus::Full as i32 as u64);
                    pass()
                }
                Some(refused) => fail(code(200, refused)),
                // No append was refused: the volume side failed, so report it as such.
                None => fail(400 + (-(status as i32)) as u64),
            }
        }
        if cfg!(feature = "export-full") {
            fail(911);
        }
        let sealed = entry
            .upload
            .seal()
            .unwrap_or_else(|status| fail(code(300, status)));
        support::put(600, sealed.entry);
        support::put(608, sealed.length);
        support::put(616, sealed.trailer);
        #[cfg(feature = "export-tail")]
        {
            let mut lane = DestLane {
                send: lane,
                receive: dest_reply,
                service,
            };
            // The tail stays alive across UNBIND. Release both volume handles
            // before the dialog is allowed to end the destination lane.
            native::close(client.transport.send.handle()).unwrap_or_else(|_| fail(909));
            native::close(client.transport.receive.handle()).unwrap_or_else(|_| fail(910));
            probes += tail::after(&mut lane, &sealed);
            support::put(656, probes);
        }
    }
    pass()
}

fn pass() -> ! {
    support::put(648, 0);
    support::put(40, 1);
    native::exit(0)
}

#[cfg(feature = "export-verify")]
fn verify(mut lane: DestLane) {
    use destination_native::restore::{verify, VerifyError};
    let reply = verify(&mut lane, GENERATION, 2).unwrap_or_else(|error| match error {
        VerifyError::Append => fail(651),
        VerifyError::Read => fail(652),
        VerifyError::Destination(status) => fail(code(600, status)),
    });
    support::put(600, 2);
    support::put(608, reply.aux);
    support::put(616, u64::from(reply.count));
}

#[cfg(feature = "export-restore")]
fn restore(mut lane: DestLane, volume: Volume) {
    use destination_core::wire::{self, Header};
    use destination_native::restore::{restore, Error};
    use volume_core::{archive, CHUNK, COLLECTIONS, MAX_LENGTH, PER_DOMAIN, QUOTA};

    // Both entries exist. The lane for entry 2 must return no bytes for
    // entry 1 and must not consume ID 1, which LIST will use next.
    let mut probe = Header::new(wire::READ, 1, GENERATION, 1);
    probe.aux = 1;
    let reply = lane
        .call(&wire::encode(&probe, &[]))
        .unwrap_or_else(|status| fail(code(500, status)));
    probe.aux = 0;
    probe.status = DestStatus::Access as i32;
    if reply != wire::encode(&probe, &[]) {
        fail(501);
    }

    // One v1 domain, bounded by the source volume's live chunk quota.
    const CAPACITY: usize = archive::HEADER
        + COLLECTIONS * archive::COLLECTION_RECORD
        + PER_DOMAIN * archive::OBJECT_RECORD
        + QUOTA * CHUNK
        + archive::TRAILER;
    let mut client = Client::new(volume, support::word(32), 1);
    let report = restore(
        &mut lane,
        GENERATION,
        2,
        &mut [0; CAPACITY],
        &mut [0; MAX_LENGTH],
        &mut client,
        0,
    )
    .unwrap_or_else(|error| match error {
        Error::Destination(status) => fail(code(600, status)),
        Error::Verify(status) => fail(700 + (-(status as i32)) as u64),
        Error::Restore(status, _) => fail(800 + (-(status as i32)) as u64),
    });
    support::put(600, 2);
    support::put(608, u64::from(report.restored));
    support::put(616, u64::from(report.conflicts));
    if report.restored & (1 << PROBE_SLOT) == 0
        || report.conflicts | report.bare | report.uncollected != 0
    {
        fail(900);
    }
    probe_binding(&mut client);
}

/// Case 40 (S09-DESTINATION-SERVICE.md 4.3, 7): refusals the portal must
/// meet outside its grant. A probe that is not refused with exactly the
/// expected code fails with 1000 * probe + the code it got.
#[cfg(feature = "export-tail")]
mod tail {
    use super::{fail, native, support, DestLane, Volume, POLL_LIMIT, TAG};
    use destination_core::wire::{self, Header};
    use destination_native::{
        export::{Lane, Sealed, GENERATION, LANE},
        TEST_ID,
    };
    use nieuw_os_sdk_runtime::{
        Capability, Error, Handle, Outgoing, ReceiveEndpoint, Rights, SendEndpoint,
    };

    /// capability_core: Access (a right the handle lacks), BadHandle (not in
    /// this process's table), Revoked (a revoked delegation).
    const ACCESS: i16 = -5;
    const BAD_HANDLE: i16 = -4;
    const REVOKED: i16 = -10;
    /// destination Status::Access.
    const DENIED: i32 = -5;
    /// Above every request ID of the upload (one per APPEND, a few hundred).
    const FIRST_PROBE: u64 = 1_000_000;

    fn refused<T>(result: Result<T, Error>, want: i16, probe: u64) {
        match result {
            Err(Error::Kernel(code)) if code == want => {}
            Err(Error::Kernel(code)) => fail(1000 * probe + u64::from(code.unsigned_abs())),
            _ => fail(1000 * probe),
        }
    }

    fn message(body: &[u8]) -> Outgoing {
        Outgoing::new(TAG, body).unwrap_or_else(|_| fail(11))
    }

    /// Publishes `phase` (word 456) and waits until the kernel gate (word
    /// 464, the dialog's phase) reaches it.
    fn phase(phase: u64) {
        support::put(456, phase);
        for _ in 0..POLL_LIMIT {
            if support::word(464) >= phase {
                return;
            }
            let _ = native::yield_now();
        }
        fail(13);
    }

    /// Kernel refusals on handles it does not hold or holds without the
    /// right: SEND on the values naming the control lane, lanes 2 and 3 and
    /// the volume's domain-1 endpoints elsewhere (words 184-216, checked by
    /// the kernel not to resolve here); SEND on its three RECV handles, RECV
    /// on its volume SEND; on the lane it got: RECV, derive, revoke, and SEND
    /// with the lane itself attached. Returns the probe count.
    pub(super) fn before(
        reply: ReceiveEndpoint,
        hand: ReceiveEndpoint,
        volume: &Volume,
        lane: SendEndpoint,
    ) -> u64 {
        let info = wire::encode(&Header::new(wire::INFO, FIRST_PROBE, GENERATION, 0), &[]);
        let info = message(&info);
        let mut probe = 0;
        for offset in [184, 192, 200, 208, 216] {
            // 0: the kernel found the value naming a portal handle as well.
            if support::word(offset) == 0 {
                continue;
            }
            probe += 1;
            let raw = Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(10));
            refused(
                native::send(SendEndpoint::from_handle(raw), &info),
                BAD_HANDLE,
                probe,
            );
        }
        for own in [reply.handle(), hand.handle(), volume.receive.handle()] {
            probe += 1;
            refused(
                native::send(SendEndpoint::from_handle(own), &info),
                ACCESS,
                probe,
            );
        }
        probe += 1;
        let ingress = ReceiveEndpoint::from_handle(volume.send.handle());
        refused(native::receive(ingress), ACCESS, probe);
        probe += 1;
        refused(
            native::receive(ReceiveEndpoint::from_handle(lane.handle())),
            ACCESS,
            probe,
        );
        probe += 1;
        refused(native::derive(lane.handle(), Rights::SEND), ACCESS, probe);
        probe += 1;
        refused(native::revoke(lane.handle()), ACCESS, probe);
        probe += 1;
        let mut carried = message(&[]);
        carried
            .push_cap(Capability {
                handle: lane.handle(),
                rights: Rights::SEND,
            })
            .unwrap_or_else(|_| fail(11));
        refused(native::send(lane, &carried), ACCESS, probe);
        probe
    }

    /// The service's refusals after SEAL, then the tail: while bound, INFO
    /// answers and BIND, APPEND and CREATE are refused (4.3: one entry per
    /// binding, the portal cannot bind); after the dialog's UNBIND (gate 1)
    /// INFO is refused, the lane state released; after its revoke (gate 2)
    /// the kernel refuses the SEND itself. Returns the refusal count.
    pub(super) fn after(lane: &mut DestLane, sealed: &Sealed) -> u64 {
        let mut id = FIRST_PROBE;
        let mut call = |mut header: Header, data: &[u8], want: i32, probe: u64| {
            id += 1;
            header.request_id = id;
            let body = lane
                .call(&wire::encode(&header, data))
                .unwrap_or_else(|_| fail(1000 * probe + 999));
            let reply = wire::header(&body);
            if u16::from_le_bytes([body[0], body[1]]) != wire::VERSION
                || reply.operation != header.operation
                || reply.request_id != id
                || reply.epoch != header.epoch
                || reply.entry != header.entry
            {
                fail(1000 * probe + 998);
            }
            if reply.status != want {
                fail(1000 * probe + u64::from(reply.status.unsigned_abs()));
            }
        };
        let info = Header::new(wire::INFO, 0, GENERATION, 0);
        call(info, &[], 0, 21);
        let mut bind = Header::new(wire::BIND, 0, GENERATION, 0);
        bind.count = LANE;
        bind.name_length = wire::BIND_EXPORT;
        bind.aux = GENERATION + 1;
        bind.length = TEST_ID.len() as u32;
        call(bind, &TEST_ID, DENIED, 22);
        let mut append = Header::new(wire::APPEND, 0, GENERATION, sealed.entry);
        append.offset = sealed.length;
        append.length = 1;
        call(append, &[0], DENIED, 23);
        let mut create = Header::new(wire::CREATE, 0, GENERATION, 0);
        create.length = super::LABEL.len() as u32;
        create.name_length = create.length;
        call(create, super::LABEL, DENIED, 24);
        phase(1);
        call(info, &[], DENIED, 25);
        phase(2);
        id += 1;
        let request = wire::encode(&Header::new(wire::INFO, id, GENERATION, 0), &[]);
        refused(native::send(lane.send, &message(&request)), REVOKED, 26);
        // Three refusals while bound, one after UNBIND, one after the revoke.
        5
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(15)
}
