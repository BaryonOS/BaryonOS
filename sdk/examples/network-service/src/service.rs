#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]
//! Sole raw NIC owner. Actual kernel PIDs and fixed ingress/reply endpoints
//! authenticate each owner; NET1 never accepts a caller-supplied reply handle.
#[path = "../../system/src/support.rs"]
mod support;
use core::ptr;
use keyring_core::{Drbg, HealthFailure, Later, Status, SECOND_ENTROPY};
use nieuw_os_net_stack::{Config, LinkConfig, SocketStorage};
use nieuw_os_network_service::{
    wire, Buffers, Configuration, Destination, DhcpConfiguration, DnsCache, DnsDriveError, Fault,
    ProbeTiming, RandomSource, Service,
};
use nieuw_os_sdk_runtime::{
    clock::MONOTONIC_HZ, native, EntropySource, Handle, NetworkSource, Outgoing, ReceiveEndpoint,
    SendEndpoint,
};
const MAGIC: u64 = u64::from_le_bytes(*b"NETSVC01");
const CONTROL: u64 = u64::from_le_bytes(*b"NETCTL01");
/// FR-R02 baseline report word: `Service::live_sockets()`. Untrusted for the
/// kernel, which may only fail a run on it. Published before the ready word,
/// immediately before every reply send and at the end of every pass, so the
/// value a client's exit observes is never older than the last reply it got.
const LIVE_SOCKETS: u64 = 672;
/// Per-slot resolver caches (~22 KiB) are const-initialised in the image's
/// data segment, never built on the 64 KiB stack.
static mut DNS: DnsCache = match DnsCache::new() {
    Ok(cache) => cache,
    Err(_) => panic!("DNS cache configuration"),
};
fn fail(code: u64) -> ! {
    support::put(240, code);
    support::put(504, code);
    native::exit(1)
}
fn handle(offset: u64) -> Handle {
    Handle::from_raw(support::word(offset)).unwrap_or_else(|_| fail(2))
}
/// Report word: TX completions the kernel classified across a link edge (-27).
const TX_EDGE_COMPLETED: u64 = 680;
fn bump(offset: u64) {
    support::put(offset, support::word(offset).saturating_add(1))
}
fn link_down(error: nieuw_os_sdk_runtime::Error) -> bool {
    error == nieuw_os_sdk_runtime::Error::Kernel(native::NET_LINK_DOWN)
}
/// 0x74 refusals: the device is unusable for the rest of the boot (no NIC,
/// quarantine or any stop), or it lacks VIRTIO_NET_F_STATUS (link assumed up).
const NET_OFFLINE: nieuw_os_sdk_runtime::Error = nieuw_os_sdk_runtime::Error::Kernel(-14);
const NET_NO_STATUS: nieuw_os_sdk_runtime::Error = nieuw_os_sdk_runtime::Error::Kernel(-15);
fn now() -> u64 {
    native::monotonic_ticks().unwrap_or_else(|_| fail(3))
}
fn record_reset_terminal(ticket: u64, error: nieuw_os_sdk_runtime::Error) {
    let code = match error {
        nieuw_os_sdk_runtime::Error::Kernel(code) if code < 0 => (-code) as u64,
        _ => 0,
    };
    support::put(544, code);
    support::put(552, ticket);
    support::put(536, now());
}
struct Pending {
    id: u64,
    ticket: u64,
    length: usize,
}
/// DHCP XIDs, retry jitter and DNS IDs/ports come only from the entropy grant
/// this service already holds, in the product through its own generator; a failed read is
/// an error, never a constant fallback.
struct Entropy<'a> {
    numbers: Numbers<'a>,
    draws: u64,
}
enum Numbers<'a> {
    /// TEST profiles in a virtual machine: each number straight from its random device.
    Device(EntropySource),
    /// The product: a generator with one seed from every source that the kernel requires.
    /// The ports, DNS IDs and TCP starts protect a connection, so the processor alone is
    /// not enough for them on a computer.
    Seeded(&'a mut Drbg),
}
struct Seed(EntropySource);
impl Seed {
    fn failed(&self, error: nieuw_os_sdk_runtime::Error) -> Status {
        if native::seed_late(self.0, error) {
            Status::NotReady
        } else {
            Status::Entropy
        }
    }
}
impl keyring_core::EntropySource for Seed {
    fn read(&mut self, out: &mut [u8]) -> Result<(), Status> {
        native::seed_first(self.0, out, BUSY_TICKS).map_err(|error| self.failed(error))
    }
    fn second(&mut self, out: &mut [u8; SECOND_ENTROPY]) -> Result<bool, Status> {
        native::seed_second(self.0, out, BUSY_TICKS).map_err(|error| self.failed(error))
    }
}
/// The generator of the product. A TPM that is slow after the start only delays the network;
/// the kernel counts each end of this process, so the new attempts are made here.
fn generator(entropy: EntropySource, drbg: &mut Option<Drbg>) -> &mut Drbg {
    let mut later = Later::NEW;
    while let Err(reason) = keyring_core::seed(&mut Seed(entropy), drbg) {
        let next = (reason == HealthFailure::Late).then(|| later.plan(now(), MONOTONIC_HZ));
        let at = next.flatten().unwrap_or_else(|| fail(6));
        native::ipc_wait_until(&[], at).unwrap_or_else(|_| fail(6));
    }
    drbg.as_mut().unwrap_or_else(|| fail(6))
}
/// The broker serves one request at a time. Another holder keeps it busy
/// (EAGAIN) for at most its 448-tick TPM deadline plus the 64-tick completed
/// lease. Allow two cycles.
const BUSY_TICKS: u64 = 1_024;
fn entropy_request(source: EntropySource, length: usize) -> Result<u64, ()> {
    let deadline = native::monotonic_ticks()
        .map_err(|_| ())?
        .saturating_add(BUSY_TICKS);
    loop {
        match native::entropy_request(source, length) {
            Err(error)
                if error.is_again() && native::monotonic_ticks().map_err(|_| ())? < deadline =>
            {
                native::yield_now().map_err(|_| ())?
            }
            ticket => return ticket.map_err(|_| ()),
        }
    }
}
impl RandomSource for Entropy<'_> {
    type Error = ();
    fn random_u32(&mut self) -> Result<u32, ()> {
        let mut bytes = [0; 4];
        match &mut self.numbers {
            Numbers::Device(source) => {
                let ticket = entropy_request(*source, 4)?;
                native::entropy_wait(*source, ticket, &mut bytes, usize::MAX).map_err(|_| ())?;
            }
            Numbers::Seeded(drbg) => drbg.fill(&mut bytes),
        }
        self.draws += 1;
        Ok(u32::from_le_bytes(bytes))
    }
}
struct Bridge<'a> {
    source: NetworkSource,
    pending: Option<Pending>,
    rx: [u8; 1514],
    /// Present only in the DHCP profile selected by the trusted manifest.
    dhcp: Option<Entropy<'a>>,
    /// N02-T3b test profile: follow the kernel link state (syscall 0x74).
    watch: bool,
    /// Last `(epoch, up)` the service acted on; None before the first sample.
    link: Option<(u64, bool)>,
    /// A changed `(epoch, up)` sampled before the loop read its clock.
    seen: Option<(u64, bool)>,
    /// Resident profile: a broker error on an offline device degrades
    /// instead of exiting (B C2 on #998); every other profile still fails.
    degrade: bool,
    /// The broker reported the device offline; set only when `degrade`.
    offline: bool,
    /// Resident profile: the address that the first link-up asks for.
    previous: Option<[u8; 4]>,
}
impl Bridge<'_> {
    /// A refused or failed broker call: final for the service, unless this is
    /// the resident profile and the kernel reports the device offline.
    fn broker_error(&mut self, code: u64) {
        if self.degrade && native::net_link(self.source) == Err(NET_OFFLINE) {
            self.offline = true;
        } else {
            fail(code)
        }
    }
    /// Queries the link before the loop reads its clock, so the tick handed to
    /// link_down/link_up is never earlier than the kernel's edge tick.
    fn observe_link(&mut self) {
        if !self.watch {
            return;
        }
        match native::net_link(self.source) {
            Ok(sample) if self.link.map(|l| l.0) != Some(sample.0) => self.seen = Some(sample),
            Ok(_) => {}
            // Before the kernel's first sample.
            Err(e) if e.is_again() => {}
            Err(_) => fail(42),
        }
    }
    /// DHCP mode uses only the timestamped TX API; the legacy static calls
    /// below deliberately return nothing/refuse in that mode.
    fn step_dhcp(&mut self, service: &mut Service<'_>, tick: u64) {
        // Any epoch change withdraws first: link_up itself withdraws a
        // configuration, so a hidden down/up (epoch + 2) is covered.
        if let Some((epoch, up)) = self.seen.take() {
            // Only the first edge: another network must not learn the address.
            match (up, self.previous.take()) {
                (true, Some(address)) => service.link_resume(tick, address),
                (true, None) => service.link_up(tick),
                (false, _) => service.link_down(tick),
            }
            .unwrap_or_else(|_| fail(41));
            bump(if up { 664 } else { 656 });
            self.link = Some((epoch, up));
        }
        // Not yet observed or down: neither send nor receive. A pending TX
        // ticket still completes below; 0x71 has no link gate.
        let usable = !self.watch || self.link.is_some_and(|l| l.1);
        if let Some(p) = &self.pending {
            match native::net_poll_tx(self.source, p.ticket) {
                Ok(n) => {
                    if n != p.length.max(60) {
                        fail(10)
                    }
                    service
                        .complete_transmission_at(p.id, tick)
                        .unwrap_or_else(|_| fail(11));
                    self.pending = None;
                    bump(416)
                }
                // H04-TXDOWN (#600, ADR-H04-LINK amendment, mapping 3): the
                // device completed the frame across a link edge. A completion
                // without a length, never a refusal and never Unknown (that
                // would quarantine on every link flap).
                Err(nieuw_os_sdk_runtime::Error::Kernel(native::NET_TX_EDGE)) => {
                    service
                        .complete_transmission_at(p.id, tick)
                        .unwrap_or_else(|_| fail(11));
                    self.pending = None;
                    bump(416);
                    bump(TX_EDGE_COMPLETED)
                }
                Err(e) if e.is_again() => {}
                Err(_) => return self.broker_error(12),
            }
        }
        if usable && service.can_receive_frame() {
            match native::net_receive(self.source, &mut self.rx) {
                Ok(n) => {
                    match service.ingress(&self.rx[..n], tick) {
                        Ok(()) => {}
                        // A foreign or stale DHCP/ARP frame is refused and
                        // counted; it must not take the shared service down.
                        Err(Fault::Dhcp(_)) => bump(608),
                        Err(_) => fail(14),
                    }
                    bump(424)
                }
                // The link went down since the last query; the next loop
                // observes the new epoch.
                Err(e) if e.is_again() || link_down(e) => {}
                Err(_) => return self.broker_error(15),
            }
        }
        // Once both owners retired no configuration is needed any more.
        if service.retired_mask() != 3 {
            let random = self.dhcp.as_mut().unwrap_or_else(|| fail(33));
            service
                .drive_dhcp(tick, random)
                .unwrap_or_else(|_| fail(33));
            // Recorded Resolve queries leave only with fresh IDs/ports drawn
            // from the same entropy grant; no entropy, no query. A failed draw
            // skips DNS for this iteration so queued frames still drain. Later
            // iterations draw again only until the query's deadline: a busy or
            // short keyring answer can clear, but an offline broker cannot, and
            // the unsent query then ends as `Status::Timeout` for its caller.
            // The next DHCP draw on an offline broker stops the service (33).
            match service.drive_dns(tick, random) {
                Ok(_) | Err(DnsDriveError::Random(())) => {}
                Err(DnsDriveError::Service(_)) => fail(40),
            }
        }
        service.poll(tick).unwrap_or_else(|_| fail(16));
        if self.pending.is_none() {
            // Nothing is outstanding at the broker, so a frame withheld by a
            // lease withdrawal was never submitted and may be released.
            if let Some(id) = service
                .withheld_transmission_at(tick)
                .unwrap_or_else(|_| fail(34))
            {
                service
                    .discard_withheld_transmission_at(id, tick)
                    .unwrap_or_else(|_| fail(35));
            }
            let frame = if usable {
                service.transmission_at(tick).unwrap_or_else(|_| fail(36))
            } else {
                None
            };
            if let Some(frame) = frame {
                match native::net_send(self.source, frame.bytes, 100) {
                    Ok(ticket) => {
                        self.pending = Some(Pending {
                            id: frame.id,
                            ticket,
                            length: frame.bytes.len(),
                        })
                    }
                    // Refused before submission; the frame stays queued.
                    Err(e) if e.is_again() || link_down(e) => {}
                    Err(_) => self.broker_error(13),
                }
            }
        }
    }
    fn step(&mut self, service: &mut Service<'_>, tick: u64) {
        if self.dhcp.is_some() {
            return self.step_dhcp(service, tick);
        }
        if let Some(p) = &self.pending {
            match native::net_poll_tx(self.source, p.ticket) {
                Ok(n) => {
                    if n != p.length.max(60) {
                        fail(10)
                    }
                    service
                        .complete_transmission(p.id)
                        .unwrap_or_else(|_| fail(11));
                    self.pending = None;
                    bump(416)
                }
                Err(e) if e.is_again() => {}
                Err(error) => {
                    if support::word(168) == 1 {
                        // The reset fixture records the actual terminal result
                        // of this still-bound ticket before the usual failure exit.
                        record_reset_terminal(p.ticket, error);
                    }
                    fail(12)
                }
            }
        }
        if self.pending.is_none() {
            // Nothing is outstanding at the broker, so the slot frame is still
            // unpublished: drop it if it carries a revoked owner's data.
            service
                .discard_revoked_unpublished()
                .unwrap_or_else(|_| fail(32));
        }
        if service.can_receive_frame() {
            match native::net_receive(self.source, &mut self.rx) {
                Ok(n) => {
                    service
                        .ingress(&self.rx[..n], tick)
                        .unwrap_or_else(|_| fail(14));
                    bump(424)
                }
                Err(e) if e.is_again() => {}
                Err(rx_error) => {
                    if support::word(168) == 1 {
                        // A timer can detect the fault between send and receive.
                        // The fixture reads the real original ticket once before
                        // retaining the ordinary RX-failure exit; no retry/replay.
                        let code = match rx_error {
                            nieuw_os_sdk_runtime::Error::Kernel(code) if code < 0 => (-code) as u64,
                            _ => 0,
                        };
                        support::put(520, code);
                        if let Some(p) = &self.pending {
                            if let Err(error) = native::net_poll_tx(self.source, p.ticket) {
                                record_reset_terminal(p.ticket, error);
                            }
                        }
                    }
                    fail(15)
                }
            }
        }
        service.poll(tick).unwrap_or_else(|_| fail(16));
        // Publish a reply produced by this bounded poll before yielding. Keep
        // the slot bound to its matching native completion.
        if self.pending.is_none() {
            if let Some(frame) = service.transmission() {
                match native::net_send(self.source, frame.bytes, 100) {
                    Ok(ticket) => {
                        self.pending = Some(Pending {
                            id: frame.id,
                            ticket,
                            length: frame.bytes.len(),
                        })
                    }
                    Err(e) if e.is_again() => {}
                    Err(_) => fail(13),
                }
            }
        }
    }
}
#[no_mangle]
#[link_section = ".text.entry"]
pub extern "C" fn _start() -> ! {
    run()
}
mod lease_report;
use lease_report::{RESIDENT_GATEWAY, RESIDENT_PREFIX, RESIDENT_SEQUENCE};
const RESIDENT_LINK_EPOCH: u64 = 712;
/// From the kernel: the address of the service that this one replaces, or 0.
const RESIDENT_PREVIOUS: u64 = 720;
/// The first name server and the tick when the lease ends, for the page Network only.
const RESIDENT_NAME_SERVER: u64 = 728;
const RESIDENT_EXPIRES: u64 = 736;
/// `Service` has two fixed client slots. The resident manifest issues no
/// endpoint to or from this process, so no message can ever name these
/// senders; they only satisfy the library's distinct non-zero rule.
const NO_CLIENTS: [u64; 2] = [u64::MAX, u64::MAX - 1];
/// Desktop-session profile (`native-window-session-net`): DHCP on the granted
/// NIC and a lease report for the kernel's read-only status record. No client
/// or control channel, no destination reachable by anyone, and no exit.
/// The carrier is followed through 0x74 (product feature `native-net-link`):
/// a down edge withdraws the lease, an up edge acquires one again. Without a
/// NIC, or once the device is offline, the service withdraws, keeps
/// reporting and sleeps in bounded waits instead of exiting (B C2 on #998).
/// After a device error 0x74 answers another code and the service ends,
/// because the kernel starts the device again only for its replacement.
#[inline(never)]
fn resident() -> ! {
    let epoch = support::word(40);
    let source = NetworkSource::from_handle(handle(48));
    let entropy = EntropySource::from_handle(handle(104));
    if epoch == 0
        || source.handle() == entropy.handle()
        || [56, 64, 72, 80, 88, 96, 152, 160]
            .iter()
            .any(|at| support::word(*at) != 0)
    {
        fail(4)
    }
    let mut drbg = None;
    let drbg = generator(entropy, &mut drbg);
    let mut random_seed = [0; 32];
    drbg.fill(&mut random_seed);
    let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
    let mut storage = [SocketStorage::EMPTY, SocketStorage::EMPTY];
    let (mut ra, mut rb, mut ta, mut tb) = ([0; 4096], [0; 4096], [0; 4096], [0; 4096]);
    let unused = Destination {
        ipv4: [192, 0, 2, 1],
        tcp_first: 9,
        tcp_count: 1,
        udp_port: 0,
    };
    let mut service = Service::new_dhcp(
        DhcpConfiguration {
            epoch,
            pids: NO_CLIENTS,
            link: LinkConfig {
                mac: [2, 0, 0, 0, 0, 7],
                random_seed,
            },
            destinations: [unused; 2],
        },
        Buffers {
            storage: &mut storage,
            rx_frame: &mut rx,
            tx_frame: &mut tx,
            rx_sockets: [&mut ra, &mut rb],
            tx_sockets: [&mut ta, &mut tb],
        },
        ProbeTiming::new(0, 100, 100).unwrap_or_else(|_| fail(9)),
        // SAFETY: DNS is const-initialised; this is the only reference ever
        // taken, kept for the process lifetime, one thread.
        unsafe { &mut *ptr::addr_of_mut!(DNS) },
        now(),
    )
    .unwrap_or_else(|_| fail(9));
    let mut bridge = Bridge {
        source,
        pending: None,
        rx: [0; 1514],
        dhcp: Some(Entropy {
            numbers: Numbers::Seeded(drbg),
            draws: 0,
        }),
        watch: true,
        link: None,
        seen: None,
        degrade: true,
        offline: false,
        previous: u32::try_from(support::word(RESIDENT_PREVIOUS))
            .ok()
            .filter(|address| *address != 0)
            .map(u32::to_be_bytes),
    };
    let mut reported = None;
    let mut reported_rest = (0, 0, 0);
    let mut withdrawn = false;
    let mut last_frame = 0;
    support::put(400, 1);
    loop {
        if bridge.watch && !bridge.offline {
            // Sampled before the clock, as observe_link does.
            match native::net_link(source) {
                Ok(sample) if bridge.link.map(|l| l.0) != Some(sample.0) => {
                    bridge.seen = Some(sample)
                }
                Ok(_) => {}
                Err(e) if e.is_again() => {}
                Err(NET_OFFLINE) => bridge.offline = true,
                Err(NET_NO_STATUS) => {
                    bridge.watch = false;
                    service.link_up(now()).unwrap_or_else(|_| fail(38));
                }
                Err(_) => fail(42),
            }
        }
        let tick = now();
        let frames = support::word(424);
        if !bridge.offline {
            bridge.step(&mut service, tick);
        }
        if bridge.offline && !withdrawn {
            // Final for this boot: the broker never brings this device back.
            // Withdraw a configuration the link may still carry.
            if !bridge.watch || bridge.link.is_some_and(|l| l.1) {
                service.link_down(tick).unwrap_or_else(|_| fail(41));
            }
            bridge.pending = None;
            withdrawn = true;
        }
        bump(408);
        let configuration = service
            .dhcp_configuration(tick)
            .unwrap_or_else(|_| fail(39));
        let lease = configuration.map(|l| {
            let gateway = l.routers().first().copied().unwrap_or([0; 4]);
            (l.address, l.prefix_len, gateway)
        });
        let (name_server, expires) = configuration.map_or((0, 0), |l| {
            (
                l.dns_servers()
                    .first()
                    .map_or(0, |s| u32::from_be_bytes(*s)),
                l.expires_at
                    .saturating_mul(nieuw_os_sdk_runtime::clock::MONOTONIC_HZ),
            )
        });
        let link_epoch = bridge.link.map_or(0, |(epoch, _)| epoch);
        let rest = (link_epoch, name_server, expires);
        if lease != reported || rest != reported_rest {
            let (address, prefix, gateway) = lease.unwrap_or(([0; 4], 0, [0; 4]));
            bump(RESIDENT_SEQUENCE);
            support::put(584, u64::from(u32::from_be_bytes(address)));
            support::put(RESIDENT_GATEWAY, u64::from(u32::from_be_bytes(gateway)));
            support::put(RESIDENT_PREFIX, u64::from(prefix));
            support::put(RESIDENT_LINK_EPOCH, link_epoch);
            support::put(RESIDENT_NAME_SERVER, u64::from(name_server));
            support::put(RESIDENT_EXPIRES, expires);
            if lease != reported {
                bump(if lease.is_some() { 560 } else { 568 });
            }
            bump(RESIDENT_SEQUENCE);
            reported = lease;
            reported_rest = rest;
        }
        support::put(600, bridge.dhcp.as_ref().map_or(0, |e| e.draws));
        if bridge.offline {
            // Degraded: no device work is left, so sleep instead of spinning.
            native::ipc_wait(&[], now().saturating_add(100)).unwrap_or_else(|_| fail(43));
            continue;
        }
        if support::word(424) != frames {
            last_frame = tick;
        }
        // The device holds one frame at a time, so more may follow the last one.
        // A frame and a completed send have no wake-up of their own, and no lease needs one sooner.
        if tick > last_frame.saturating_add(1) {
            native::ipc_wait(&[], now().saturating_add(1)).unwrap_or_else(|_| fail(43));
        } else {
            native::yield_now().unwrap_or_else(|_| fail(28));
        }
    }
}
#[inline(never)]
fn run() -> ! {
    native::check_abi().unwrap_or_else(|_| fail(1));
    if support::word(32) != MAGIC {
        fail(2)
    }
    if support::word(176) == 3 {
        resident()
    }
    clients()
}
/// Serves the two clients of one session. Its frame is large, so `resident`
/// must not run below it.
#[inline(never)]
fn clients() -> ! {
    let epoch = support::word(40);
    let source = NetworkSource::from_handle(handle(48));
    let entropy = EntropySource::from_handle(handle(104));
    let service_pid = support::word(112);
    let receives = [
        ReceiveEndpoint::from_handle(handle(56)),
        ReceiveEndpoint::from_handle(handle(80)),
    ];
    let replies = [
        SendEndpoint::from_handle(handle(64)),
        SendEndpoint::from_handle(handle(88)),
    ];
    let pids = [support::word(72), support::word(96)];
    let all = [
        source.handle(),
        entropy.handle(),
        receives[0].handle(),
        receives[1].handle(),
        replies[0].handle(),
        replies[1].handle(),
    ];
    if epoch == 0
        || service_pid == 0
        || pids.contains(&service_pid)
        || pids.contains(&0)
        || pids[0] == pids[1]
        || all.iter().enumerate().any(|(i, h)| all[..i].contains(h))
    {
        fail(4)
    }
    let control = match (support::word(152), support::word(160)) {
        (0, 0) => None,
        (raw, pid) if pid != 0 && pid != service_pid && !pids.contains(&pid) => {
            let cap = Handle::from_raw(raw).unwrap_or_else(|_| fail(5));
            if all.contains(&cap) {
                fail(5)
            }
            Some((ReceiveEndpoint::from_handle(cap), pid))
        }
        _ => fail(5),
    };
    // The trusted manifest selects the N02 DHCP profile; no app input can.
    let (dhcp, watch) = match support::word(176) {
        0 => (false, false),
        1 => (true, false),
        2 => (true, true),
        _ => fail(37),
    };
    let ticket = entropy_request(entropy, 32).unwrap_or_else(|_| fail(6));
    let mut random_seed = [0; 32];
    native::entropy_wait(entropy, ticket, &mut random_seed, 100_000).unwrap_or_else(|_| fail(7));
    let (mut rx, mut tx) = ([0; 1514], [0; 1514]);
    let mut storage = [SocketStorage::EMPTY, SocketStorage::EMPTY];
    let (mut ra, mut rb, mut ta, mut tb) = ([0; 4096], [0; 4096], [0; 4096], [0; 4096]);
    let port = |offset: u64| {
        u16::try_from(support::word(offset))
            .ok()
            .filter(|p| *p != 0)
            .unwrap_or_else(|| fail(8))
    };
    let mac = [2, 0, 0, 0, 0, 7];
    // Optional trusted per-slot destination (N02-T6); 0 keeps 192.0.2.1.
    let ipv4 = |offset: u64| match u32::try_from(support::word(offset)) {
        Ok(0) => [192, 0, 2, 1],
        Ok(address) => address.to_be_bytes(),
        Err(_) => fail(8),
    };
    // Optional trusted per-slot TCP port count (kernel manifest words only,
    // never a client message): 0 keeps the legacy five ports, 1..=8 narrows
    // or widens the grant; anything else stops the service at startup.
    let count = |offset: u64| match support::word(offset) {
        0 => 5,
        n @ 1..=8 => n as u16,
        _ => fail(8),
    };
    let destinations = [
        Destination {
            ipv4: ipv4(184),
            tcp_first: port(120),
            tcp_count: count(200),
            udp_port: port(136),
        },
        Destination {
            ipv4: ipv4(192),
            tcp_first: port(128),
            tcp_count: count(208),
            udp_port: port(144),
        },
    ];
    let buffers = Buffers {
        storage: &mut storage,
        rx_frame: &mut rx,
        tx_frame: &mut tx,
        rx_sockets: [&mut ra, &mut rb],
        tx_sockets: [&mut ta, &mut tb],
    };
    let mut service = if dhcp {
        // DHCP supplies address, router and DNS servers; the destination grants
        // stay the trusted startup values above.
        Service::new_dhcp(
            DhcpConfiguration {
                epoch,
                pids,
                link: LinkConfig { mac, random_seed },
                destinations,
            },
            buffers,
            ProbeTiming::new(0, 100, 100).unwrap_or_else(|_| fail(9)),
            // SAFETY: DNS is const-initialised; this is the only reference
            // ever taken, kept for the process lifetime, one thread.
            unsafe { &mut *ptr::addr_of_mut!(DNS) },
            now(),
        )
    } else {
        Service::new(
            Configuration {
                epoch,
                pids,
                link: Config {
                    mac,
                    ipv4: [192, 0, 2, 2],
                    prefix_len: 24,
                    random_seed,
                },
                destinations,
            },
            buffers,
            now(),
        )
    }
    .unwrap_or_else(|_| fail(9));
    // Trusted manifest word only: the N04 subgrant profile holds slot 1
    // ungranted until the policy authority subgrants it (ADR-NET-ISSUER 2A).
    let subgrant = match support::word(216) {
        0 => false,
        1 if control.is_some() => true,
        _ => fail(43),
    };
    if subgrant
        && !service
            .hold_for_subgrant(1, now())
            .unwrap_or_else(|_| fail(43))
    {
        fail(43)
    }
    if dhcp && !watch {
        // Startup link notification only; link control is out of this profile.
        service.link_up(now()).unwrap_or_else(|_| fail(38));
    }
    let mut bridge = Bridge {
        source,
        pending: None,
        rx: [0; 1514],
        dhcp: dhcp.then_some(Entropy {
            numbers: Numbers::Device(entropy),
            draws: 0,
        }),
        watch,
        link: None,
        seen: None,
        degrade: false,
        offline: false,
        previous: None,
    };
    let mut leased = None;
    let mut pending: [Option<wire::Packet>; 2] = [None, None];
    let mut disabled = [false; 2];
    let mut drain = false;
    let mut revoked_at = 0;
    let mut subgranted_at = 0;
    support::put(LIVE_SOCKETS, service.live_sockets());
    support::put(400, 1);
    loop {
        bridge.observe_link();
        let mut tick = now();
        bridge.step(&mut service, tick);
        bump(408);
        if dhcp {
            let lease = service
                .dhcp_configuration(tick)
                .unwrap_or_else(|_| fail(39))
                .map(|lease| {
                    let gateway = lease.routers().first().copied().unwrap_or([0; 4]);
                    (lease.address, lease.prefix_len, gateway)
                });
            lease_report::publish(&mut leased, lease, tick);
            support::put(600, bridge.dhcp.as_ref().map_or(0, |e| e.draws));
        }
        if let Some((endpoint, pid)) = control {
            match native::receive(endpoint) {
                Ok(message) => {
                    if message.cap_count() != 0 {
                        let _ = native::close_received_caps(&message);
                        fail(17)
                    }
                    let p = message.payload();
                    let word = |at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap());
                    // Only the kernel-authenticated policy PID on this private
                    // endpoint may stop the service or withdraw an app grant.
                    if message.sender() != pid
                        || message.tag() != CONTROL
                        || !matches!(p.len(), 16 | 24 | 40)
                        || word(8) != epoch
                    {
                        fail(18)
                    }
                    match (&p[..8], p.len()) {
                        (b"NETSTOP1", 16) => {
                            drain = true;
                            service.retire_all(tick).unwrap_or_else(|_| fail(19));
                        }
                        (b"NETRVK01", 24) => {
                            let slot = usize::try_from(word(16))
                                .ok()
                                .filter(|slot| *slot < 2)
                                .unwrap_or_else(|| fail(18));
                            // Sampled after the receive: the loop-top tick may
                            // predate the policy's send after a preemption.
                            let handled = now();
                            service.revoke(slot, handled).unwrap_or_else(|_| fail(31));
                            revoked_at = handled.max(1);
                        }
                        (b"NETSUB01", 40) if subgrant => {
                            let slot = |at| {
                                usize::try_from(word(at))
                                    .ok()
                                    .filter(|slot| *slot < 2)
                                    .unwrap_or_else(|| fail(18))
                            };
                            let (parent, child) = (slot(16), slot(24));
                            let port = u16::try_from(word(32)).unwrap_or_else(|_| fail(18));
                            let handled = now();
                            // A refused subgrant leaves the child held: Access only.
                            if service
                                .subgrant(parent, child, port, handled)
                                .unwrap_or_else(|_| fail(44))
                            {
                                subgranted_at = handled.max(1);
                            }
                        }
                        _ => fail(18),
                    }
                }
                Err(e) if e.is_again() => {}
                Err(_) => fail(20),
            }
        }
        for slot in 0..2 {
            if disabled[slot] {
                continue;
            }
            if let Some(reply) = &pending[slot] {
                let message = Outgoing::new(wire::TAG, reply.bytes()).unwrap_or_else(|_| fail(21));
                // This pass's step, revoke or other slot may have changed it.
                support::put(LIVE_SOCKETS, service.live_sockets());
                match native::send(replies[slot], &message) {
                    Ok(()) => pending[slot] = None,
                    Err(e) if e.is_again() => {}
                    Err(_) => {
                        // A vanished app reply endpoint is local to that app.
                        // Do not take the other app's shared service offline.
                        service.retire_slot(slot, tick).unwrap_or_else(|_| fail(22));
                        pending[slot] = None;
                        disabled[slot] = true;
                        for h in [receives[slot].handle(), replies[slot].handle()] {
                            match native::close(h) {
                                Ok(()) => {}
                                Err(nieuw_os_sdk_runtime::Error::Kernel(-4 | -9 | -10)) => {}
                                Err(_) => fail(29),
                            }
                        }
                    }
                }
            }
            if !disabled[slot] && pending[slot].is_none() && !drain {
                match native::receive(receives[slot]) {
                    Ok(message) => {
                        if message.cap_count() != 0 {
                            native::close_received_caps(&message).unwrap_or_else(|_| fail(23));
                        }
                        // The syscall envelope is kernel-authenticated; neither
                        // an unrelated tag nor transferred caps invoke NET1.
                        if message.tag() != wire::TAG {
                            continue;
                        }
                        // Sampled after the receive: the loop-top tick may
                        // predate the app's send, which would start an OpenTcp
                        // deadline before the app's own clock reading. Later
                        // uses in this iteration see the newer, monotonic tick.
                        tick = now();
                        pending[slot] = service
                            .handle(
                                slot,
                                message.sender(),
                                message.cap_count(),
                                message.payload(),
                                tick,
                            )
                            .unwrap_or_else(|_| fail(24));
                    }
                    Err(e) if e.is_again() => {}
                    Err(_) => {
                        service.retire_slot(slot, tick).unwrap_or_else(|_| fail(25));
                        disabled[slot] = true;
                        for h in [receives[slot].handle(), replies[slot].handle()] {
                            match native::close(h) {
                                Ok(()) => {}
                                Err(nieuw_os_sdk_runtime::Error::Kernel(-4 | -9 | -10)) => {}
                                Err(_) => fail(30),
                            }
                        }
                    }
                }
            }
        }
        let c = service.counters();
        for (at, value) in [
            (432, c.requests),
            (440, c.rejected),
            (448, c.udp_sent),
            (456, c.udp_received),
            (464, c.opened),
            (472, c.sent),
            (480, c.received),
            (488, c.closed),
            (496, service.retired_mask()),
            (512, c.malformed_frames),
            (520, c.dropped_datagrams),
            (536, u64::from(disabled[0]) | (u64::from(disabled[1]) << 1)),
            (544, service.revoked_mask()),
            (552, revoked_at),
            (624, subgranted_at),
            (LIVE_SOCKETS, service.live_sockets()),
        ] {
            support::put(at, value)
        }
        if service.clean() && pending.iter().all(Option::is_none) && bridge.pending.is_none() {
            // Shutdown starts here, before any handle closes: an FR-R02 AFTER
            // sample that sees 528 == 0 cannot overlap the teardown.
            support::put(528, 1);
            for h in [source.handle(), entropy.handle()] {
                native::close(h).unwrap_or_else(|_| fail(26));
            }
            for slot in 0..2 {
                if !disabled[slot] {
                    for h in [receives[slot].handle(), replies[slot].handle()] {
                        native::close(h).unwrap_or_else(|_| fail(26));
                    }
                }
            }
            if let Some((h, _)) = control {
                native::close(h.handle()).unwrap_or_else(|_| fail(27));
            }
            native::exit(0)
        }
        native::yield_now().unwrap_or_else(|_| fail(28));
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    fail(99)
}
