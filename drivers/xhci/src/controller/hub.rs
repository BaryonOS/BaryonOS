//! Hubs: their start, their ports and the way to the devices behind them (USB 2.0,
//! chapter 11). Every answer of a hub is untrusted, as that of any other device.
use super::*;

/// Hubs in one line, which is the length of a route (xHCI 8.9).
const MAX_DEPTH: u8 = 5;
/// A route has no room for a higher port number.
const MAX_PORTS: u8 = 15;
const CLEAR_FEATURE: u8 = 1;
const SET_FEATURE: u8 = 3;
const FEATURE_ENABLE: u8 = 1;
const FEATURE_RESET: u8 = 4;
const FEATURE_POWER: u8 = 8;
const FEATURE_CONNECT_CHANGE: u8 = 16;
const FEATURE_RESET_CHANGE: u8 = 20;
const HUB_OVER_CURRENT: u32 = 1 << 1;
const STATUS_CONNECTED: u32 = 1;
const STATUS_ENABLED: u32 = 1 << 1;
const STATUS_OVER_CURRENT: u32 = 1 << 3;
const STATUS_RESET: u32 = 1 << 4;
const STATUS_POWER: u32 = 1 << 8;
const STATUS_LOW: u32 = 1 << 9;
const STATUS_HIGH: u32 = 1 << 10;
const STATUS_CONNECT_CHANGE: u32 = 1 << 16;
const POWER_LIMIT: u16 = 100;
const RESET_POLL: u64 = 10;
/// After this time without a failure, a hub starts to count its failures again.
const PROVEN_TIME: u64 = 10_000;

// USB 2.0 table 11-21. Connection and enable alone do not prove port power.
fn powered(status: u32) -> bool {
    status & (STATUS_POWER | STATUS_OVER_CURRENT) == STATUS_POWER
}

/// Where a device is plugged in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Place {
    /// Slot of the hub, or 0 for a root port.
    pub hub: u8,
    pub port: u8,
}
impl Place {
    pub const fn root(port: u8) -> Self {
        Self { hub: 0, port }
    }
}

/// The way from the controller to a device, as the slot context needs it (6.2.2).
#[derive(Clone, Copy, Debug)]
pub(super) struct Way {
    pub root: u8,
    pub route: u32,
    pub hubs: u8,
    /// Slot and port of the high-speed hub that translates for a slower device, or 0.
    pub translator: [u8; 2],
}

#[derive(Debug)]
pub(super) struct Hub {
    pub endpoint: u8,
    length: u16,
    ring: Ring,
    pending: Option<u64>,
    ports: u8,
    // bPwrOn2PwrGood is at most 510 ms. This state is inline in every device slot.
    power_time: u16,
    over_current: bool,
    recover_ports: u16,
    /// Start of its work.
    since: u64,
    /// Ports to look at, one bit each. Bit 0 is the hub itself.
    pub changed: u16,
    /// Failed attempts of each port.
    pub failures: [u8; 16],
}
impl Hub {
    fn new(index: usize) -> Self {
        Self {
            endpoint: 0,
            length: 0,
            ring: Ring::new(FIRST_DEVICE + 2 * index + 1, RING_BYTES),
            pending: None,
            ports: 0,
            power_time: 0,
            over_current: false,
            recover_ports: 0,
            since: 0,
            changed: 0,
            failures: [0; 16],
        }
    }
}

/// The status change endpoint: number, packet size and interval.
fn status_endpoint(configuration: &[u8], speed: Speed) -> Option<(u8, u16, u8)> {
    // USB 2.0 §5.7.3. Only a single transaction per interval is supported.
    let limit = match speed {
        Speed::Low => return None,
        Speed::Full => 64,
        Speed::High => 1024,
    };
    let mut descriptors = DescriptorIter::new(configuration);
    let header = descriptors.next()?.ok()?;
    if !matches!(header.raw_bytes(), [9, 2, _, _, 1..=255, 1..=255, _, _, _]) {
        return None;
    }
    let mut pending = None;
    let mut endpoint = None;
    for descriptor in descriptors {
        match descriptor.ok()?.raw_bytes() {
            [9, 4, 0, alternate, 1, 9, _, protocol, _] if pending.is_none() => {
                // SET_CONFIGURATION selects alternate zero: only its single-TT mode is used
                // (USB 2.0 §11.23.1). Other alternates are validated but never selected.
                if *alternate == 0
                    && !matches!((speed, *protocol), (Speed::High, 0 | 1) | (Speed::Full, 0))
                {
                    return None;
                }
                pending = Some(*alternate);
            }
            [7, 5, address @ 0x81..=0x8f, 3, lo, hi, interval] => {
                let packet = u16::from_le_bytes([*lo, *hi]);
                if !(1..=limit).contains(&packet) || *interval == 0 {
                    return None;
                }
                // A multiple-TT hub can repeat the endpoint in alternate setting one.
                if pending.take()? == 0 {
                    if endpoint.is_some() {
                        return None;
                    }
                    endpoint = Some((address & 15, packet, *interval));
                }
            }
            [_, 2 | 4 | 5, ..] => return None,
            _ => {}
        }
    }
    if pending.is_some() {
        return None;
    }
    endpoint
}

impl<A: Access> Controller<A> {
    fn hub(&mut self, slot: u8) -> Option<&mut Hub> {
        let index = usize::from(slot).checked_sub(1)?;
        self.devices.get_mut(index)?.as_mut()?.hub.as_mut()
    }
    /// Failed attempts of a port. A hub that is gone has none.
    pub(super) fn failures(&mut self, place: Place) -> Option<&mut u8> {
        let port = usize::from(place.port);
        if place.hub == 0 {
            return self.failures.get_mut(port);
        }
        self.hub(place.hub)?.failures.get_mut(port)
    }
    /// Asks to look at a port.
    pub(super) fn attend(&mut self, place: Place) {
        if place.hub == 0 {
            self.attention[usize::from(place.port / 32)] |= 1 << (place.port % 32);
        } else if let Some(hub) = self.hub(place.hub) {
            hub.changed |= 1 << place.port;
        }
    }
    pub(super) fn way(&self, place: Place, speed: Speed) -> Way {
        let hub = usize::from(place.hub).checked_sub(1);
        match hub.and_then(|index| self.devices[index].as_ref()) {
            Some(hub) => Way {
                root: hub.way.root,
                route: hub.way.route | u32::from(place.port) << (4 * hub.way.hubs),
                hubs: hub.way.hubs + 1,
                translator: match (speed, hub.speed) {
                    (Speed::High, _) => [0, 0],
                    (_, Speed::High) => [place.hub, place.port],
                    _ => hub.way.translator,
                },
            },
            None => Way {
                root: place.port,
                route: 0,
                hubs: 0,
                translator: [0, 0],
            },
        }
    }

    /// Everything behind a hub that leaves also leaves.
    pub(super) fn spread(&mut self) {
        for _ in 0..MAX_DEPTH {
            for index in 0..DEVICES {
                let Some(hub) = self.devices[index].as_ref().map(|d| d.place.hub) else {
                    continue;
                };
                if self.leaves(hub) {
                    if let Some(device) = self.devices[index].as_mut().filter(|d| d.ready) {
                        device.leaving = true;
                        device.gone = true;
                    }
                }
            }
        }
        if let Some(hub) = self.job.map(|job| job.place.hub) {
            let leaves = self.leaves(hub);
            if let Some(job) = &mut self.job {
                job.lost |= leaves;
            }
        }
    }
    fn leaves(&self, slot: u8) -> bool {
        usize::from(slot)
            .checked_sub(1)
            .and_then(|index| self.devices[index].as_ref())
            .is_some_and(|device| device.leaving)
    }

    /// The device is a hub, if it can be used as one.
    pub(super) fn found_hub(&mut self, index: usize) -> bool {
        let Some(device) = &mut self.devices[index] else {
            return false;
        };
        if device.way.hubs >= MAX_DEPTH || device.speed == Speed::Low {
            return false;
        }
        device.hub = Some(Hub::new(index));
        true
    }
    pub(super) fn configure_hub(&mut self, job: &mut Job, bytes: &[u8], now: u64) -> Next {
        let index = usize::from(job.slot).wrapping_sub(1);
        let Some(Some(device)) = self.devices.get_mut(index) else {
            return Next::Fail(Reason::Transfer);
        };
        let Some((endpoint, length, interval)) = status_endpoint(bytes, device.speed) else {
            return Next::Fail(Reason::Descriptor);
        };
        let Some(hub) = &mut device.hub else {
            return Next::Fail(Reason::Transfer);
        };
        hub.endpoint = endpoint * 2 + 1;
        hub.length = length;
        let found = (hub.endpoint, length, hub.ring, interval);
        job.configuration = bytes[5];
        self.add_endpoints(job, [Some(found), None, None], now);
        Next::Wait
    }

    /// A request to the hub `job` works with. Port 0 is the hub itself.
    fn port_request(&mut self, job: &mut Job, now: u64, request: u8, feature: u8, port: u8) {
        let kind = if port == 0 { 0x20 } else { 0x23 };
        self.control(job, now, [kind, request, feature, 0, port, 0, 0, 0]);
    }
    fn port_status(&mut self, job: &mut Job, now: u64) {
        let port = job.place.port;
        let kind = if port == 0 { 0xa0 } else { 0xa3 };
        self.control(job, now, [kind, 0, 0, 0, port, 0, 4, 0]);
    }
    /// The state and the changes of a port, from the last answer.
    fn status_word(&self, done: Done) -> Option<u32> {
        (done.code == SUCCESS && done.value == 4).then(|| self.access.load32(DATA, 0))
    }
    /// A hub that worked for some time gets all its attempts back when it fails.
    pub(super) fn forgive_hub(&mut self, index: usize, now: u64) {
        let Some(device) = &self.devices[index] else {
            return;
        };
        let since = device.hub.as_ref().map_or(now, |hub| hub.since);
        if now.saturating_sub(since) >= PROVEN_TIME {
            if let Some(failures) = self.failures(device.place) {
                *failures = 0;
            }
        }
    }
    /// Recovers failed child-slot enumeration EP0 transfers through their nearest TT.
    pub(super) fn clear_failed_control(&mut self, job: &mut Job, now: u64) -> bool {
        if job.slot == 0
            || job.target() != job.slot
            || !matches!(
                job.step,
                Step::Head
                    | Step::Header
                    | Step::Configuration(_)
                    | Step::Configured
                    | Step::Report
                    | Step::Protocol(_)
                    | Step::Hub(HubStep::Descriptor | HubStep::Power(_))
            )
        {
            return false;
        }
        let index = usize::from(job.slot) - 1;
        let Some(device) = &self.devices[index] else {
            return false;
        };
        let [hub, _] = device.way.translator;
        if device.speed == Speed::High || hub == 0 {
            return false;
        }
        // xHCI 6.2.2: the controller assigns this USB address, independently of slot ID.
        self.access.barrier();
        let context = self.access.load32(FIRST_DEVICE + 2 * index, 12);
        let address = (context & 0xff) as u8;
        let live = self.devices[usize::from(hub) - 1]
            .as_ref()
            .is_some_and(|d| d.speed == Speed::High && d.ready && !d.leaving && d.hub.is_some());
        if !live || !matches!(context >> 27 & 31, 2 | 3) || !(1..=127).contains(&address) {
            self.hub_failed(hub);
            job.lost = true;
            return false;
        }
        job.reason = Reason::Transfer;
        // The timed-out TD can still issue splits until Stop Endpoint is acknowledged.
        self.command(job, now, STOP_ENDPOINT, 0, 1 << 16);
        job.step = Step::Hub(HubStep::StopTt { hub, address });
        true
    }

    /// Losing an in-flight child EP0 does not prove its shared translator became clean.
    pub(super) fn abandon_child_control(&mut self, job: &Job) {
        if job.slot != 0 && job.target() == job.slot {
            if let Some(device) = &self.devices[usize::from(job.slot) - 1] {
                let hub = device.way.translator[0];
                if hub != 0 {
                    self.hub_failed(hub);
                }
            }
        }
    }

    fn clear_tt_request(&mut self, job: &mut Job, now: u64, address: u8, input: bool) {
        // USB 2.0 §11.24.2.3: EP0, control type 00, the actual child address and direction.
        // All configured high-speed hubs use alternate zero's single TT, hence index 1.
        let [lo, hi] = (u16::from(address) << 4 | u16::from(input) << 15).to_le_bytes();
        self.control(job, now, [0x23, 8, lo, hi, 1, 0, 0, 0]);
    }

    /// Turns off the port of a device that gets no use, before its slot is free. A device
    /// that keeps its address could answer in place of the next one.
    pub(super) fn close_port(&mut self, job: &mut Job, now: u64) {
        job.step = Step::Hub(HubStep::Close);
        self.port_request(job, now, CLEAR_FEATURE, FEATURE_ENABLE, job.place.port);
    }
    /// A hub that does not answer starts again, with all that is behind it.
    fn hub_failed(&mut self, slot: u8) -> Next {
        if let Some(index) = usize::from(slot).checked_sub(1) {
            if let Some(device) = &mut self.devices[index] {
                device.leaving = true;
            }
        }
        Next::Done
    }

    /// Starts to look at a port of a hub.
    pub(super) fn look_behind(&mut self, place: Place, now: u64) {
        let mut job = Job::new(place, now);
        self.port_status(&mut job, now);
        job.step = Step::Hub(HubStep::Look);
        self.job = Some(job);
    }
    pub(super) fn reset_behind(&mut self, job: &mut Job, now: u64) -> Next {
        let bit = 1 << job.place.port;
        if self
            .hub(job.place.hub)
            .is_none_or(|hub| hub.changed & (bit | 1) != 0)
        {
            // A hub or port change can invalidate the power or connection sample.
            self.attend(job.place);
            return Next::Done;
        }
        self.port_request(job, now, SET_FEATURE, FEATURE_RESET, job.place.port);
        job.step = Step::Hub(HubStep::Reset);
        Next::Wait
    }
    /// Asks a configured hub for its ports.
    pub(super) fn describe_hub(&mut self, job: &mut Job, now: u64) {
        self.control(job, now, [0xa0, 6, 0, 0x29, 0, 0, 8, 0]);
        job.step = Step::Hub(HubStep::Descriptor);
    }

    pub(super) fn hub_step(
        &mut self,
        job: &mut Job,
        step: HubStep,
        done: Done,
        elapsed: u64,
        now: u64,
    ) -> Next {
        let good = done.code == SUCCESS;
        let index = usize::from(job.slot).wrapping_sub(1);
        match step {
            HubStep::Descriptor => {
                let mut bytes = [0; 8];
                load(&self.access, DATA, 0, &mut bytes);
                if !good || done.value < 7 || bytes[1] != 0x29 || bytes[2] == 0 {
                    return Next::Fail(Reason::Transfer);
                }
                let Some(device) = &mut self.devices[index] else {
                    return Next::Fail(Reason::Transfer);
                };
                let (way, high) = (device.way, device.speed == Speed::High);
                let Some(hub) = &mut device.hub else {
                    return Next::Fail(Reason::Transfer);
                };
                // USB 2.0 Fig. 11-22: bit zero belongs to the hub. Only use ports
                // whose disconnect bit fits in our single status transfer.
                let limit = if hub.length == 1 { 7 } else { MAX_PORTS };
                hub.ports = bytes[2].min(limit);
                hub.power_time = POWER_LIMIT.max(u16::from(bytes[5]) * 2);
                let last = u32::from(hub.endpoint);
                // The controller needs the number of ports and the think time of the
                // translator (6.2.2).
                let think = if high {
                    u32::from(bytes[3] >> 5 & 3)
                } else {
                    0
                };
                self.new_context(index, 1, last);
                let first = way.route | self.speed_bits(index) | 1 << 26 | last << 27;
                self.context(1, 0, first);
                self.context(1, 1, u32::from(way.root) << 16 | u32::from(bytes[2]) << 24);
                let [slot, port] = way.translator.map(u32::from);
                self.context(1, 2, slot | port << 8 | think << 16);
                let context = self.input_context();
                self.command(job, now, CONFIGURE_ENDPOINT, context, 0);
                job.step = Step::Hub(HubStep::Context);
            }
            HubStep::Context => {
                if !good {
                    return Next::Fail(Reason::Resources);
                }
                self.port_request(job, now, SET_FEATURE, FEATURE_POWER, 1);
                job.step = Step::Hub(HubStep::Power(1));
            }
            HubStep::Power(port) => {
                if !good {
                    return Next::Fail(Reason::Transfer);
                }
                if self.hub(job.slot).is_some_and(|hub| port < hub.ports) {
                    self.port_request(job, now, SET_FEATURE, FEATURE_POWER, port + 1);
                    job.step = Step::Hub(HubStep::Power(port + 1));
                } else {
                    job.go(Step::Hub(HubStep::Powered), now);
                }
            }
            HubStep::Powered => {
                let Some(hub) = self.hub(job.slot) else {
                    return Next::Fail(Reason::Transfer);
                };
                if elapsed >= u64::from(hub.power_time) {
                    hub.changed = ((2u32 << hub.ports) - 1) as u16;
                    hub.since = now;
                    if let Some(device) = &mut self.devices[index] {
                        device.ready = true;
                    }
                    self.listen(index);
                    return Next::Done;
                }
            }
            HubStep::StopTt { hub, address } => {
                self.access.barrier();
                let state = self.access.load32(
                    FIRST_DEVICE + 2 * (usize::from(job.slot) - 1),
                    self.context_bytes,
                ) & 7;
                // xHCI 4.6.9: Context State Error can race with a transition to Halted or
                // Error. Only these quiescent states, or Stopped, can precede TT cleanup.
                let stopped = match done.code {
                    SUCCESS => state == 3,
                    19 => matches!(state, 2..=4),
                    _ => false,
                };
                if done.value != usize::from(job.slot) || !stopped || job.lost || self.leaves(hub) {
                    self.hub_failed(hub);
                    job.lost = true;
                    return Next::Fail(Reason::Transfer);
                }
                job.step = Step::Hub(HubStep::ClearTt {
                    hub,
                    address,
                    input: false,
                });
                self.clear_tt_request(job, now, address, false);
            }
            HubStep::ClearTt {
                hub,
                address,
                input,
            } => {
                if !good || job.lost || self.leaves(hub) {
                    // A dirty or uncertain TT must not be reused by its other children.
                    self.hub_failed(hub);
                    job.lost = true;
                    return Next::Fail(Reason::Transfer);
                }
                if !input {
                    job.step = Step::Hub(HubStep::ClearTt {
                        hub,
                        address,
                        input: true,
                    });
                    self.clear_tt_request(job, now, address, true);
                } else {
                    return Next::Fail(Reason::Transfer);
                }
            }
            HubStep::Close => {
                if !good {
                    self.hub_failed(job.place.hub);
                }
                if job.slot == 0 {
                    return Next::Finished;
                }
                self.stop(job, 0, now);
            }
            HubStep::Look => {
                let Some(status) = self.status_word(done) else {
                    return self.hub_failed(job.place.hub);
                };
                let changes = if job.place.port == 0 { 3 } else { 0x1f };
                return self.acknowledge(job, status, (status >> 16) as u8 & changes, now);
            }
            HubStep::Acknowledge { status, left } => {
                if !good {
                    return self.hub_failed(job.place.hub);
                }
                return self.acknowledge(job, status, left, now);
            }
            HubStep::Repower => {
                if !good {
                    return self.hub_failed(job.place.hub);
                }
                job.go(Step::Hub(HubStep::Recovering), now);
            }
            HubStep::Recovering => {
                let Some(hub) = self.hub(job.place.hub) else {
                    return Next::Done;
                };
                if elapsed >= u64::from(hub.power_time) {
                    self.attend(job.place);
                    return Next::Done;
                }
            }
            HubStep::Reset => {
                if !good {
                    return self.hub_failed(job.place.hub);
                }
                job.go(Step::Hub(HubStep::Wait(0)), now);
            }
            HubStep::Wait(turn) => {
                if elapsed >= RESET_POLL {
                    self.port_status(job, now);
                    job.step = Step::Hub(HubStep::Check(turn));
                }
            }
            HubStep::Check(turn) => {
                let Some(status) = self.status_word(done) else {
                    return self.hub_failed(job.place.hub);
                };
                if status & STATUS_OVER_CURRENT != 0 {
                    if let Some(hub) = self.hub(job.place.hub) {
                        hub.recover_ports |= 1 << job.place.port;
                    }
                }
                if status & STATUS_CONNECTED == 0 || !powered(status) {
                    return Next::Fail(Reason::Transfer);
                }
                if status & (STATUS_RESET | STATUS_ENABLED) == STATUS_ENABLED {
                    // USB 2.0 §11.24.2.7.1.8: HIGH is meaningful only when LOW is clear.
                    job.speed = Some(match status & (STATUS_LOW | STATUS_HIGH) {
                        0 => Speed::Full,
                        STATUS_HIGH => Speed::High,
                        _ => Speed::Low,
                    });
                    let port = job.place.port;
                    self.port_request(job, now, CLEAR_FEATURE, FEATURE_RESET_CHANGE, port);
                    job.step = Step::Hub(HubStep::Enabled);
                } else if u64::from(turn) >= PORT_RESET_LIMIT / RESET_POLL {
                    return Next::Fail(Reason::Transfer);
                } else {
                    job.go(Step::Hub(HubStep::Wait(turn + 1)), now);
                }
            }
            HubStep::Enabled => {
                if !good {
                    return self.hub_failed(job.place.hub);
                }
                job.go(Step::Recover, now);
            }
        }
        Next::Wait
    }

    /// Clears the changes in `left`, then uses the state of the port.
    fn acknowledge(&mut self, job: &mut Job, status: u32, left: u8, now: u64) -> Next {
        let place = job.place;
        if left != 0 {
            let first = if place.port == 0 {
                0
            } else {
                FEATURE_CONNECT_CHANGE
            };
            let feature = first + left.trailing_zeros() as u8;
            self.port_request(job, now, CLEAR_FEATURE, feature, place.port);
            job.step = Step::Hub(HubStep::Acknowledge {
                status,
                left: left & (left - 1),
            });
            return Next::Wait;
        }
        let Some(hub) = self.hub(place.hub) else {
            return Next::Done;
        };
        if place.port == 0 {
            // USB 2.0 §11.12.5 and table 11-19: a hub-wide fault need not set
            // any per-port change bits. Keep listening for its own recovery.
            let fault = status & HUB_OVER_CURRENT != 0;
            if fault && !hub.over_current {
                hub.over_current = true;
                for child in self.devices.iter_mut().flatten() {
                    if child.place.hub == place.hub {
                        child.leaving = true;
                    }
                }
            } else if !fault && hub.over_current {
                hub.over_current = false;
                hub.recover_ports = ((2u32 << hub.ports) - 2) as u16;
                hub.changed |= hub.recover_ports;
            }
            return Next::Done;
        }
        let connected = status & STATUS_CONNECTED != 0;
        let gone = !connected || status & STATUS_CONNECT_CHANGE != 0;
        if let Some(failures) = hub
            .failures
            .get_mut(usize::from(place.port))
            .filter(|_| gone)
        {
            *failures = 0;
        }
        if hub.over_current {
            return Next::Done;
        }
        let bit = 1 << place.port;
        if status & STATUS_OVER_CURRENT != 0 {
            hub.recover_ports |= bit;
        } else if hub.recover_ports & bit != 0 {
            // A pending hub report may prohibit power even on a healthy port.
            if hub.changed & 1 != 0 {
                hub.changed |= bit;
                return Next::Done;
            }
            hub.recover_ports &= !bit;
            if status & STATUS_POWER == 0 {
                self.port_request(job, now, SET_FEATURE, FEATURE_POWER, place.port);
                job.step = Step::Hub(HubStep::Repower);
                return Next::Wait;
            }
        }
        let mut devices = self.devices.iter_mut().flatten();
        if let Some(device) = devices.find(|device| device.place == place) {
            if gone || !powered(status) || status & STATUS_ENABLED == 0 {
                device.leaving = true;
                device.gone |= gone;
            }
            return Next::Done;
        }
        if connected && powered(status) && self.failures(place).is_some_and(|f| *f < ATTEMPTS) {
            job.go(Step::Settle, now);
            return Next::Wait;
        }
        if gone && status & STATUS_CONNECT_CHANGE != 0 {
            // A device that came before the change was cleared left no other sign.
            self.attend(place);
        }
        Next::Done
    }

    /// Asks the hub for its next change.
    fn listen(&mut self, index: usize) {
        let buffer = self.access.address(FIRST_DEVICE + 2 * index) + REPORTS as u64;
        let Some(hub) = self.devices[index].as_mut().and_then(|d| d.hub.as_mut()) else {
            return;
        };
        let length = u32::from(hub.length);
        let entry = hub
            .ring
            .push(&mut self.access, buffer, length, INTERRUPT_TRANSFER);
        hub.pending = Some(entry);
        let endpoint = hub.endpoint;
        self.ring_doorbell(index as u8 + 1, endpoint);
    }
    /// Takes a change report. Returns `false` when the event does not belong to a hub.
    pub(super) fn hub_report(
        &mut self,
        index: usize,
        endpoint: u8,
        pointer: u64,
        code: u8,
        left: usize,
    ) -> bool {
        let Some(device) = self.devices.get_mut(index).and_then(Option::as_mut) else {
            return false;
        };
        let Some(hub) = &mut device.hub else {
            return false;
        };
        if hub.endpoint != endpoint || hub.pending != Some(pointer) || device.leaving {
            return true;
        }
        hub.pending = None;
        let length = usize::from(hub.length);
        if !matches!(code, SUCCESS | SHORT_PACKET) || left > length {
            device.leaving = true;
            return true;
        }
        self.access.barrier();
        // Only the bytes that arrived count.
        let arrived = (1u32 << (8 * (length - left).min(2))) - 1;
        let page = FIRST_DEVICE + 2 * index;
        let report = (self.access.load32(page, REPORTS) & arrived) as u16;
        let ports = ((2u32 << hub.ports) - 1) as u16;
        hub.changed |= report & ports;
        self.listen(index);
        true
    }
}

/// Steps with the control endpoint of a hub.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HubStep {
    // The start of a hub.
    Descriptor,
    Context,
    Power(u8),
    Powered,
    // A change at a port.
    Look,
    Acknowledge { status: u32, left: u8 },
    Repower,
    Recovering,
    // The start of a device behind a hub.
    Reset,
    Wait(u8),
    Check(u8),
    Enabled,
    // Quiesce child EP0 before touching the shared translator.
    StopTt { hub: u8, address: u8 },
    // The failed child remains owned until both control directions are cleared.
    ClearTt { hub: u8, address: u8, input: bool },
    // The end of a device behind a hub.
    Close,
}
