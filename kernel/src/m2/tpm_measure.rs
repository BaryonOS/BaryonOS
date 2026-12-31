//! Measures the TPM of ONE computer, step 3 of ADR-TRIAL-INSTALLATION: how long the exchanges of
//! an account take there, whether a cancelled command ends in time, whether PCR 7 is the same at
//! the next start and whether an orderly stop prevents a counted attempt.
//!
//! It runs the code of the sign-in (`auth-core`, the driver and their limits) in the kernel, on an
//! account that nobody has. It starts no disk, no USB and no process. The setting
//! `BARYON_TRIAL_EK_NAME` names the endorsement key; with another key it stores nothing.
//!
//! Two starts. The first leaves a note in the TPM, and the second removes everything that both
//! made. It never clears the TPM, changes no password or limit, tries no wrong password and makes
//! no counter. A start after a failure only removes.
use super::{
    clock::{rdtsc, Clock},
    paging::{zero_dynamic, Paging},
    FRAME_COUNT,
};
use crate::serial::{self, Line};
use auth_core::{
    derive::{self, Memory},
    keyed::{Keyed, Link, Look, ENTROPY},
    protector::{enrol, unlock, Account, Derive, Fault as Refused, Secret, Set, Tpm},
};
use boot_protocol::{
    acpi::{Discovery, TpmTable},
    firmware::SecureBoot,
    BootInfo,
};
use core::{
    arch::asm,
    hint::{black_box, spin_loop},
    ptr,
};
use kernel_core::{auth_tpm::TOTAL_TICKS, Frames, Owner, PAGE};
use keyring_core::{
    o2::{records::Name, rk::RecoveryKey},
    Drbg,
};
use nieuw_os_tpm_crb::{
    codec::{
        self, Command, EkKind, EkPlace, NvDefinition, NvIndex, Password, Request, Response,
        EPOCH_ATTRIBUTES, MAX_COMMAND, MAX_RESPONSE,
    },
    o2::{Answer, Exchange, Op, MEASURE_FIRST, MEASURE_NOTE},
    orderly::COMMAND,
    transport::{self, Failure, Fault, Io, IoError, Poll, RawPoll, Register, Ticket, Transport},
    zeroize::Zeroizing,
};
use update_core::trial_tpm::{DIGEST_CLOSED, P_CLOSED};

const WINDOW: u64 = 0x3f18_0000;
/// Read as volatile, so that two builds differ in these bytes only.
static BOUND: tpm_session::EkName = *include_bytes!(env!("BARYON_TRIAL_EK_NAME"));
/// An RSA key can take minutes: 5 at most.
const LONG: u64 = 30_000;
/// The kernel of the sign-in counts in ticks of 10 ms, and so do its limits.
const TICK_MS: u64 = 10;
const TIMES: usize = 3;
/// The pause before a command is sent again, 50 ms, and how long that goes on, 5 s.
const AGAIN: u64 = 5;
const PATIENCE: u64 = 500;
/// TPM_RC_HANDLE for the first handle: nothing is there. TPM_RC_NV_UNINITIALIZED: never written.
const EMPTY: u32 = 0x18b;
const UNWRITTEN: u32 = 0x14a;
/// The note: OWNERWRITE, AUTHREAD and NO_DA, 8 bytes: the part that is done, the wrong attempts at
/// the beginning, and the first six bytes of PCR 7.
const NOTE: u32 = 0x0204_0002;
const WRITTEN: u32 = 0x2000_0000;
const BEGUN: u8 = 1;
const FIRST_DONE: u8 = 2;

struct Mmio;
fn barrier() {
    // SAFETY: MFENCE has no operands; it orders the volatile accesses of the device page.
    unsafe { asm!("mfence", options(nostack, preserves_flags)) }
}
impl Mmio {
    fn buffer(offset: usize, len: usize) -> Result<u64, IoError> {
        let end = offset.checked_add(len).ok_or(IoError)?;
        if end > transport::BUFFER_SIZE {
            return Err(IoError);
        }
        Ok(WINDOW + transport::BUFFER_OFFSET as u64 + offset as u64)
    }
}
impl Io for Mmio {
    fn read32(&mut self, register: Register) -> Result<u32, IoError> {
        barrier();
        // SAFETY: `run` mapped this one device page before it made the only `Mmio`. The typed
        // offsets are aligned registers in it.
        let value = unsafe { ((WINDOW + register as u64) as *const u32).read_volatile() };
        barrier();
        Ok(u32::from_le(value))
    }
    fn write32(&mut self, register: Register, value: u32) -> Result<(), IoError> {
        if !matches!(
            register,
            Register::LocalityControl
                | Register::ControlRequest
                | Register::Cancel
                | Register::Start
        ) {
            return Err(IoError);
        }
        barrier();
        // SAFETY: As in `read32`, and only the four control registers.
        unsafe { ((WINDOW + register as u64) as *mut u32).write_volatile(value.to_le()) };
        barrier();
        Ok(())
    }
    fn read_buffer(&mut self, offset: usize, out: &mut [u8]) -> Result<(), IoError> {
        let from = Self::buffer(offset, out.len())?;
        barrier();
        for (at, byte) in (from..).zip(out) {
            // SAFETY: The whole range is in the buffer of the mapped page.
            *byte = unsafe { (at as *const u8).read_volatile() };
        }
        barrier();
        Ok(())
    }
    fn write_buffer(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError> {
        let to = Self::buffer(offset, bytes.len())?;
        barrier();
        for (at, byte) in (to..).zip(bytes) {
            // SAFETY: As in `read_buffer`.
            unsafe { (at as *mut u8).write_volatile(*byte) };
        }
        barrier();
        Ok(())
    }
    // The transport uses its adapter no more after this.
    fn quarantine(&mut self) {}
}

/// One slowest time for each command code.
#[derive(Clone, Copy)]
struct Slowest {
    code: u32,
    micros: u64,
}

struct Bench {
    transport: Transport<Mmio>,
    clock: Clock,
    since: u64,
    slowest: [Slowest; 40],
    /// For the key from the password, and the slowest time of that.
    memory: &'static mut Memory,
    derived: u64,
}
type Got<T> = Result<T, Failure>;

const PROTOCOL: Failure = Failure {
    fault: Fault::Protocol,
    effect: transport::Effect::Unknown,
};

impl Bench {
    fn now(&self) -> u64 {
        (rdtsc() - self.since) / (self.clock.per_ms * TICK_MS)
    }
    fn micros(&self, since: u64) -> u64 {
        (rdtsc() - since).saturating_mul(1000) / self.clock.per_ms
    }
    fn note_time(&mut self, code: u32, since: u64) {
        let micros = self.micros(since);
        let slot = self
            .slowest
            .iter_mut()
            .find(|slot| slot.code == code || slot.code == 0);
        if let Some(slot) = slot {
            slot.code = code;
            slot.micros = slot.micros.max(micros);
        }
    }
    fn acquire(&mut self) -> Got<()> {
        let now = self.now();
        let ticket = self.transport.acquire(now, now + COMMAND)?;
        while !self.transport.poll_ready(ticket, self.now())? {
            spin_loop();
        }
        Ok(())
    }
    fn release(&mut self) -> Got<()> {
        let now = self.now();
        let ticket = self.transport.release(now, now + COMMAND)?;
        while !self.transport.poll_released(ticket, self.now())? {
            spin_loop();
        }
        Ok(())
    }
    fn send(&mut self, command: &Command, ends: u64) -> Got<Ticket> {
        let now = self.now();
        self.transport
            .execute(command, now, ends.max(now + 1), COMMAND)
    }
    fn pause(&self, ticks: u64) {
        let ends = self.now() + ticks;
        while self.now() < ends {
            spin_loop();
        }
    }
    /// One command outside an exchange. A TPM that did nothing and says so is asked again.
    fn ask(&mut self, request: Request, limit: u64) -> Got<Response> {
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        let command = codec::encode(request, &mut bytes[..]).map_err(|_| PROTOCOL)?;
        let ends = self.now() + PATIENCE;
        loop {
            match self.once(&command, limit) {
                Err(Failure {
                    fault: Fault::Tpm(rc),
                    ..
                }) if codec::did_nothing(rc) && self.now() < ends => self.pause(AGAIN),
                result => return result,
            }
        }
    }
    fn once(&mut self, command: &Command, limit: u64) -> Got<Response> {
        let since = rdtsc();
        let ticket = self.send(command, self.now() + limit)?;
        loop {
            match self.transport.poll(ticket, self.now()) {
                Ok(Poll::Pending) => spin_loop(),
                result => {
                    // The key has its own line, and shares its code with the storage key.
                    if limit != LONG {
                        self.note_time(code(command.bytes()), since);
                    }
                    return match result? {
                        Poll::Complete(response) => Ok(response),
                        Poll::Pending => Err(PROTOCOL),
                    };
                }
            }
        }
    }
    fn plain(&mut self, request: Request) -> Got<Response> {
        self.ask(request, COMMAND)
    }
    fn done(&mut self, request: Request) -> Got<()> {
        match self.plain(request)? {
            Response::Empty => Ok(()),
            _ => Err(PROTOCOL),
        }
    }
    /// The commands of an exchange until it ends or asks something: what the kernel of the
    /// sign-in does between two answers of the AUTH process.
    fn drive(&mut self, exchange: &mut Exchange, ends: u64) -> Result<(), Refused> {
        let mut bytes = Zeroizing::new([0; MAX_COMMAND]);
        let mut raw = Zeroizing::new([0; MAX_RESPONSE]);
        while !exchange.waiting() {
            let Some(command) = exchange.command(&mut bytes[..]) else {
                return Ok(());
            };
            let Ok(command) = command else {
                exchange.abort();
                continue;
            };
            let since = rdtsc();
            // A flush gets its own time, so that nothing stays in the TPM.
            let ends = if exchange.ended() {
                self.now() + COMMAND
            } else {
                ends
            };
            let limit = ends.min(self.now() + COMMAND);
            let ticket = self.send(&command, limit).map_err(told)?;
            let answer = loop {
                let answer = if exchange.raw() {
                    match self.transport.poll_raw(ticket, self.now(), &mut raw) {
                        Ok(RawPoll::Pending) => None,
                        Ok(RawPoll::Complete(length)) => Some(Ok(Answer::Raw(&raw[..length]))),
                        Err(error) => Some(Err(error)),
                    }
                } else {
                    match self.transport.poll(ticket, self.now()) {
                        Ok(Poll::Pending) => None,
                        Ok(Poll::Complete(response)) => Some(Ok(Answer::Decoded(response))),
                        Err(error) => Some(Err(error)),
                    }
                };
                match answer {
                    Some(answer) => break answer,
                    None => spin_loop(),
                }
            };
            self.note_time(code(command.bytes()), since);
            let answer = match answer {
                Ok(answer) => answer,
                Err(Failure {
                    fault: Fault::Tpm(rc),
                    ..
                }) => {
                    if codec::did_nothing(rc) {
                        self.pause(AGAIN);
                    }
                    Answer::Refused(rc)
                }
                Err(error) => {
                    exchange.abort();
                    return Err(told(error));
                }
            };
            exchange.accept(answer).map_err(|_| Refused::Unavailable)?;
        }
        Ok(())
    }

    fn count(&mut self) -> Got<[u32; 4]> {
        match self.plain(Request::Properties {
            first: 0x20e,
            count: 4,
        })? {
            Response::Properties {
                count: 4, values, ..
            } => Ok(core::array::from_fn(|at| values[at].value)),
            _ => Err(PROTOCOL),
        }
    }
    fn permanent(&mut self) -> Got<[u32; 2]> {
        match self.plain(Request::Properties {
            first: 0x200,
            count: 2,
        })? {
            Response::Properties {
                count: 2, values, ..
            } => Ok([values[0].value, values[1].value]),
            _ => Err(PROTOCOL),
        }
    }
    fn pcr(&mut self, pcr: u8) -> Got<[u8; 32]> {
        match self.plain(Request::PcrRead { pcr })? {
            Response::Pcr { digest, .. } => Ok(digest),
            _ => Err(PROTOCOL),
        }
    }
    /// The attributes of an index without WRITTEN, when it is there.
    fn there(&mut self, index: u32) -> Got<Option<u32>> {
        let index = NvIndex::new(index).map_err(|_| PROTOCOL)?;
        match self.plain(Request::NvIndexPresent { index })? {
            Response::NvIndexPresent(false) => return Ok(None),
            Response::NvIndexPresent(true) => {}
            _ => return Err(PROTOCOL),
        }
        match self.plain(Request::NvReadPublicArea { index })? {
            Response::NvPublicArea(area) if area.size == 8 => Ok(Some(area.attributes & !WRITTEN)),
            Response::NvPublicArea(_) => Ok(Some(0)),
            _ => Err(PROTOCOL),
        }
    }
    fn undefine(&mut self, index: u32) -> Got<()> {
        self.done(Request::NvUndefineSpace {
            index: NvIndex::new(index).map_err(|_| PROTOCOL)?,
            owner_auth: empty(),
        })?;
        match self.there(index)? {
            None => Ok(()),
            Some(_) => Err(PROTOCOL),
        }
    }
    fn write_note(&mut self, note: &[u8; 8]) -> Got<()> {
        self.done(Request::NvWriteOwner {
            index: NvIndex::new(MEASURE_NOTE).map_err(|_| PROTOCOL)?,
            owner_auth: empty(),
            data: note,
        })
    }
    fn read_note(&mut self) -> Got<[u8; 8]> {
        let request = Request::NvRead {
            index: NvIndex::new(MEASURE_NOTE).map_err(|_| PROTOCOL)?,
            auth: empty(),
            size: 8,
            offset: 0,
        };
        match self.plain(request) {
            Ok(Response::Data { len: 8, bytes }) => {
                Ok(*bytes.first_chunk().expect("longer than 8"))
            }
            // Made and not written yet: the power went off in between.
            Err(Failure {
                fault: Fault::Tpm(UNWRITTEN),
                ..
            }) => Ok([0; 8]),
            Err(error) => Err(error),
            _ => Err(PROTOCOL),
        }
    }
    /// Whether the RSA key of the setting is at our own place.
    fn kept(&mut self) -> Got<Option<bool>> {
        let place = EkPlace::Own;
        match self.plain(Request::ReadEk { place }) {
            Ok(Response::EndorsementStored(public)) => {
                Ok(Some(tpm_session::ek_name(&public) == bound()))
            }
            Err(Failure {
                fault: Fault::Tpm(EMPTY),
                ..
            }) => Ok(None),
            Err(error) => Err(error),
            _ => Err(PROTOCOL),
        }
    }
    /// Takes away what the measurement made. The note goes last: without it nothing of ours is left.
    fn tidy(&mut self) -> Got<()> {
        if self.kept()?.is_some() {
            // `measure` stopped for another key than ours.
            self.done(Request::RemoveOwnEk)?;
            if self.kept()?.is_some() {
                return Err(PROTOCOL);
            }
        }
        if self.there(MEASURE_FIRST)?.is_some() {
            self.undefine(MEASURE_FIRST)?;
        }
        self.undefine(MEASURE_NOTE)
    }
    /// Makes the endorsement key and says how long that took; `None`: another key than the setting.
    fn key(&mut self, kind: EkKind) -> Got<Option<codec::ObjectHandle>> {
        let since = rdtsc();
        let response = self.ask(Request::CreateEk { kind }, LONG)?;
        fact(b"THE KEY. MICROSECONDS: ", self.micros(since));
        let Response::Endorsement { handle, public } = response else {
            return Err(PROTOCOL);
        };
        if tpm_session::ek_name(&public) == bound() {
            say(b"THE KEY IS: SAME");
            return Ok(Some(handle));
        }
        say(b"THE KEY IS: OTHER");
        self.done(Request::FlushObject { handle })?;
        Ok(None)
    }
    fn basics(&mut self) -> Got<()> {
        for _ in 0..TIMES {
            self.permanent()?;
            self.pcr(7)?;
            self.random()?;
        }
        Ok(())
    }
    fn random(&mut self) -> Got<Zeroizing<[u8; ENTROPY]>> {
        let mut out = Zeroizing::new([0; ENTROPY]);
        for part in out.chunks_mut(32) {
            let mut bytes = [0; MAX_COMMAND];
            let command = codec::encode(
                Request::GetRandom {
                    count: part.len() as u8,
                },
                &mut bytes,
            )
            .map_err(|_| PROTOCOL)?;
            let mut raw = Zeroizing::new([0; MAX_RESPONSE]);
            let mut since = rdtsc();
            let ends = self.now() + PATIENCE;
            let mut ticket = self.send(&command, self.now() + COMMAND)?;
            let length = loop {
                match self.transport.poll_raw(ticket, self.now(), &mut raw) {
                    Ok(RawPoll::Pending) => spin_loop(),
                    Ok(RawPoll::Complete(length)) => break length,
                    Err(Failure {
                        fault: Fault::Tpm(rc),
                        ..
                    }) if codec::did_nothing(rc) && self.now() < ends => {
                        self.pause(AGAIN);
                        since = rdtsc();
                        ticket = self.send(&command, self.now() + COMMAND)?;
                    }
                    Err(error) => return Err(error),
                }
            };
            self.note_time(code(command.bytes()), since);
            let got = command
                .decode_random(&raw[..length])
                .map_err(|_| PROTOCOL)?;
            part.copy_from_slice(got.get(..part.len()).ok_or(PROTOCOL)?);
        }
        Ok(out)
    }
    /// The orderly stop of the sign-in: after it the power may go. Like there, three times at most.
    fn stop(&mut self) -> Got<()> {
        let mut left = 3;
        while let Err(error) = self.done(Request::Shutdown(codec::Startup::Clear)) {
            left -= 1;
            if left == 0 {
                return Err(error);
            }
            self.pause(100);
        }
        self.release()
    }
}

/// The TPM as the AUTH process has it: one exchange at a time in a salted session.
struct Service<'a> {
    bench: &'a mut Bench,
    exchange: Exchange,
    ends: u64,
}
impl Link for &mut Service<'_> {
    fn begin(&mut self, _: Op, request: &[u8]) -> Result<(), Refused> {
        self.exchange.request_mut().copy_from_slice(request);
        self.exchange.start().map_err(|_| Refused::Unavailable)
    }
    fn next(&mut self, look: &mut Look) -> Result<(), Refused> {
        self.bench.drive(&mut self.exchange, self.ends)?;
        if !self.exchange.waiting() {
            self.exchange
                .outcome()
                .map_err(|rc| rc.map_or(Refused::Unavailable, Refused::Refused))?;
        }
        self.exchange
            .look(&bound(), &mut look.0)
            .map_err(|_| Refused::Unavailable)
    }
    fn answer(&mut self, number: u64, bytes: &[u8]) -> Result<(), Refused> {
        self.exchange
            .answer(number, bytes)
            .map_err(|_| Refused::Unavailable)
    }
    fn abandon(&mut self) {
        self.exchange.abort();
        let _ = self.bench.drive(&mut self.exchange, self.ends);
    }
    fn entropy(&mut self) -> Result<Zeroizing<[u8; ENTROPY]>, Refused> {
        self.bench.random().map_err(told)
    }
}
impl Tpm for Bench {
    fn run(&mut self, op: Op, request: &[u8], reply: &mut [u8]) -> Result<(), Refused> {
        let since = rdtsc();
        let ends = self.now() + TOTAL_TICKS;
        let result = Keyed(&mut Service {
            exchange: Exchange::keyed(op, &bound()),
            bench: self,
            ends,
        })
        .run(op, request, reply);
        // Above every command code.
        self.note_time(OPERATION | op as u32, since);
        result
    }
}
impl Derive for Bench {
    /// What the AUTH process does in the memory that the kernel gives it.
    fn derive(&mut self, secret: &[u8], salt: &[u8; 32]) -> Result<Secret, Refused> {
        let since = rdtsc();
        let key = derive::key(secret, salt, self.memory).ok_or(Refused::LittleMemory);
        self.derived = self.derived.max(self.micros(since));
        key
    }
}
const OPERATION: u32 = 1 << 31;

fn told(error: Failure) -> Refused {
    report(error);
    match error.fault {
        Fault::Tpm(rc) => Refused::Refused(rc),
        _ => Refused::Unavailable,
    }
}
fn code(command: &[u8]) -> u32 {
    u32::from_be_bytes(command[6..10].try_into().expect("a header"))
}
fn empty() -> Password<'static> {
    Password::new(&[]).expect("no password")
}
fn bound() -> tpm_session::EkName {
    // SAFETY: The static is initialized, `Copy` and never written.
    unsafe { ptr::addr_of!(BOUND).read_volatile() }
}
/// The kind that this Name says, as in `Exchange::keyed`.
fn kind() -> EkKind {
    match tpm_session::ek_kind(&bound()) {
        Some(kind) => kind,
        None => stop(1, b"SETTING"),
    }
}

pub(super) fn run(
    info: &BootInfo,
    discovery: &Discovery,
    frames: &mut Frames<FRAME_COUNT>,
    paging: &mut Paging,
) -> ! {
    // The mark that `tools/release_image_gate.py` refuses, whole in the file.
    serial::write(black_box(b"BOOT:TRIAL_INSTALLATION:NOT_A_RELEASE\n"));
    step(1, b"LOOKING, NO CHANGES");
    let clock = Clock::calibrate().unwrap_or_else(|| stop(1, b"NO_CLOCK"));
    say(match super::secure_boot(info) {
        Some(SecureBoot::Enabled) => b"SECURE BOOT: ON",
        Some(SecureBoot::Disabled) => b"SECURE BOOT: OFF",
        _ => b"SECURE BOOT: NOT KNOWN",
    });
    if !matches!(
        discovery.tpm,
        TpmTable::Found {
            start_method: 7,
            control_area,
        } if control_area == transport::BASE + 0x40
    ) {
        stop(1, b"OTHER_PLACE");
    }
    if crate::screen::base() == 0 {
        stop(1, b"PICTURE");
    }
    // A new page table needs it.
    paging.begin_scratch(frames);
    if paging.map_tpm_crb(frames).is_err() {
        stop(1, b"MAPPING");
    }
    let memory = memory(frames, paging);
    let mut bench = Bench {
        transport: Transport::new(Mmio),
        clock,
        since: rdtsc(),
        slowest: [Slowest { code: 0, micros: 0 }; 40],
        memory,
        derived: 0,
    };
    let mut made = false;
    match measure(&mut bench, &mut made) {
        Ok(end) => {
            table(&bench);
            say(end);
            finish(true)
        }
        Err((at, code)) => {
            table(&bench);
            // An orderly stop also here, when the TPM still works.
            let orderly = bench.stop().is_ok();
            say(if orderly {
                b"THE TPM STOPPED IN ORDER: YES"
            } else {
                b"THE TPM STOPPED IN ORDER: NO"
            });
            if made {
                say(b"START THIS DRIVE AGAIN: IT REMOVES WHAT IS LEFT");
            }
            stop(at, code)
        }
    }
}

/// 64 MiB of this kernel's own pages at a place that nothing else uses. Called once.
fn memory(frames: &mut Frames<FRAME_COUNT>, paging: &mut Paging) -> &'static mut Memory {
    const PLACE: u64 = 0x6800_0000;
    const LENGTH: u64 = (derive::BLOCKS << 10) as u64;
    for va in (PLACE..PLACE + LENGTH).step_by(PAGE as usize) {
        let Ok(pa) = frames.allocate(Owner::Kernel, zero_dynamic) else {
            stop(1, b"LITTLE_MEMORY")
        };
        paging.map(frames, va, pa, true, false);
    }
    // SAFETY: These pages are mapped writable and zero, nothing else has them or this place, and
    // the one call makes the one reference. Every bit pattern is a block.
    unsafe { core::slice::from_raw_parts_mut(PLACE as *mut _, derive::BLOCKS) }
}

type Ended = Result<&'static [u8], (u64, &'static [u8])>;
/// Reports a failure and names the step.
fn at<T>(step: u64, result: Got<T>) -> Result<T, (u64, &'static [u8])> {
    result.map_err(|error| {
        report(error);
        (step, b"TPM" as &[u8])
    })
}

/// `made`: something of ours can be in the TPM.
#[inline(never)]
fn measure(bench: &mut Bench, made: &mut bool) -> Ended {
    at(1, bench.acquire())?;
    let [flags, start] = at(1, bench.permanent())?;
    let [failed, most, interval, _] = at(1, bench.count())?;
    fact(b"WRONG ATTEMPTS AT THE START: ", failed.into());
    // Owner or endorsement password, locked out now; the owner and endorsement hierarchy are on.
    if flags & 0x203 != 0 || start & 6 != 6 {
        return Err((1, b"PASSWORD_OR_LOCKED"));
    }
    if !(1..=32).contains(&most) || interval < 600 {
        return Err((1, b"LIMITS"));
    }
    let note = match at(1, bench.there(MEASURE_NOTE))? {
        None => None,
        Some(NOTE) => Some(at(1, bench.read_note())?),
        Some(_) => return Err((1, b"FOREIGN")),
    };
    let index = at(1, bench.there(MEASURE_FIRST))?;
    let kept = at(1, bench.kept())?;
    if index.is_some_and(|index| index != EPOCH_ATTRIBUTES)
        || note.is_none() && (index.is_some() || kept.is_some())
        || kept == Some(false)
    {
        return Err((1, b"FOREIGN"));
    }
    // A cut after the sign-in can count one attempt. That one may not lock the TPM for everybody.
    if note.is_none() && failed + 1 >= most {
        return Err((1, b"ONE_ATTEMPT_LEFT"));
    }
    let pcr7 = at(1, bench.pcr(7))?;
    let mut mark = [0, failed as u8, 0, 0, 0, 0, 0, 0];
    mark[2..].copy_from_slice(&pcr7[..6]);
    *made = note.is_some();
    match note {
        None => first(bench, made, mark),
        Some(before) if before[0] == FIRST_DONE => second(bench, made, before, mark),
        Some(_) => {
            step(2, b"REMOVING WHAT AN EARLIER START LEFT");
            at(2, bench.tidy())?;
            *made = false;
            at(2, bench.stop())?;
            Ok(b"MEASURE:REMOVED. NOTHING IS LEFT. TAKE THIS DRIVE OUT. AGAIN ONLY TO MEASURE")
        }
    }
}

#[inline(never)]
fn first(bench: &mut Bench, made: &mut bool, mut mark: [u8; 8]) -> Ended {
    say(b"THIS IS START 1 OF 2");
    step(2, b"SHORT COMMANDS");
    at(2, bench.basics())?;
    step(3, b"MAKING THE KEY. AT MOST 5 MINUTES");
    let Some(key) = at(3, bench.key(kind()))? else {
        return Err((3, b"OTHER_COMPUTER"));
    };

    step(4, b"MAKING AN ACCOUNT THAT NOBODY HAS");
    let index = NvIndex::new(MEASURE_NOTE).map_err(|_| (4, b"NOTE" as &[u8]))?;
    *made = true;
    let public = NvDefinition {
        index,
        attributes: NOTE,
        auth_policy: None,
        size: 8,
    };
    at(
        4,
        bench.done(Request::NvDefineSpace {
            owner_auth: empty(),
            public,
        }),
    )?;
    mark[0] = BEGUN;
    at(4, bench.write_note(&mark))?;
    if kind() == EkKind::Rsa2048 {
        let place = EkPlace::Own;
        at(4, bench.done(Request::StoreEk { key, place }))?;
    }
    at(4, bench.done(Request::FlushObject { handle: key }))?;
    // The loader of the product does this at every start; the power takes it away again.
    if at(4, bench.pcr(13))? != P_CLOSED {
        let digest = &DIGEST_CLOSED;
        let auth = empty();
        at(
            4,
            bench.done(Request::PcrExtend {
                pcr: 13,
                auth,
                digest,
            }),
        )?;
    }
    let seed = at(4, bench.random())?;
    let mut drbg = Drbg::from_entropy(&seed[..]);
    let set = accounts(bench, &mut drbg)?;

    step(5, b"SIGNING IN WITH IT");
    for _ in 0..TIMES {
        let since = rdtsc();
        unlock(bench, &set.slots(), PASSWORD).map_err(|_| (5, b"SIGN_IN" as &[u8]))?;
        fact(b"ONE SIGN-IN. MICROSECONDS: ", bench.micros(since));
    }
    let [failed, ..] = at(5, bench.count())?;
    fact(b"WRONG ATTEMPTS AT THE END: ", failed.into());
    mark[..2].copy_from_slice(&[FIRST_DONE, failed as u8]);
    at(5, bench.write_note(&mark))?;
    step(6, b"STOPPING THE TPM");
    at(6, bench.stop())?;
    Ok(b"MEASURE:FIRST_DONE. TURN OFF AND START THIS DRIVE AGAIN FOR PART 2")
}

/// Nobody has this account, so its password protects nothing.
const PASSWORD: &[u8] = b"measurement";

#[inline(never)]
fn accounts(bench: &mut Bench, drbg: &mut Drbg) -> Result<Set, (u64, &'static [u8])> {
    let paper = RecoveryKey::generate(drbg);
    let mut made = None;
    for _ in 0..TIMES {
        let since = rdtsc();
        let account = Account {
            number: 1,
            name: Name::new(b"Test").ok_or((4, b"NAME" as &[u8]))?,
            taken: &[],
        };
        let (set, _) = enrol(bench, drbg, &account, PASSWORD, (1, &paper))
            .map_err(|_| (4, b"ACCOUNT" as &[u8]))?;
        fact(b"ONE ACCOUNT. MICROSECONDS: ", bench.micros(since));
        made = Some(set);
    }
    made.ok_or((4, b"ACCOUNT"))
}

/// Opens no sealed value, so a TPM that hangs after the cancel cannot count an attempt.
#[inline(never)]
fn second(bench: &mut Bench, made: &mut bool, before: [u8; 8], now: [u8; 8]) -> Ended {
    say(b"THIS IS START 2 OF 2");
    // From here on the next start only removes.
    at(1, bench.write_note(&[BEGUN; 8]))?;
    fact(b"WRONG ATTEMPTS AT THE END OF START 1: ", before[1].into());
    // The TPM also takes an attempt back after a while.
    say(match (before[1], now[1]) {
        (before, now) if now > before => b"AN ATTEMPT WAS COUNTED: YES",
        (0, _) => b"AN ATTEMPT WAS COUNTED: NO",
        _ => b"AN ATTEMPT WAS COUNTED: NOT KNOWN",
    });
    say(if before[2..] == now[2..] {
        b"PCR 7 IS THE SAME: YES"
    } else {
        b"PCR 7 IS THE SAME: NO"
    });
    step(2, b"SHORT COMMANDS");
    at(2, bench.basics())?;
    step(3, b"MAKING THE KEY AGAIN. AT MOST 5 MINUTES");
    let Some(handle) = at(3, bench.key(kind()))? else {
        return Err((3, b"OTHER_COMPUTER"));
    };
    at(3, bench.done(Request::FlushObject { handle }))?;
    step(4, b"REMOVING WHAT WE MADE");
    at(4, bench.tidy())?;
    *made = false;
    say(b"READ BACK: NOTHING OF THIS DRIVE IS LEFT IN THE TPM");
    step(5, b"CANCELLING A COMMAND");
    cancel(bench)?;
    let [failed, ..] = at(5, bench.count())?;
    fact(b"WRONG ATTEMPTS AT THE END: ", failed.into());
    step(6, b"STOPPING THE TPM");
    at(6, bench.stop())?;
    Ok(b"MEASURE:COMPLETE. TAKE A PHOTO, TURN OFF AND TAKE THIS DRIVE OUT")
}

/// Makes the key once more and takes that back after 200 ms.
#[inline(never)]
fn cancel(bench: &mut Bench) -> Result<(), (u64, &'static [u8])> {
    let mut bytes = [0; MAX_COMMAND];
    let command = codec::encode(Request::CreateEk { kind: kind() }, &mut bytes)
        .map_err(|_| (5, b"CANCEL" as &[u8]))?;
    let mut ticket = at(5, bench.send(&command, bench.now() + LONG))?;
    let mut since = bench.now();
    let ends = since + PATIENCE;
    while bench.now() < since + 200 / TICK_MS {
        match bench.transport.poll(ticket, bench.now()) {
            Ok(Poll::Pending) => spin_loop(),
            Ok(Poll::Complete(Response::Endorsement { handle, .. })) => {
                say(b"THE CANCEL: NOT MEASURED, THE COMMAND WAS READY FIRST");
                return at(5, bench.done(Request::FlushObject { handle }));
            }
            Ok(Poll::Complete(_)) => return Err((5, b"CANCEL")),
            Err(Failure {
                fault: Fault::Tpm(rc),
                ..
            }) if codec::did_nothing(rc) && bench.now() < ends => {
                bench.pause(AGAIN);
                ticket = at(5, bench.send(&command, bench.now() + LONG))?;
                since = bench.now();
            }
            Err(error) => return at(5, Err(error)),
        }
    }
    at(5, bench.transport.cancel(ticket, bench.now()))?;
    let since = rdtsc();
    loop {
        match bench.transport.poll(ticket, bench.now()) {
            Ok(Poll::Pending) => spin_loop(),
            Err(Failure {
                fault: Fault::Cancelled,
                ..
            }) => break,
            Err(error) => return at(5, Err(error)),
            Ok(_) => return Err((5, b"CANCEL")),
        }
    }
    fact(b"THE CANCEL. MICROSECONDS: ", bench.micros(since));
    Ok(())
}

/// What the numbers of a command and of an operation are, is in TPM2-CRB.md.
fn table(bench: &Bench) {
    say(b"SLOWEST, IN MICROSECONDS. A COMMAND HAS 2100000, AN OPERATION 10000000");
    let mut line = Line::new();
    let mut parts = 0;
    for slot in bench.slowest.iter().filter(|slot| slot.code != 0) {
        line.push(if slot.code & OPERATION == 0 {
            b"C"
        } else {
            b"O"
        });
        line.decimal(u64::from(slot.code & !OPERATION)).push(b"=");
        line.decimal(slot.micros).push(b" ");
        parts += 1;
        if parts % 5 == 0 {
            serial::write(line.push(b"\n").as_bytes());
            line = Line::new();
        }
    }
    if parts % 5 != 0 {
        serial::write(line.push(b"\n").as_bytes());
    }
    if bench.derived != 0 {
        fact(b"A KEY FROM A PASSWORD. MICROSECONDS: ", bench.derived);
    }
    say(b"A COUNTER OF AN ACCOUNT IS NOT MEASURED: SEE C311 FOR AN ESTIMATE");
}

fn report(error: Failure) {
    let (name, rc): (&[u8], u32) = match error.fault {
        Fault::Tpm(rc) => (b"REFUSED", rc),
        Fault::Timeout => (b"TOO LATE", 0),
        Fault::CancelTimeout => (b"NO END AFTER THE CANCEL", 0),
        Fault::Unsupported => (b"NOT SUPPORTED", 0),
        Fault::Quarantined => (b"GIVEN UP", 0),
        _ => (b"PROTOCOL", 0),
    };
    let mut line = Line::new();
    line.push(b"THE TPM: ").push(name).push(b" ");
    line.decimal(rc.into());
    serial::write(line.push(b"\n").as_bytes());
}

fn step(number: u64, text: &[u8]) {
    let mut line = Line::new();
    line.push(b"STEP ").decimal(number);
    line.push(b": ").push(text);
    serial::write(line.push(b"\n").as_bytes());
}
fn fact(name: &[u8], value: u64) {
    let mut line = Line::new();
    line.push(name).decimal(value);
    serial::write(line.push(b"\n").as_bytes());
}
fn say(text: &[u8]) {
    serial::write(Line::new().push(text).push(b"\n").as_bytes());
}
fn stop(step: u64, code: &[u8]) -> ! {
    let mut line = Line::new();
    line.push(b"MEASURE:STOPPED:STEP=").decimal(step);
    serial::write(line.push(b":").push(code).push(b"\n").as_bytes());
    finish(false)
}
/// The page stays. The person turns the computer off with its button.
fn finish(complete: bool) -> ! {
    crate::screen::finish(complete);
    loop {
        // SAFETY: Terminal CPL0 path; IF stays clear.
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
