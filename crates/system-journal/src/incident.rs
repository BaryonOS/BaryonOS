//! The lasting record of failures and recoveries: a bounded log in one volume
//! object. It names services, faults and outcomes, never user content.
use crate::{FaultClass, RestartOutcome, ServiceIdentity};

pub const CODE_BYTES: usize = 32;
pub const INCIDENT_BYTES: usize = 64;
pub const MAX_ENTRIES: usize = 40;
const HEADER: usize = 16;
/// First and last time, count, reserved, incident.
const ENTRY: usize = 24 + INCIDENT_BYTES;
const SUM: usize = HEADER + MAX_ENTRIES * ENTRY;
pub const LOG_BYTES: usize = SUM + 8;
const MAGIC: [u8; 8] = *b"BARYINCI";
const VERSION: u8 = 1;

const FAULTS: [FaultClass; 9] = [
    FaultClass::ProcessExit,
    FaultClass::PageFault,
    FaultClass::ProtectionFault,
    FaultClass::InvalidInstruction,
    FaultClass::StackGuard,
    FaultClass::Timeout,
    FaultClass::ResourceExhaustion,
    FaultClass::ServiceFailure,
    FaultClass::KernelPanic,
];
/// The stored number of a service is its place here: add new ones at the end.
const SERVICES: [ServiceIdentity; 12] = [
    ServiceIdentity::Supervisor,
    ServiceIdentity::BlockStorage,
    ServiceIdentity::ObjectStore,
    ServiceIdentity::Catalog,
    ServiceIdentity::Keyring,
    ServiceIdentity::Network,
    ServiceIdentity::Input,
    ServiceIdentity::Compositor,
    ServiceIdentity::Update,
    ServiceIdentity::Policy,
    ServiceIdentity::Settings,
    ServiceIdentity::Authentication,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Incident {
    pub fault: FaultClass,
    /// `None`: the whole session ended.
    pub service: Option<ServiceIdentity>,
    pub restart: RestartOutcome,
    /// Age of the session at the incident.
    pub seconds: u32,
    /// Names the running image; 0 without a signed store.
    pub image: u64,
    /// Fixed text of the kernel, zero padded.
    pub code: [u8; CODE_BYTES],
}

impl Incident {
    pub fn to_bytes(&self) -> [u8; INCIDENT_BYTES] {
        let (outcome, attempt) = match self.restart {
            RestartOutcome::NotAttempted => (0, 0),
            RestartOutcome::Restarted(attempt) => (1, attempt),
            RestartOutcome::SuppressedByPolicy => (2, 0),
            RestartOutcome::Failed => (3, 0),
        };
        let mut b = [0; INCIDENT_BYTES];
        b[0] = self.fault as u8;
        b[1] = self.service.map_or(0, |service| service as u8 + 1);
        b[2] = outcome;
        b[4..8].copy_from_slice(&attempt.to_le_bytes());
        b[8..12].copy_from_slice(&self.seconds.to_le_bytes());
        b[16..24].copy_from_slice(&self.image.to_le_bytes());
        b[24..56].copy_from_slice(&self.code);
        b
    }

    pub fn from_bytes(b: &[u8; INCIDENT_BYTES]) -> Option<Self> {
        let attempt = u32::from_le_bytes(b[4..8].try_into().ok()?);
        let incident = Self {
            fault: *FAULTS.get(usize::from(b[0]))?,
            service: match b[1] {
                0 => None,
                service => Some(*SERVICES.get(usize::from(service) - 1)?),
            },
            restart: match b[2] {
                0 => RestartOutcome::NotAttempted,
                1 => RestartOutcome::Restarted(attempt),
                2 => RestartOutcome::SuppressedByPolicy,
                3 => RestartOutcome::Failed,
                _ => return None,
            },
            seconds: u32::from_le_bytes(b[8..12].try_into().ok()?),
            image: u64::from_le_bytes(b[16..24].try_into().ok()?),
            code: b[24..56].try_into().ok()?,
        };
        (incident.to_bytes() == *b).then_some(incident)
    }

    /// The same failure of the same image, whatever the outcome or the age.
    fn repeats(&self, other: &Self) -> bool {
        (self.fault, self.service, self.image, self.code)
            == (other.fault, other.service, other.image, other.code)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// UTC seconds; 0 when the clock could not be read.
    pub first: u64,
    pub last: u64,
    pub count: u32,
    /// The latest occurrence.
    pub incident: Incident,
}

impl Entry {
    fn to_bytes(self) -> [u8; ENTRY] {
        let mut b = [0; ENTRY];
        b[..8].copy_from_slice(&self.first.to_le_bytes());
        b[8..16].copy_from_slice(&self.last.to_le_bytes());
        b[16..20].copy_from_slice(&self.count.to_le_bytes());
        b[24..].copy_from_slice(&self.incident.to_bytes());
        b
    }

    fn from_bytes(b: &[u8]) -> Option<Self> {
        let entry = Self {
            first: u64::from_le_bytes(b.get(..8)?.try_into().ok()?),
            last: u64::from_le_bytes(b.get(8..16)?.try_into().ok()?),
            count: u32::from_le_bytes(b.get(16..20)?.try_into().ok()?),
            incident: Incident::from_bytes(b.get(24..)?.try_into().ok()?)?,
        };
        (entry.count != 0 && entry.to_bytes() == *b).then_some(entry)
    }
}

/// The stored form, latest entry last. The checksum finds accidental damage
/// only: whoever can write the volume can also write the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncidentLog([u8; LOG_BYTES]);

impl Default for IncidentLog {
    fn default() -> Self {
        let mut b = [0; LOG_BYTES];
        b[..8].copy_from_slice(&MAGIC);
        b[8] = VERSION;
        let mut log = Self(b);
        log.seal();
        log
    }
}

impl IncidentLog {
    /// The start of a log that a later version of the system wrote.
    pub fn is_newer(bytes: &[u8]) -> bool {
        bytes.starts_with(&MAGIC) && bytes.get(8).is_some_and(|version| *version > VERSION)
    }

    /// `None` for anything but a complete, undamaged log.
    pub fn from_bytes(bytes: &[u8; LOG_BYTES]) -> Option<Self> {
        let log = Self(*bytes);
        let used = HEADER + log.len() * ENTRY;
        (bytes[..8] == MAGIC
            && bytes[8] == VERSION
            && log.len() <= MAX_ENTRIES
            && bytes[10..HEADER].iter().all(|b| *b == 0)
            && log.entries().count() == log.len()
            && bytes[used..SUM].iter().all(|b| *b == 0)
            && bytes[SUM..] == log.sum())
        .then_some(log)
    }

    pub fn as_bytes(&self) -> &[u8; LOG_BYTES] {
        &self.0
    }

    pub fn len(&self) -> usize {
        usize::from(self.0[9])
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.0[HEADER..SUM]
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .take(self.len())
            .map_while(|entry| Entry::from_bytes(entry))
    }

    /// A repeated incident keeps its first time and moves to the end. A full
    /// log drops the entry whose latest occurrence is the oldest.
    pub fn add(&mut self, incident: Incident, now: u64) {
        let known = self
            .entries()
            .enumerate()
            .find(|(_, entry)| entry.incident.repeats(&incident));
        let entry = known.map_or(
            Entry {
                first: now,
                last: now,
                count: 1,
                incident,
            },
            |(_, entry)| Entry {
                last: now,
                count: entry.count.saturating_add(1),
                incident,
                ..entry
            },
        );
        let removed = known
            .map(|(at, _)| at)
            .or((self.len() == MAX_ENTRIES).then_some(0));
        if let Some(at) = removed {
            let end = HEADER + self.len() * ENTRY;
            self.0
                .copy_within(HEADER + (at + 1) * ENTRY..end, HEADER + at * ENTRY);
            self.0[9] -= 1;
        }
        let at = HEADER + self.len() * ENTRY;
        self.0[at..at + ENTRY].copy_from_slice(&entry.to_bytes());
        self.0[9] += 1;
        self.seal();
    }

    fn seal(&mut self) {
        let sum = self.sum();
        self.0[SUM..].copy_from_slice(&sum);
    }

    /// FNV-1a over everything before it.
    fn sum(&self) -> [u8; 8] {
        self.0[..SUM]
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
                (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
            })
            .to_le_bytes()
    }
}
