//! Scoped, redacted read API on the system journal: the data source for the
//! FR-A10 diagnostics surface.
//!
//! Invariants:
//! 1. Only a `ReaderPermit` minted by this journal's `JournalAdmin` reads; a
//!    permit of another journal is refused with `WrongJournal`.
//! 2. A query names its subsystems explicitly. If any of them lies outside the
//!    permit scope, the whole query is refused with `OutOfScope`; it is never
//!    filtered down to a silent or empty page.
//! 3. A `JournalView` carries no privileged detail (process identity,
//!    executable digest, fault context, correlation identifier) unless the
//!    query asks for it and the permit came from `privileged_reader`; asking
//!    without that grant is refused with `PrivilegedDenied`.
//! 4. An export encodes only the redacted view, whatever the permit holds; a
//!    privileged export request is refused with `PrivilegedDenied`.
//! 5. Every caller-supplied length (subsystem list, page limit, output slice,
//!    export buffer, cursor) is checked before any write; nothing is written
//!    past or into a buffer that is too small.
//! 6. A page lists records in strictly ascending sequence order. A cursor
//!    continues after the last returned sequence, and a page reports when
//!    records after the cursor were already overwritten.

use crate::{
    CorrelationId, CrashRecord, EventCode, FaultClass, Journal, JournalError, JournalRecord,
    MetadataValue, Producer, ReaderPermit, RestartOutcome, ServiceIdentity, Severity, Subsystem,
    MAX_METADATA_FIELDS,
};

/// Upper bound on records per page and per export, independent of the caller's buffer.
pub const MAX_PAGE_RECORDS: usize = 32;
pub const EXPORT_MAGIC: [u8; 4] = *b"BJX1";
pub const EXPORT_HEADER_BYTES: usize = 8;
pub const EXPORT_RECORD_BYTES: usize = 75;
const SUBSYSTEM_COUNT: usize = 8;
const NO_SERVICE: u8 = 0xff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalQuery<'a> {
    pub subsystems: &'a [Subsystem],
    pub minimum_severity: Severity,
    /// Exclusive cursor: 0 starts at the oldest retained record.
    pub after_sequence: u64,
    pub limit: usize,
    pub include_privileged: bool,
}

/// Crash facts that are safe to show without privilege.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrashSummary {
    pub service: Option<ServiceIdentity>,
    pub fault: FaultClass,
    pub restart: RestartOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivilegedDetail {
    pub crash: Option<CrashRecord>,
    pub correlation_id: Option<CorrelationId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalView {
    pub sequence: u64,
    pub monotonic_ticks: u64,
    pub wall_ticks: Option<u64>,
    pub severity: Severity,
    pub subsystem: Subsystem,
    pub producer: Producer,
    pub event: EventCode,
    pub crash: Option<CrashSummary>,
    pub privileged: Option<PrivilegedDetail>,
    metadata: [Option<MetadataValue>; MAX_METADATA_FIELDS],
    metadata_len: u8,
}

impl JournalView {
    fn new(record: &JournalRecord, privileged: bool) -> Self {
        Self {
            sequence: record.sequence,
            monotonic_ticks: record.monotonic_ticks,
            wall_ticks: record.wall_ticks,
            severity: record.severity,
            subsystem: record.subsystem,
            producer: record.producer,
            event: record.event,
            crash: record.crash.map(|crash| CrashSummary {
                service: crash.service(),
                fault: crash.fault(),
                restart: crash.restart(),
            }),
            privileged: privileged.then_some(PrivilegedDetail {
                crash: record.crash,
                correlation_id: record.correlation_id,
            }),
            metadata: record.metadata,
            metadata_len: record.metadata_len,
        }
    }

    pub fn metadata(&self) -> impl Iterator<Item = MetadataValue> + '_ {
        self.metadata[..usize::from(self.metadata_len)]
            .iter()
            .filter_map(|field| *field)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub returned: usize,
    /// Cursor for the next page; `None` when no further matching record exists.
    pub next_after: Option<u64>,
    /// Records after the cursor were overwritten before this read.
    pub records_lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSummary {
    pub page: Page,
    pub bytes_written: usize,
}

impl<const CAPACITY: usize> Journal<CAPACITY> {
    /// Reads one page of the caller's scope into `out[..page.returned]`.
    pub fn query(
        &self,
        permit: &ReaderPermit,
        query: &JournalQuery<'_>,
        out: &mut [Option<JournalView>],
    ) -> Result<Page, JournalError> {
        let mask = self.check_query(permit, query)?;
        if out.len() < query.limit {
            return Err(JournalError::BufferTooSmall);
        }
        let mut page = Page {
            records_lost: self.records_lost(query.after_sequence),
            ..Page::default()
        };
        let mut last = None;
        for record in self.matching(mask, query) {
            if page.returned == query.limit {
                page.next_after = last;
                break;
            }
            out[page.returned] = Some(JournalView::new(record, query.include_privileged));
            page.returned += 1;
            last = Some(record.sequence);
        }
        Ok(page)
    }

    /// Encodes one redacted page as `EXPORT_MAGIC`, count, flags and fixed-size records.
    pub fn export(
        &self,
        permit: &ReaderPermit,
        query: &JournalQuery<'_>,
        out: &mut [u8],
    ) -> Result<ExportSummary, JournalError> {
        if query.include_privileged {
            return Err(JournalError::PrivilegedDenied);
        }
        self.check_query(permit, query)?;
        let needed = query
            .limit
            .checked_mul(EXPORT_RECORD_BYTES)
            .and_then(|bytes| bytes.checked_add(EXPORT_HEADER_BYTES))
            .ok_or(JournalError::BufferTooSmall)?;
        if out.len() < needed {
            return Err(JournalError::BufferTooSmall);
        }
        let mut views = [None; MAX_PAGE_RECORDS];
        let page = self.query(permit, query, &mut views[..query.limit])?;
        out[..4].copy_from_slice(&EXPORT_MAGIC);
        out[4..6].copy_from_slice(&(page.returned as u16).to_le_bytes());
        out[6] = u8::from(page.records_lost) | u8::from(page.next_after.is_some()) << 1;
        out[7] = 0;
        for (index, view) in views[..page.returned].iter().flatten().enumerate() {
            let start = EXPORT_HEADER_BYTES + index * EXPORT_RECORD_BYTES;
            encode(view, &mut out[start..start + EXPORT_RECORD_BYTES]);
        }
        Ok(ExportSummary {
            page,
            bytes_written: EXPORT_HEADER_BYTES + page.returned * EXPORT_RECORD_BYTES,
        })
    }

    fn check_query(
        &self,
        permit: &ReaderPermit,
        query: &JournalQuery<'_>,
    ) -> Result<u8, JournalError> {
        if permit.journal_id != self.journal_id {
            return Err(JournalError::WrongJournal);
        }
        if query.subsystems.is_empty() || query.subsystems.len() > SUBSYSTEM_COUNT {
            return Err(JournalError::InvalidQuery);
        }
        let mask = crate::subsystem_mask(query.subsystems);
        if mask & !permit.allowed_subsystems != 0 {
            return Err(JournalError::OutOfScope);
        }
        if query.include_privileged && !permit.privileged {
            return Err(JournalError::PrivilegedDenied);
        }
        if query.limit == 0 || query.limit > MAX_PAGE_RECORDS {
            return Err(JournalError::InvalidPageSize);
        }
        let highest_issued = self.next_sequence.map_or(u64::MAX, |next| next - 1);
        if query.after_sequence > highest_issued {
            return Err(JournalError::RecordOutOfRange);
        }
        Ok(mask)
    }

    fn matching<'s>(
        &'s self,
        mask: u8,
        query: &JournalQuery<'_>,
    ) -> impl Iterator<Item = &'s JournalRecord> + 's {
        let (minimum, after) = (query.minimum_severity, query.after_sequence);
        (0..self.len)
            .filter_map(move |offset| self.records[(self.oldest + offset) % CAPACITY].as_ref())
            .filter(move |record| {
                mask & 1 << (record.subsystem as u8) != 0
                    && record.severity >= minimum
                    && record.sequence > after
            })
    }

    fn records_lost(&self, after_sequence: u64) -> bool {
        // Stored sequences are contiguous, so a gap before the oldest one means overwrites.
        self.len > 0
            && self.records[self.oldest]
                .is_some_and(|oldest| oldest.sequence > after_sequence.saturating_add(1))
    }
}

fn encode(view: &JournalView, out: &mut [u8]) {
    out.fill(0);
    out[0..8].copy_from_slice(&view.sequence.to_le_bytes());
    out[8..16].copy_from_slice(&view.monotonic_ticks.to_le_bytes());
    out[16] = u8::from(view.wall_ticks.is_some());
    out[17..25].copy_from_slice(&view.wall_ticks.unwrap_or(0).to_le_bytes());
    out[25] = view.severity as u8;
    out[26] = view.subsystem as u8;
    out[27] = view.producer as u8;
    out[28..30].copy_from_slice(&(view.event as u16).to_le_bytes());
    if let Some(crash) = view.crash {
        let (tag, generation) = match crash.restart {
            RestartOutcome::NotAttempted => (0, 0),
            RestartOutcome::Restarted(generation) => (1, generation),
            RestartOutcome::SuppressedByPolicy => (2, 0),
            RestartOutcome::Failed => (3, 0),
        };
        out[30] = 1;
        out[31] = crash.fault as u8;
        out[32] = crash.service.map_or(NO_SERVICE, |service| service as u8);
        out[33] = tag;
        out[34..38].copy_from_slice(&generation.to_le_bytes());
    }
    out[38] = view.metadata_len;
    for (index, value) in view.metadata().enumerate() {
        let start = 39 + index * 9;
        let (tag, payload) = match value {
            MetadataValue::Count(count) => (0, u64::from(count)),
            MetadataValue::DurationTicks(ticks) => (1, ticks),
            MetadataValue::ExitClass(class) => (2, class as u64),
            MetadataValue::RestartAttempt(attempt) => (3, u64::from(attempt)),
            MetadataValue::ResourceKind(kind) => (4, kind as u64),
            MetadataValue::DenialClass(class) => (5, class as u64),
            MetadataValue::FailureClass(class) => (6, class as u64),
        };
        out[start] = tag;
        out[start + 1..start + 9].copy_from_slice(&payload.to_le_bytes());
    }
}
