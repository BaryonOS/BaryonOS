//! Battery, charger and lid of a computer, read through its ACPI tables.
//!
//! Those tables hold programs of the maker. This library runs them within fixed limits and sends
//! each access outside their own memory to a [`Machine`], which may refuse it. It is meant for one
//! process without any other right. It is a library only: nothing starts it yet.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod guard;

use alloc::{vec, vec::Vec};
pub use aml_interpreter::aml::Limit;
use aml_interpreter::aml::{
    namespace::{AmlName, NamespaceLevelKind},
    object::{Object, ObjectType},
    Interpreter,
};
use aml_interpreter::{AmlError, RegionSpace};
use core::str::FromStr;
use guard::Guard;

/// What the tables may reach. The kernel decides this again for itself.
pub trait Machine {
    /// Read `width` bytes (1, 2, 4 or 8; always 1 for the controller).
    fn read(&mut self, space: Space, address: u64, width: u8) -> Result<u64, Refused>;
    /// Whether all these bytes are ordinary memory of the firmware, and not registers of a device.
    fn is_plain_memory(&mut self, address: u64, width: u8) -> bool;
    /// A lock in memory that the firmware uses too. Must not wait long; `Refused` when it is taken.
    fn lock_firmware(&mut self, take: bool) -> Result<(), Refused>;
    fn now_ns(&mut self) -> u64;
    fn sleep_ms(&mut self, milliseconds: u64);
}

/// There is no writing: see [`Counts::kept`] and [`Counts::refused`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Space {
    Memory,
    Port,
    /// A register of the embedded controller, 0 to 255.
    Controller,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refused;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A table whose signature, length or checksum is wrong, or too many of them.
    Table,
    /// The table asked for something that it does not get.
    Refused,
    Limit(Limit),
    /// The program in the table failed or gave an answer of the wrong form.
    Answer,
}

impl From<AmlError> for Error {
    fn from(error: AmlError) -> Self {
        match error {
            AmlError::Refused(_) => Error::Refused,
            AmlError::TooMuch(limit) => Error::Limit(limit),
            AmlError::MethodStackExceeded => Error::Limit(Limit::Steps),
            _ => Error::Answer,
        }
    }
}

/// Limits for one question, for one start method, for loading all tables together, and for all that
/// happens between loading and the first question together.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub steps: u32,
    pub time_ms: u64,
    pub sleep_ms: u64,
}

pub const QUESTION: Limits = Limits {
    steps: 1_000_000,
    time_ms: 500,
    sleep_ms: 200,
};
/// A start method that waits for something that never comes must leave time for the others.
pub const STARTING: Limits = Limits {
    steps: 1_000_000,
    time_ms: 500,
    sleep_ms: 500,
};
pub const LOADING: Limits = Limits {
    steps: 20_000_000,
    time_ms: 5_000,
    sleep_ms: 1_000,
};
pub const MAX_TABLES: usize = 32;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;

/// How the tables behaved. Numbers only.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Counts {
    /// Tables that were not read to their end. Then "no battery" is not certain.
    pub incomplete: u32,
    /// Statements left out while loading, each with everything in it, and devices that could not
    /// say what they are. The same holds.
    pub skipped: u32,
    /// Start methods that failed. [`Answer::started`] says it for each device.
    pub failed_starts: u32,
    /// Accesses that were refused, all writes to ports and controller among them.
    pub refused: u32,
    /// Writes to memory of the firmware that stayed in this process.
    pub kept: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    MilliWatt,
    MilliAmpere,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flow {
    Idle,
    Charging,
    Discharging,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Answer<T> {
    pub value: T,
    /// Whether the start methods for this device all worked. Not so when one never ran because the
    /// device was not there at the start. If not, show the value but do not act
    /// on it. Locking when the lid closes is the exception, because that is the safe side.
    pub started: bool,
}

/// One battery. `None` is "unknown". Names and serial numbers are left out on purpose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    pub unit: Unit,
    pub flow: Flow,
    pub critical: bool,
    pub design: Option<u32>,
    pub full: Option<u32>,
    pub remaining: Option<u32>,
    pub rate: Option<u32>,
    pub millivolt: Option<u32>,
}

impl Battery {
    /// The charge, only when the numbers agree with each other.
    pub fn percent(&self) -> Option<u8> {
        let (full, remaining) = (u64::from(self.full?), u64::from(self.remaining?));
        // A little above full happens when the battery ages.
        if full == 0 || remaining * 100 > full * 105 {
            return None;
        }
        Some((remaining * 100 / full).min(100) as u8)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Battery,
    Charger,
    Lid,
    Controller,
}

#[derive(Clone)]
struct Device {
    path: AmlName,
    kind: Kind,
    started: bool,
}

#[derive(Clone, Copy)]
struct Start {
    there: bool,
    worked: bool,
}

const DEVICES: [(&str, Kind); 4] = [
    ("PNP0C0A", Kind::Battery),
    ("ACPI0003", Kind::Charger),
    ("PNP0C0D", Kind::Lid),
    ("PNP0C09", Kind::Controller),
];

pub struct Reader<M: Machine> {
    machine: Interpreter<Guard<M>>,
    devices: Vec<Device>,
    counts: Counts,
}

const HEADER: usize = 36;
/// Batteries, chargers, lids and controllers together.
const MAX_DEVICES: usize = 32;

impl<M: Machine> Reader<M> {
    /// Check the tables, load them and run the start methods that battery, charger and lid need.
    /// `tables` is the DSDT followed by the SSDTs, each with its header.
    pub fn new(tables: &[&[u8]], machine: M) -> Result<Self, Error> {
        let bytes = tables
            .iter()
            .fold(0usize, |sum, table| sum.saturating_add(table.len()));
        if tables.is_empty() || tables.len() > MAX_TABLES || bytes > MAX_BYTES {
            return Err(Error::Table);
        }
        for (index, table) in tables.iter().enumerate() {
            check(table, if index == 0 { b"DSDT" } else { b"SSDT" })?;
        }

        let mut reader = Reader {
            machine: Interpreter::new(Guard::new(machine), tables[0][8]),
            devices: Vec::new(),
            counts: Counts::default(),
        };
        reader.machine.handler.begin(LOADING);
        for table in tables {
            match reader.machine.load_table(&table[HEADER..]) {
                Ok(skipped) => reader.counts.skipped += skipped,
                Err(_) => reader.counts.incomplete += 1,
            }
            reader.machine.handler.end();
        }
        reader.start();
        reader.machine.handler.end();
        Ok(reader)
    }

    pub fn counts(&self) -> Counts {
        let (refused, kept) = self.machine.handler.counts();
        Counts {
            refused,
            kept,
            ..self.counts
        }
    }

    /// An answer for each battery that is in place, or that could not tell. An empty list means
    /// "none" only if `incomplete` and `skipped` are 0.
    pub fn batteries(&mut self) -> Vec<Result<Answer<Battery>, Error>> {
        let mut found = Vec::new();
        for Device { path, started, .. } in self.all(Kind::Battery) {
            match self.ask(|reader| reader.battery(&path)) {
                Ok(None) => {}
                Ok(Some(value)) => found.push(Ok(Answer { value, started })),
                Err(error) => found.push(Err(error)),
            }
        }
        found
    }

    /// Whether mains power is connected. `None`: the tables do not say.
    pub fn charger(&mut self) -> Result<Option<Answer<bool>>, Error> {
        self.switch(Kind::Charger, "_PSR", |connected, all| connected || all)
    }

    /// Whether the lid is open. With several lids, one closed lid counts as closed.
    pub fn lid_open(&mut self) -> Result<Option<Answer<bool>>, Error> {
        self.switch(Kind::Lid, "_LID", |open, all| open && all)
    }

    fn switch(
        &mut self,
        kind: Kind,
        method: &str,
        join: fn(bool, bool) -> bool,
    ) -> Result<Option<Answer<bool>>, Error> {
        let mut answer: Option<Answer<bool>> = None;
        for Device { path, started, .. } in self.all(kind) {
            if self.ask(|reader| reader.status(&path))? & WORKING == 0 {
                continue;
            }
            let value = self
                .ask(|reader| reader.number(&path, method))?
                .ok_or(Error::Answer)?
                != 0;
            answer = Some(match answer {
                None => Answer { value, started },
                Some(all) => Answer {
                    value: join(value, all.value),
                    started: started && all.started,
                },
            });
        }
        Ok(answer)
    }

    fn all(&self, kind: Kind) -> Vec<Device> {
        self.devices
            .iter()
            .filter(|device| device.kind == kind)
            .cloned()
            .collect()
    }

    fn ask<T>(&mut self, question: impl FnOnce(&Self) -> Result<T, AmlError>) -> Result<T, Error> {
        self.machine.handler.begin(QUESTION);
        let answer = question(self);
        self.machine.handler.end();
        Ok(answer?)
    }

    /// Most tables learn here which system is running and that the controller may be used.
    /// Without it they give a fixed answer that looks real. Only what the three devices need runs.
    fn start(&mut self) {
        let mut all = Vec::new();
        let _ = self.machine.namespace.lock().traverse(|path, level| {
            if level.kind == NamespaceLevelKind::Device {
                all.push(path.clone());
            }
            Ok(true)
        });

        let last = self.machine.handler.deadline(LOADING);
        // Every device depends on the controllers and on the two methods at the root. Those can ask
        // whether the controllers are connected, so these come first.
        let mut common = true;
        let mut controllers = Vec::new();
        let mut initial_complete = true;
        let mut attempted = Vec::new();
        let mut ec_seen = false;
        let mut ec_problem = false;
        self.machine.handler.begin_part(LOADING, last);
        for path in &all {
            match self.kind(path) {
                Ok(Some(Kind::Controller)) => Self::remember_controller(&mut controllers, path),
                Err(error) if out_of_reach(&error) => {
                    initial_complete = false;
                    break;
                }
                Err(_) => initial_complete = false,
                _ => {}
            }
        }
        match self.ec_scopes() {
            Ok((present, scopes)) => {
                ec_seen |= present;
                if initial_complete && controllers.len() == 1 {
                    common &= self.connect_scopes(&scopes, &mut attempted, last);
                }
            }
            Err(error) => {
                common &= self.ec_incomplete(error);
                ec_problem = true;
            }
        }
        for root in ["\\_INI", "\\_SB._INI"] {
            self.machine.handler.begin_part(STARTING, last);
            let result = AmlName::from_str(root)
                .and_then(|path| self.machine.evaluate_if_present(path, vec![]));
            common &= self.started(result.map(drop));
        }
        let mut found = Vec::new();
        self.machine.handler.begin_part(LOADING, last);
        let mut final_complete = true;
        for path in all {
            let kind = match self.kind(&path) {
                Ok(kind) => kind,
                Err(error) if out_of_reach(&error) => {
                    self.counts.incomplete += 1;
                    final_complete = false;
                    break;
                }
                Err(_) => {
                    self.counts.skipped += 1;
                    final_complete = false;
                    None
                }
            };
            if let Some(kind) = kind {
                if kind == Kind::Controller {
                    Self::remember_controller(&mut controllers, &path);
                }
                if found.len() == MAX_DEVICES {
                    self.counts.incomplete += 1;
                    final_complete = false;
                    break;
                }
                found.push((path, kind));
            }
        }
        // A newly visible second controller is ambiguous even if an earlier notification ran.
        match self.ec_scopes() {
            Ok((present, scopes)) => {
                ec_seen |= present;
                if ec_seen && (controllers.len() != 1 || !final_complete) {
                    if !ec_problem {
                        common &= self.ec_incomplete(AmlError::LibUnimplemented);
                    }
                } else if !ec_problem && controllers.len() == 1 {
                    common &= self.connect_scopes(&scopes, &mut attempted, last);
                }
            }
            Err(error) => {
                if !ec_problem {
                    common &= self.ec_incomplete(error);
                }
            }
        }
        // ACPI 6.5, 6.5.1: from the top down; `_INI` only where a device is there, and nothing at all
        // below one that is neither there nor working.
        let mut done: Vec<(AmlName, Start)> = Vec::new();
        for (path, kind) in found {
            let mut line = vec![path.clone()];
            while let Some(parent) = line.last().and_then(|path| path.parent().ok()) {
                if parent == AmlName::root() {
                    break;
                }
                line.push(parent);
            }
            let (mut there, mut started) = (true, true);
            for name in line.into_iter().rev() {
                // Something above the device is not there. The device itself is asked each time.
                if !there {
                    break;
                }
                let known = done.iter().find(|(above, _)| *above == name);
                let start = match known {
                    Some((_, start)) => *start,
                    None => {
                        let start = self.start_one(&name, last);
                        done.push((name.clone(), start));
                        start
                    }
                };
                started &= start.worked;
                there = start.there || name == path;
            }
            if there {
                if kind == Kind::Controller {
                    common &= started;
                }
                self.devices.push(Device {
                    path,
                    kind,
                    started,
                });
            }
        }
        for device in &mut self.devices {
            device.started &= common;
        }
    }

    /// Two distinct identities already prove that the one-slot host interface is ambiguous.
    fn remember_controller(controllers: &mut Vec<AmlName>, path: &AmlName) {
        if controllers.len() < 2 && !controllers.contains(path) {
            controllers.push(path.clone());
        }
    }

    /// Select declaration scopes, never ancestors or aliases of the region declaration.
    /// These bounds check the existing host slot's shape; notification separately requires one controller.
    fn ec_scopes(&self) -> Result<(bool, Vec<AmlName>), AmlError> {
        let mut present = false;
        let mut scopes = Vec::new();
        self.machine.namespace.lock().traverse(|path, level| {
            aml_interpreter::Handler::step(&self.machine.handler)?;
            let mut here = false;
            for (flags, value) in level.values.values() {
                aml_interpreter::Handler::step(&self.machine.handler)?;
                if flags.is_alias() {
                    continue;
                }
                if let Object::OpRegion(region) = &*value.try_read()? {
                    if region.space == RegionSpace::EmbeddedControl {
                        present = true;
                        here = true;
                        // The existing host slot represents only controller registers0..255.
                        if region.base >= 256
                            || !region
                                .base
                                .checked_add(region.length)
                                .is_some_and(|end| end <= 256)
                        {
                            return Err(AmlError::OutsideRegion);
                        }
                    }
                }
            }
            if here {
                if let Some((_, (_, method))) = level
                    .values
                    .iter()
                    .find(|(name, _)| name.as_str() == "_REG")
                {
                    match &*method.try_read()? {
                        Object::Method { flags, .. } | Object::NativeMethod { flags, .. } => {
                            if flags.arg_count() != 2 {
                                return Err(AmlError::MethodArgCountIncorrect);
                            }
                        }
                        other => {
                            return Err(AmlError::ObjectNotOfExpectedType {
                                expected: ObjectType::Method,
                                got: other.typ(),
                            })
                        }
                    }
                    if scopes.len() == MAX_DEVICES {
                        return Err(AmlError::TooMuch(Limit::Size));
                    }
                    scopes.push(path.clone());
                }
            }
            Ok(true)
        })?;
        Ok((present, scopes))
    }

    fn ec_incomplete(&mut self, error: AmlError) -> bool {
        self.counts.incomplete += 1;
        self.started(Err(error))
    }

    fn connect_scopes(
        &mut self,
        scopes: &[AmlName],
        attempted: &mut Vec<AmlName>,
        last: u64,
    ) -> bool {
        let mut worked = true;
        for scope in scopes {
            if attempted.contains(scope) {
                continue;
            }
            if attempted.len() == MAX_DEVICES {
                return self.ec_incomplete(AmlError::TooMuch(Limit::Size));
            }
            attempted.push(scope.clone());
            self.machine.handler.begin_part(STARTING, last);
            let result = if aml_interpreter::Handler::nanos_since_boot(&self.machine.handler) > last
            {
                Err(AmlError::TooMuch(Limit::Time))
            } else {
                let connected = [3, 1].map(|value| Object::Integer(value).wrap()).to_vec();
                child(scope, "_REG")
                    .and_then(|path| self.machine.evaluate_if_present(path, connected))
                    .map(drop)
            };
            worked &= self.started(result);
        }
        worked
    }

    fn start_one(&mut self, path: &AmlName, last: u64) -> Start {
        // `\_SB` was started above and has no status.
        if AmlName::from_str("\\_SB").is_ok_and(|bus| bus == *path) {
            return Start {
                there: true,
                worked: true,
            };
        }
        self.machine.handler.begin_part(STARTING, last);
        let status = self.status(path);
        // Not known is not the same as not there.
        let there = !matches!(status, Ok(status) if status & (PRESENT | WORKING) == 0);
        let mut ran = true;
        let result = status.and_then(|status| {
            let method = child(path, "_INI")?;
            if status & PRESENT == 0 {
                ran = self.machine.namespace.lock().get(method).is_err();
                return Ok(());
            }
            self.machine.evaluate_if_present(method, vec![]).map(drop)
        });
        Start {
            there,
            worked: self.started(result) && ran,
        }
    }

    fn started(&mut self, result: Result<(), AmlError>) -> bool {
        self.machine.handler.end();
        if result.is_err() {
            self.counts.failed_starts += 1;
        }
        result.is_ok()
    }

    /// An error when it is none of the known ones, but a name of it could not be read.
    fn kind(&self, path: &AmlName) -> Result<Option<Kind>, AmlError> {
        let mut result = Ok(None);
        let named = |object: &Object| {
            DEVICES.iter().find(|(name, _)| match object {
                Object::String(text) => text == name,
                Object::Integer(id) => Some(*id) == eisa(name),
                _ => false,
            })
        };
        for id in ["_HID", "_CID"] {
            let value =
                child(path, id).and_then(|path| self.machine.evaluate_if_present(path, vec![]));
            let value = match value {
                Ok(Some(value)) => value,
                Ok(None) => continue,
                Err(error) => {
                    result = Err(error);
                    continue;
                }
            };
            let ids = {
                let object = value.try_read()?;
                match &*object {
                    Object::Package(list) => list.clone(),
                    _ => vec![value.clone()],
                }
            };
            for id in ids {
                // An element can be the name of the object that holds the number or the text.
                match self.machine.resolve_name_path(id) {
                    Ok(id) => {
                        if let Some((_, kind)) = named(&*id.try_read()?) {
                            return Ok(Some(*kind));
                        }
                    }
                    Err(error) => result = Err(error),
                }
            }
        }
        result
    }

    fn number(&self, path: &AmlName, name: &str) -> Result<Option<u64>, AmlError> {
        self.machine
            .evaluate_if_present(child(path, name)?, vec![])?
            .map(|value| value.try_read()?.as_integer())
            .transpose()
    }

    /// `_STA`. Without it a device is there and works.
    fn status(&self, path: &AmlName) -> Result<u64, AmlError> {
        Ok(self.number(path, "_STA")?.unwrap_or(0x1f))
    }

    fn battery(&self, path: &AmlName) -> Result<Option<Battery>, AmlError> {
        if self.status(path)? & IN_PLACE == 0 {
            return Ok(None);
        }
        let list = |name: &str, least: usize| -> Result<Option<Vec<_>>, AmlError> {
            match self
                .machine
                .evaluate_if_present(child(path, name)?, vec![])?
            {
                None => Ok(None),
                Some(value) => {
                    let object = value.try_read()?;
                    match &*object {
                        Object::Package(list) if list.len() >= least => Ok(Some(list.clone())),
                        _ => Err(AmlError::Malformed),
                    }
                }
            }
        };
        // The newer form has one more number at the front.
        let (about, first) = match list("_BIX", 20)? {
            Some(about) => (about, 1),
            None => (list("_BIF", 13)?.ok_or(AmlError::Malformed)?, 0),
        };
        let now = list("_BST", 4)?.ok_or(AmlError::Malformed)?;
        let number = |list: &[aml_interpreter::aml::object::WrappedObject], index: usize| {
            self.machine
                .do_deref_of(list[index].clone(), path)?
                .try_read()?
                .as_integer()
        };
        // All ones is "unknown", in tables of 32 bits and of 64 bits.
        let known = |value: u64| u32::try_from(value).ok().filter(|value| *value != u32::MAX);

        let state = number(&now, 0)?;
        Ok(Some(Battery {
            unit: match number(&about, first)? {
                0 => Unit::MilliWatt,
                1 => Unit::MilliAmpere,
                _ => return Err(AmlError::Malformed),
            },
            flow: match state & 3 {
                0 => Flow::Idle,
                1 => Flow::Discharging,
                2 => Flow::Charging,
                _ => return Err(AmlError::Malformed),
            },
            critical: state & 4 != 0,
            design: known(number(&about, first + 1)?),
            full: known(number(&about, first + 2)?),
            rate: known(number(&now, 1)?),
            remaining: known(number(&now, 2)?),
            millivolt: known(number(&now, 3)?),
        }))
    }
}

const PRESENT: u64 = 1;
const WORKING: u64 = 1 << 3;
/// Only for a battery: one is in its bay.
const IN_PLACE: u64 = 1 << 4;

/// No steps or time left: that holds for all the other devices too.
fn out_of_reach(error: &AmlError) -> bool {
    matches!(error, AmlError::TooMuch(Limit::Steps | Limit::Time))
}

fn child(path: &AmlName, name: &str) -> Result<AmlName, AmlError> {
    AmlName::from_str(name)?.resolve(path)
}

fn check(table: &[u8], signature: &[u8; 4]) -> Result<(), Error> {
    let length = table
        .get(4..8)
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes);
    let sum = table.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    if table.len() < HEADER
        || !table.starts_with(signature)
        || length != u32::try_from(table.len()).ok()
        || sum != 0
    {
        return Err(Error::Table);
    }
    Ok(())
}

/// The number that stands for a name such as PNP0C0A: three letters of five bits and four digits.
fn eisa(name: &str) -> Option<u64> {
    let (letters, digits) = name.split_at_checked(3)?;
    let digits = u16::from_str_radix(digits, 16)
        .ok()
        .filter(|_| digits.len() == 4)?;
    let letters = letters
        .bytes()
        .fold(0u16, |sum, letter| sum << 5 | u16::from(letter & 0x1f));
    Some(u64::from(
        u32::from(letters.swap_bytes()) | u32::from(digits.swap_bytes()) << 16,
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_as_the_compiler_writes_them() {
        // `EisaId ("PNP0C0A")`, as iasl compiles it.
        assert_eq!(super::eisa("PNP0C0A"), Some(0x0a0c_d041));
        assert_eq!(super::eisa("ACPI0003"), None);
    }
}
