#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Native M6e volume service. It owns exactly one scoped block capability
//! and two kernel-bound ingress endpoints (three with the system domain, four
//! with protected projects); the endpoint a request arrives on is its only
//! domain authority. Document apps share the second ingress with init and are
//! told apart by the sender that the kernel stamps. All volume policy lives in
//! `volume-core`.

#[cfg(not(all(target_arch = "x86_64", target_os = "none")))]
compile_error!("volume-service is only for the Baryon OS x86_64-unknown-none target");

mod disk;
mod support;

/// TEST-only volume-service fault for the NAS fault stages (P04 box 5). The
/// `test-volume-fault` feature exists only on `services/nas/native-probe`;
/// the normal NAS, S09 and volume-docs builds compile the empty variant,
/// which never reads startup word 112.
#[cfg(feature = "test-volume-fault")]
mod fault {
    use crate::support;
    use volume_core::{wire, Status};

    /// Startup word 112: 0 disarmed, 1 the first PURGE, 2 the first COMMIT.
    pub struct Arm {
        operation: Option<u16>,
        attempts: u64,
    }

    impl Arm {
        pub fn read() -> Self {
            let operation = match support::word(112) {
                0 => None,
                1 => Some(wire::PURGE),
                2 => Some(wire::COMMIT),
                _ => crate::startup_error(Status::Invalid),
            };
            Self {
                operation,
                attempts: 0,
            }
        }

        /// Word 200 counts every armed-operation request on the first
        /// ingress, so the kernel can see a retry. Only the first is answered
        /// `Io`, before any device or store access; later ones run normally.
        pub fn fire(
            &mut self,
            domain: usize,
            token_bound: bool,
            body: &[u8; wire::SIZE],
            epoch: u64,
        ) -> Option<[u8; wire::SIZE]> {
            let header = wire::header(body);
            if domain != 0 || token_bound || self.operation != Some(header.operation) {
                return None;
            }
            self.attempts += 1;
            support::put(200, self.attempts);
            (self.attempts == 1).then(|| wire::error_reply(&header, epoch, Status::Io, 0))
        }
    }
}

#[cfg(not(feature = "test-volume-fault"))]
mod fault {
    use volume_core::wire;

    pub struct Arm;

    impl Arm {
        pub fn read() -> Self {
            Self
        }

        #[inline(always)]
        pub fn fire(
            &mut self,
            _: usize,
            _: bool,
            _: &[u8; wire::SIZE],
            _: u64,
        ) -> Option<[u8; wire::SIZE]> {
            None
        }
    }
}

use core::cell::UnsafeCell;
use disk::{status, tick, NativeDisk, POLL_LIMIT};
use nieuw_os_sdk_runtime::{
    native, peer::Peer, supports_ipc_wait, BlockDevice, Handle, Outgoing, ReceiveEndpoint,
    SendEndpoint, WaitCondition, IPC_WAIT_HORIZON_TICKS,
};
use volume_core::{
    foreign,
    service::{accept, identify, sender_of, Binding, Service},
    upload, wire, Disk, Status, DOCUMENT_APPS, PROJECT_DOMAIN, SECTOR, VOLUME_SECTORS,
    VOLUME_SECTORS_V4, VOLUME_SECTORS_V5,
};

fn evidence(service: &Service) {
    let c = service.counters;
    support::put(128, service.table().generation);
    for (offset, value) in [
        (304, c.commits),
        (312, c.chunk_allocations),
        (320, c.data_sectors),
        (328, c.table_writes),
        (336, c.flushes),
        (344, c.read_sectors),
        (352, c.rejected),
        (360, c.aborted_sessions),
        (368, c.unknown),
        (384, c.transactions),
        (392, c.restores),
    ] {
        support::put(offset, value);
    }
    support::put(376, u64::from(service.uncertain()));
}

// Keep recovery's table copies out of the long-lived serving frame: inlined,
// they stay on the private stack under every request, and with the S09 L2
// install session linked in the deepest commit path then overflows it.
#[inline(never)]
fn recover(
    service: &mut Service,
    disk: &mut NativeDisk,
    sectors: u64,
    head_checked: bool,
) -> Result<bool, Status> {
    if head_checked {
        // The kernel supplies this count only for a confirmed data partition.
        // Keep a foreign head refused without probing beyond the old scope.
        let count = support::word(432);
        if count != 0 && !service.refused() {
            use volume_core::table::{select_v7, Selection};
            let selection = select_v7(count, |sector| {
                let mut header = [0; SECTOR];
                disk.read(sector, &mut header)?;
                Ok(header)
            })?;
            let scope = if selection == Selection::Legacy {
                sectors
            } else {
                count
            };
            // Exchange the volume probe, not the separate device head grant.
            // Shutdown closes the active handle from this same startup word.
            let probe = BlockDevice::from_handle(handle(support::word(48)));
            let selected = native::select_volume(probe, scope).map_err(status)?;
            support::put(48, selected.handle().raw());
            *disk = NativeDisk::new(selected).with_read_pair(
                support::word(464) == nieuw_os_sdk_runtime::block::READ_RUN_MAX as u64,
            );
            match selection {
                Selection::Legacy => return service.mount_or_refuse(disk, sectors),
                Selection::ExistingLarge => service.expect_volume(),
                Selection::Large => {}
            }
            let id = u128::from(support::word(440)) | (u128::from(support::word(448)) << 64);
            return service.mount_large(disk, count, id.to_le_bytes());
        }
        service.mount_or_refuse(disk, sectors)
    } else {
        service.mount_scoped(disk, sectors).map(|()| false)
    }
}

struct State(UnsafeCell<Service>);
// SAFETY: a single thread takes it once, in the entry that never returns.
unsafe impl Sync for State {}
static STATE: State = State(UnsafeCell::new(Service::EMPTY));

/// #1209: what device sectors 0 to 3 hold, read through the separate
/// read-only probe grant in word 216. Only `Blank` may be formatted; a failed
/// read is `Unreadable`: the service must never format what it cannot see.
#[inline(never)]
fn device_head(probe: u64) -> foreign::Content {
    let mut disk = NativeDisk::new(BlockDevice::from_handle(handle(probe)));
    let mut sectors = [[0; SECTOR]; 4];
    for (sector, buffer) in sectors.iter_mut().enumerate() {
        if disk.read(sector as u64, buffer).is_err() {
            return foreign::Content::Unreadable;
        }
    }
    foreign::head(&sectors)
}

/// #1209: what an unclaimed scope holds at the known signature locations,
/// read through the volume grant (device sector `s` is scope index
/// `s - HEAD_SECTORS`). Reads only.
#[inline(never)]
fn device_scope(disk: &mut NativeDisk) -> foreign::Content {
    let mut sectors = [[0; SECTOR]; foreign::SCOPE_SECTORS.len()];
    for (sector, buffer) in foreign::SCOPE_SECTORS.iter().zip(sectors.iter_mut()) {
        if disk.read(sector - foreign::HEAD_SECTORS, buffer).is_err() {
            return foreign::Content::Unreadable;
        }
    }
    foreign::scope(&sectors)
}

fn startup_error(code: Status) -> ! {
    support::put(232, code as i32 as i64 as u64);
    support::put(192, 9);
    // Keep running without serving: the kernel observes the refusal.
    loop {
        tick();
        let _ = native::yield_now();
    }
}

fn handle(raw: u64) -> Handle {
    Handle::from_raw(raw).unwrap_or_else(|_| startup_error(Status::Invalid))
}

fn send(endpoint: SendEndpoint, tag: u64, body: &[u8; wire::SIZE], attempts: usize) {
    let Ok(message) = Outgoing::new(tag, body) else {
        startup_error(Status::Protocol);
    };
    for _ in 0..attempts {
        tick();
        match native::send(endpoint, &message) {
            Ok(()) => return,
            Err(error) if error.is_again() => {
                let _ = native::yield_now();
            }
            Err(_) => return,
        }
    }
}

#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    if native::check_abi().is_err() {
        startup_error(Status::NoSys);
    }
    let idle_wait =
        supports_ipc_wait(native::abi_info().unwrap_or_else(|_| startup_error(Status::NoSys)));
    let epoch = support::word(32);
    // Explicit mount mode from the bootstrap; the block capability separately
    // enforces the same boundary (READ only) for read-only mounts.
    // The R5 TEST kernel sets bit 1. Refuse either service/profile mismatch
    // before recovery. A global read-only mount alone could mask Full access.
    let read_only = match (support::word(120), cfg!(feature = "r5-portal")) {
        (0, false) | (2, true) => false,
        (1, false) | (3, true) => true,
        _ => startup_error(Status::Invalid),
    };
    // The kernel gives no right when it refused the disk. The TEST portal
    // ends its case on a silent service.
    let block = support::word(48);
    let no_disk = block == 0 && !cfg!(feature = "r5-portal");
    // Nothing uses the stand-in: every request is refused before it reaches the disk.
    let device = BlockDevice::from_handle(handle(if no_disk { support::word(56) } else { block }));
    // Optional ingresses; zero = absent. The system domain (desktop settings,
    // #1198) as receive, reply send and client PID, then protected projects, which
    // need the system domain. The project service can end and start again, so there
    // the ingress alone says that the domain is served.
    let ingresses = match ([144, 152, 184].map(support::word), support::word(264)) {
        ([0, 0, 0], 0) => 2,
        (_, 0) => 3,
        ([0, 0, 0], _) => startup_error(Status::Invalid),
        _ => 4,
    };
    // Absent, the second ingress's words fill the unused entries.
    let at = |domain: usize, word: u64, second: u64| {
        support::word(if domain < ingresses { word } else { second })
    };
    let roots = [
        support::word(56),
        support::word(80),
        at(2, 144, 80),
        at(3, 264, 80),
    ]
    .map(|word| ReceiveEndpoint::from_handle(handle(word)));
    let conditions = roots.map(WaitCondition::receive);
    let projects = project_service();
    let replies = [
        SendEndpoint::from_handle(handle(support::word(88))),
        SendEndpoint::from_handle(handle(support::word(72))),
        SendEndpoint::from_handle(handle(at(2, 152, 72))),
        projects
            .send()
            .unwrap_or(SendEndpoint::from_handle(handle(support::word(72)))),
    ];
    let clients = [
        support::word(160),
        support::word(168),
        at(2, 184, 168),
        if ingresses > PROJECT_DOMAIN {
            projects.pid()
        } else {
            support::word(168)
        },
    ];
    if epoch == 0
        || clients[..PROJECT_DOMAIN].contains(&0)
        || (1..ingresses).any(|i| clients[..i].contains(&clients[i]))
    {
        startup_error(Status::Invalid);
    }
    // Optional document apps, each as reply send and PID; all zero = absent.
    let apps = [[400, 408], [416, 424]].map(|words| words.map(support::word));
    let app_pids = apps.map(|[_, pid]| pid);
    for (index, [reply, pid]) in apps.into_iter().enumerate() {
        if (reply == 0) != (pid == 0)
            || pid != 0 && (clients.contains(&pid) || app_pids[..index].contains(&pid))
        {
            startup_error(Status::Invalid);
        }
    }
    // Absent, init's reply handle fills the unused entry.
    let app_replies = apps.map(|[reply, _]| {
        SendEndpoint::from_handle(handle(if reply == 0 { support::word(72) } else { reply }))
    });
    // Only the R5 TEST manifest assigns ingress 0 solely to a portal. Check
    // the kernel's flow and mount mode before even a blank volume can change.
    #[cfg(feature = "r5-portal")]
    if !matches!(
        (support::word(112), read_only, ingresses),
        (39..=41 | 43, true, 2) | (42, false, 2)
    ) {
        startup_error(Status::Invalid);
    }
    let fault = fault::Arm::read();
    let mut disk = NativeDisk::new(device)
        .with_read_pair(support::word(464) == nieuw_os_sdk_runtime::block::READ_RUN_MAX as u64);
    // SAFETY: the only access to this static; the entry runs once and never returns.
    let service = unsafe { &mut *STATE.0.get() };
    service.start(epoch, read_only);
    let probe = support::word(216);
    // No outcome yet: a mount that fails below must not leave stale memory.
    support::put(224, 0);
    let mut head = foreign::Content::Blank;
    if probe != 0 {
        head = device_head(probe);
        match head {
            foreign::Content::Blank => {}
            // The disk did not answer: that says nothing about whose data it holds.
            foreign::Content::Unreadable => service.refuse(Status::Io),
            _ => service.refuse(Status::Foreign),
        }
        // The probe grant is needed only here; the volume scope stays the
        // sole block handle while serving.
        let _ = native::close(handle(probe));
    }
    // A replacement may have lost a client. Keep the scope selected by
    // the session manifest even when Settings is no longer connected.
    let minimum = match ingresses {
        2 => VOLUME_SECTORS,
        3 => VOLUME_SECTORS_V4,
        _ => VOLUME_SECTORS_V5,
    };
    let sectors = match (probe, support::word(456)) {
        (0, _) | (_, 0) => minimum,
        (_, size @ (VOLUME_SECTORS | VOLUME_SECTORS_V4 | VOLUME_SECTORS_V5)) if size >= minimum => {
            size
        }
        _ => startup_error(Status::Invalid),
    };
    // With a head check, data in a scope that was never ours is refused
    // like a foreign head instead of stopping the service as Corrupt.
    let mut failed = no_disk.then_some(Status::NoDevice);
    // This service replaces one that had a volume here.
    if support::word(240) == 1 {
        service.expect_volume();
    }
    let unclaimed = !no_disk
        && recover(service, &mut disk, sectors, probe != 0).unwrap_or_else(|error| {
            #[cfg(feature = "r5-portal")]
            startup_error(error);
            #[cfg(not(feature = "r5-portal"))]
            {
                failed = Some(error);
                false
            }
        });
    let scope = if unclaimed {
        device_scope(&mut disk).code()
    } else {
        0
    };
    // Word 224 reports the outcome after a successful mount. Bits 0..8: 0 no
    // probe grant or failed mount, 1 refused (the head is not blank, or the
    // unmarked scope is not), 2 serving normally. Bits 8..24: the head
    // classification (`foreign::Content::code`) when a probe grant exists.
    // Bits 24..40: the unclaimed scope's classification, 0 when not unclaimed.
    // Bit 40: the scope holds a volume. Bit 41: damage may hide the last saved change.
    let outcome = match (probe, service.refused()) {
        _ if failed.is_some() => 0,
        (0, _) => 0,
        (_, true) => 1 | head.code() << 8 | scope << 24,
        (_, false) => {
            2 | head.code() << 8
                | u64::from(service.holds_volume()) << 40
                | u64::from(service.change_lost()) << 41
        }
    };
    // One operation per boot, with no lane reuse or second holder of SEND.
    // The service and its binding die together when this fixture terminates.
    #[cfg(feature = "r5-portal")]
    let first = if read_only {
        Binding::ReadOnly
    } else {
        Binding::CreateOnly(
            service
                .open_create_only(0)
                .unwrap_or_else(|e| startup_error(e)),
        )
    };
    #[cfg(not(feature = "r5-portal"))]
    let first = Binding::Full;
    support::put(224, outcome);
    serve(
        service,
        &mut disk,
        ServeContext {
            first,
            failed,
            epoch,
            idle_wait,
            ingresses,
            roots,
            conditions,
            replies,
            clients,
            app_replies,
            app_pids,
            projects,
            fault,
        },
    )
}

/// The process that owns protected projects now; nobody between a lock and the
/// unlock.
fn project_service() -> Peer {
    Peer::read(support::word)
}

struct ServeContext {
    first: Binding,
    /// Why there is no volume. Every request then gets this answer at once: a client that
    /// waits for a silent service looks frozen, and it keeps the session from ending.
    failed: Option<Status>,
    epoch: u64,
    idle_wait: bool,
    ingresses: usize,
    roots: [ReceiveEndpoint; 4],
    conditions: [WaitCondition; 4],
    replies: [SendEndpoint; 4],
    clients: [u64; 4],
    app_replies: [SendEndpoint; DOCUMENT_APPS],
    app_pids: [u64; DOCUMENT_APPS],
    projects: Peer,
    fault: fault::Arm,
}

/// Startup words with the reply endpoint and the number of the process in each place: the
/// document apps, then Files. For a new process the kernel writes both, only while they are
/// 0, before init sends STARTED.
const PLACES: [[u64; 2]; DOCUMENT_APPS + 1] = [[400, 408], [416, 424], [88, 160]];

/// Forget the process of `place` (END_GRANT), so that nothing it left in the queue counts,
/// or take the new one (STARTED).
fn replaced(
    operation: u16,
    place: usize,
    (clients, apps): (&mut [u64; 4], &mut [u64; DOCUMENT_APPS]),
    (files, app_replies): (&mut SendEndpoint, &mut [SendEndpoint; DOCUMENT_APPS]),
) -> Result<(), Status> {
    let [reply_word, sender_word] = PLACES[place];
    let reply = app_replies.get_mut(place).unwrap_or(files);
    if operation == wire::END_GRANT {
        let sender = sender_of(place, clients, apps).ok_or(Status::Invalid)?;
        // A repeated report finds 0: the words can belong to the next process already.
        if core::mem::take(sender) != 0 {
            let _ = native::close(reply.handle());
            support::put(reply_word, 0);
            support::put(sender_word, 0);
        }
        return Ok(());
    }
    let raw = Handle::from_raw(support::word(reply_word)).map_err(|_| Status::Access)?;
    if !accept(place, support::word(sender_word), clients, apps) {
        return Err(Status::Access);
    }
    *reply = SendEndpoint::from_handle(raw);
    Ok(())
}

// The serving loop gets its own frame, separate from recovery's temporaries
// in `_start`, so every request runs on the shallowest possible stack.
#[inline(never)]
fn serve(service: &mut Service, disk: &mut NativeDisk, context: ServeContext) -> ! {
    let ServeContext {
        first,
        failed,
        epoch,
        idle_wait,
        ingresses,
        roots,
        conditions,
        mut replies,
        mut clients,
        mut app_replies,
        mut app_pids,
        mut projects,
        mut fault,
    } = context;
    evidence(service);
    support::put(232, failed.map_or(0, |code| code as i32 as i64 as u64));
    support::put(192, if failed.is_some() { 9 } else { 1 });
    loop {
        let mut received_any = false;
        // One message of each ingress per turn, so none can hold up another.
        for ingress in 0..ingresses {
            tick();
            let message = match native::receive(roots[ingress]) {
                Ok(message) => {
                    received_any = true;
                    message
                }
                Err(error) if idle_wait && !error.is_again() => startup_error(status(error)),
                Err(_) => continue,
            };
            let had_caps = message.cap_count() != 0;
            if had_caps {
                let _ = native::close_received_caps(&message);
            }
            // Drop everything of the old process before the next request. What
            // it still had in the queue comes from a number nobody has now.
            let now = project_service();
            if ingresses > PROJECT_DOMAIN && now != projects {
                service.end_client(PROJECT_DOMAIN);
                projects = now;
                clients[PROJECT_DOMAIN] = now.pid();
                if let Some(send) = now.send() {
                    replies[PROJECT_DOMAIN] = send;
                }
            }
            let Some((domain, binding)) = identify(ingress, message.sender(), &clients, &app_pids)
            else {
                continue;
            };
            let (binding, reply_to, attempts) = match binding {
                // An app waits for each reply, so its queue has room. One that
                // does not read loses replies; it must not hold up Files.
                Binding::Object(app) => (binding, app_replies[app], 1),
                _ if ingress == 0 => (first, replies[ingress], POLL_LIMIT),
                _ => (binding, replies[ingress], POLL_LIMIT),
            };
            let mut body = [0; wire::SIZE];
            let payload = message.payload();
            let token_bound = message.tag() == upload::TAG;
            let length = payload.len().min(wire::SIZE);
            body[..length].copy_from_slice(&payload[..length]);
            // Only the kernel-named domain may close storage, report on a process or end a
            // right of another: this
            // ELF also serves profiles where the other ingress is an ordinary app.
            let named = support::word(104) == domain as u64 + 1;
            let report = matches!(
                (domain, wire::header(&body).operation),
                (1, wire::END_GRANT | wire::STARTED)
            );
            let refused = if had_caps
                || report && token_bound
                || !matches!(message.tag(), wire::TAG | upload::TAG)
                || payload.len() != wire::SIZE
            {
                Some(Status::Invalid)
            } else if (report || wire::header(&body).operation == wire::SHUTDOWN) && !named {
                Some(Status::Access)
            } else if report && wire::header(&body).count == 0 {
                // Also without a volume, so that a new process gets its answers.
                wire::validate_request(&body, epoch, domain)
                    .and_then(|h| {
                        let senders = (&mut clients, &mut app_pids);
                        let replies = (&mut replies[0], &mut app_replies);
                        replaced(h.operation, h.aux as usize, senders, replies)
                    })
                    .err()
            } else {
                failed
            };
            let mut reply = if let Some(refusal) = refused {
                service.counters.rejected += 1;
                let error = wire::error_reply(&wire::header(&body), epoch, refusal, 0);
                if token_bound {
                    upload::wrap(error, upload::token(&body))
                } else {
                    error
                }
            } else if let Some(injected) = fault.fire(domain, token_bound, &body, epoch) {
                injected
            } else if token_bound {
                // Sender is kernel-delivered envelope metadata, already
                // matched to an authorized client of this ingress above.
                service.handle_for_bound(domain, message.sender(), binding, &body, disk)
            } else {
                service.handle_bound(domain, binding, &body, disk)
            };
            evidence(service);
            let done = wire::header(&reply);
            if done.operation == wire::SHUTDOWN && done.status == Status::Ok as i32 {
                // Init can request power as soon as it receives Ok. Close the
                // sole block handle and publish the closed state before waking
                // it, even if this service is preempted immediately after close.
                if native::close(handle(support::word(48))).is_ok() {
                    support::put(192, 2);
                } else {
                    reply = wire::error_reply(&done, epoch, Status::Unknown, 0);
                    if token_bound {
                        reply = upload::wrap(reply, upload::token(&body));
                    }
                }
            }
            send(
                reply_to,
                if token_bound { upload::TAG } else { wire::TAG },
                &reply,
                attempts,
            );
        }
        if idle_wait && !received_any {
            // All disk operations and replies above completed synchronously.
            let deadline = native::monotonic_ticks()
                .ok()
                .and_then(|now| now.checked_add(IPC_WAIT_HORIZON_TICKS))
                .unwrap_or_else(|| startup_error(Status::Protocol));
            if let Err(error) = native::ipc_wait(&conditions[..ingresses], deadline) {
                startup_error(status(error));
            }
        } else {
            let _ = native::yield_now();
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    support::put(232, Status::Protocol as i32 as i64 as u64);
    native::exit(3)
}
