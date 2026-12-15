use system_journal::{
    BuildIdentity, CrashRecord, DenialClass, EventCode, ExitClass, FaultClass, FaultContext,
    Journal, JournalAdmin, JournalError, JournalId, JournalQuery, JournalView, MetadataField,
    MetadataValue, Producer, RateLimit, Reader, RecordInput, RestartOutcome, ServiceIdentity,
    Severity, Subsystem, EXPORT_HEADER_BYTES, EXPORT_MAGIC, EXPORT_RECORD_BYTES, MAX_PAGE_RECORDS,
};

const DIGEST: [u8; 32] = [0xab; 32];
const PROCESS: u64 = 0x1122_3344_5566_7788;

fn new_journal<const N: usize>(id: u16) -> (Journal<N>, JournalAdmin) {
    Journal::new(
        JournalId::new(id).unwrap(),
        RateLimit {
            window_ticks: 10,
            max_low_severity_events: 2,
        },
    )
    .unwrap()
}

fn query(subsystems: &[Subsystem], after_sequence: u64, limit: usize) -> JournalQuery<'_> {
    JournalQuery {
        subsystems,
        minimum_severity: Severity::Debug,
        after_sequence,
        limit,
        include_privileged: false,
    }
}

fn process_exit<const N: usize>(journal: &mut Journal<N>, admin: &JournalAdmin, now: u64) -> u64 {
    journal
        .record(
            &admin.producer(Producer::Kernel),
            RecordInput {
                monotonic_ticks: now,
                wall_ticks: Some(now * 10),
                severity: Severity::Warning,
                subsystem: Subsystem::Process,
                event: EventCode::ProcessExited,
                correlation_id: None,
                metadata: &[MetadataField::exit_class(ExitClass::Killed)],
            },
        )
        .unwrap()
}

fn capability_denied<const N: usize>(
    journal: &mut Journal<N>,
    admin: &JournalAdmin,
    now: u64,
    severity: Severity,
) -> u64 {
    journal
        .record(
            &admin.producer(Producer::CapabilityEngine),
            RecordInput {
                monotonic_ticks: now,
                wall_ticks: None,
                severity,
                subsystem: Subsystem::Capability,
                event: EventCode::CapabilityDenied,
                correlation_id: None,
                metadata: &[MetadataField::denial_class(DenialClass::Revoked)],
            },
        )
        .unwrap()
}

fn crash<const N: usize>(journal: &mut Journal<N>, admin: &JournalAdmin, now: u64) -> u64 {
    let correlation = journal.new_correlation().unwrap();
    let record = CrashRecord::new(
        PROCESS,
        Some(ServiceIdentity::Network),
        BuildIdentity::new(DIGEST),
        FaultClass::PageFault,
        FaultContext::ExceptionVector(14),
        RestartOutcome::Restarted(2),
    )
    .unwrap();
    journal
        .record_crash(
            &admin.producer(Producer::Kernel),
            RecordInput {
                monotonic_ticks: now,
                wall_ticks: None,
                severity: Severity::Error,
                subsystem: Subsystem::Process,
                event: EventCode::ProcessFaulted,
                correlation_id: Some(correlation),
                metadata: &[MetadataField::exit_class(ExitClass::Faulted)],
            },
            record,
        )
        .unwrap()
}

#[test]
fn out_of_scope_subsystem_is_refused_not_filtered() {
    let (mut journal, admin) = new_journal::<8>(1);
    process_exit(&mut journal, &admin, 1);
    let reader = admin
        .reader(Reader::DiagnosticsApp, &[Subsystem::Process])
        .unwrap();
    let mut out = [None; 4];

    // Security holds no records, yet the request is still refused rather than answered empty.
    for subsystems in [
        &[Subsystem::Security][..],
        &[Subsystem::Process, Subsystem::Security][..],
        &[Subsystem::Kernel][..],
    ] {
        assert_eq!(
            journal.query(&reader, &query(subsystems, 0, 4), &mut out),
            Err(JournalError::OutOfScope)
        );
        assert_eq!(
            journal.export(&reader, &query(subsystems, 0, 4), &mut [0; 512]),
            Err(JournalError::OutOfScope)
        );
    }
    assert_eq!(out, [None; 4]);
    assert_eq!(
        journal
            .query(&reader, &query(&[Subsystem::Process], 0, 4), &mut out)
            .unwrap()
            .returned,
        1
    );
}

#[test]
fn forged_or_empty_scope_is_refused() {
    let (mut journal, admin) = new_journal::<8>(1);
    let (_other, other_admin) = new_journal::<8>(2);
    process_exit(&mut journal, &admin, 1);
    let mut out = [None; 4];

    assert_eq!(
        admin.reader(Reader::DiagnosticsApp, &[]).err(),
        Some(JournalError::Unauthorized)
    );
    assert_eq!(
        admin
            .privileged_reader(Reader::SystemAdministrator, &[])
            .err(),
        Some(JournalError::Unauthorized)
    );

    let foreign = other_admin
        .privileged_reader(Reader::SystemAdministrator, &[Subsystem::Process])
        .unwrap();
    assert_eq!(
        journal.query(&foreign, &query(&[Subsystem::Process], 0, 4), &mut out),
        Err(JournalError::WrongJournal)
    );
    assert_eq!(
        journal.export(&foreign, &query(&[Subsystem::Process], 0, 4), &mut [0; 512]),
        Err(JournalError::WrongJournal)
    );

    let reader = admin
        .reader(Reader::DiagnosticsApp, &[Subsystem::Process])
        .unwrap();
    let nine = [Subsystem::Process; 9];
    for subsystems in [&[][..], &nine[..]] {
        assert_eq!(
            journal.query(&reader, &query(subsystems, 0, 4), &mut out),
            Err(JournalError::InvalidQuery)
        );
    }
    assert_eq!(out, [None; 4]);
}

#[test]
fn privileged_fields_are_redacted_by_default() {
    let (mut journal, admin) = new_journal::<8>(1);
    let sequence = crash(&mut journal, &admin, 1);
    let reader = admin
        .reader(Reader::SystemAdministrator, &[Subsystem::Process])
        .unwrap();
    let mut out = [None; 1];

    journal
        .query(&reader, &query(&[Subsystem::Process], 0, 1), &mut out)
        .unwrap();
    let view = out[0].unwrap();
    assert_eq!(view.sequence, sequence);
    assert_eq!(view.privileged, None);
    let summary = view.crash.unwrap();
    assert_eq!(summary.service, Some(ServiceIdentity::Network));
    assert_eq!(summary.fault, FaultClass::PageFault);
    assert_eq!(summary.restart, RestartOutcome::Restarted(2));
    assert_eq!(
        view.metadata().collect::<Vec<_>>(),
        [MetadataValue::ExitClass(ExitClass::Faulted)]
    );

    // A normal permit asking for privileged detail is refused, not quietly redacted.
    let privileged_query = JournalQuery {
        include_privileged: true,
        ..query(&[Subsystem::Process], 0, 1)
    };
    assert_eq!(
        journal.query(&reader, &privileged_query, &mut out),
        Err(JournalError::PrivilegedDenied)
    );
    assert_eq!(
        admin
            .privileged_reader(Reader::DiagnosticsApp, &[Subsystem::Process])
            .err(),
        Some(JournalError::Unauthorized)
    );

    let administrator = admin
        .privileged_reader(Reader::SystemAdministrator, &[Subsystem::Process])
        .unwrap();
    journal
        .query(
            &administrator,
            &query(&[Subsystem::Process], 0, 1),
            &mut out,
        )
        .unwrap();
    assert_eq!(
        out[0].unwrap().privileged,
        None,
        "redacted unless requested"
    );
    journal
        .query(&administrator, &privileged_query, &mut out)
        .unwrap();
    let detail = out[0].unwrap().privileged.unwrap();
    let crash = detail.crash.unwrap();
    assert_eq!(crash.process().get(), PROCESS);
    assert_eq!(crash.executable().digest(), &DIGEST);
    assert_eq!(crash.context(), FaultContext::ExceptionVector(14));
    assert!(detail.correlation_id.is_some());
}

#[test]
fn export_holds_only_the_redacted_view() {
    let (mut journal, admin) = new_journal::<8>(1);
    let first = process_exit(&mut journal, &admin, 1);
    let second = crash(&mut journal, &admin, 2);
    let administrator = admin
        .privileged_reader(Reader::SystemAdministrator, &[Subsystem::Process])
        .unwrap();
    let mut out = [0u8; EXPORT_HEADER_BYTES + 2 * EXPORT_RECORD_BYTES];

    let privileged_query = JournalQuery {
        include_privileged: true,
        ..query(&[Subsystem::Process], 0, 2)
    };
    assert_eq!(
        journal.export(&administrator, &privileged_query, &mut out),
        Err(JournalError::PrivilegedDenied)
    );

    let summary = journal
        .export(
            &administrator,
            &query(&[Subsystem::Process], 0, 2),
            &mut out,
        )
        .unwrap();
    assert_eq!(summary.page.returned, 2);
    assert_eq!(summary.bytes_written, out.len());
    assert_eq!(out[..4], EXPORT_MAGIC);
    assert_eq!(u16::from_le_bytes([out[4], out[5]]), 2);
    assert_eq!(out[6], 0, "no loss, no further page");
    let record = |index: usize| {
        let start = EXPORT_HEADER_BYTES + index * EXPORT_RECORD_BYTES;
        &out[start..start + EXPORT_RECORD_BYTES]
    };
    assert_eq!(record(0)[..8], first.to_le_bytes());
    assert_eq!(record(1)[..8], second.to_le_bytes());
    assert_eq!(record(1)[30], 1, "crash summary present");
    assert_eq!(record(1)[31], FaultClass::PageFault as u8);
    assert_eq!(record(1)[32], ServiceIdentity::Network as u8);

    // Neither the executable digest nor the process identity reaches the export bytes.
    assert!(!out.windows(4).any(|window| window == [0xab; 4]));
    assert!(!out.windows(8).any(|window| window == PROCESS.to_le_bytes()));
    assert!(!out.windows(8).any(|window| window == PROCESS.to_be_bytes()));
}

#[test]
fn untrusted_lengths_and_cursors_are_bounded() {
    let (mut journal, admin) = new_journal::<8>(1);
    let last = process_exit(&mut journal, &admin, 1);
    let reader = admin
        .reader(Reader::DiagnosticsApp, &[Subsystem::Process])
        .unwrap();
    let scope = [Subsystem::Process];
    let mut out = [None; MAX_PAGE_RECORDS + 1];

    for limit in [0, MAX_PAGE_RECORDS + 1, usize::MAX] {
        assert_eq!(
            journal.query(&reader, &query(&scope, 0, limit), &mut out),
            Err(JournalError::InvalidPageSize)
        );
        assert_eq!(
            journal.export(&reader, &query(&scope, 0, limit), &mut [0; 4096]),
            Err(JournalError::InvalidPageSize)
        );
    }
    assert_eq!(
        journal.query(&reader, &query(&scope, 0, 4), &mut out[..3]),
        Err(JournalError::BufferTooSmall)
    );

    let mut short = [0x5au8; EXPORT_HEADER_BYTES + 2 * EXPORT_RECORD_BYTES - 1];
    assert_eq!(
        journal.export(&reader, &query(&scope, 0, 2), &mut short),
        Err(JournalError::BufferTooSmall)
    );
    assert!(short.iter().all(|byte| *byte == 0x5a), "nothing written");

    for cursor in [last + 1, u64::MAX] {
        assert_eq!(
            journal.query(&reader, &query(&scope, cursor, 4), &mut out),
            Err(JournalError::RecordOutOfRange)
        );
    }
    let page = journal
        .query(&reader, &query(&scope, last, 4), &mut out)
        .unwrap();
    assert_eq!((page.returned, page.next_after), (0, None));
    assert!(out.iter().all(Option::is_none), "nothing written");
}

#[test]
fn pages_are_ordered_and_report_overwritten_records() {
    let (mut journal, admin) = new_journal::<6>(1);
    let mut expected = Vec::new();
    for now in 1..=10 {
        let sequence = if now % 3 == 0 {
            capability_denied(&mut journal, &admin, now, Severity::Warning)
        } else {
            process_exit(&mut journal, &admin, now)
        };
        expected.push((sequence, now % 3 == 0));
    }
    // Capacity 6 keeps sequences 5..=10; 1..=4 were overwritten.
    let retained: Vec<u64> = expected
        .iter()
        .filter(|(sequence, _)| *sequence >= 5)
        .map(|(sequence, _)| *sequence)
        .collect();
    let reader = admin
        .reader(
            Reader::DiagnosticsApp,
            &[Subsystem::Process, Subsystem::Capability],
        )
        .unwrap();
    let scope = [Subsystem::Capability, Subsystem::Process];

    let mut seen = Vec::new();
    let mut cursor = 0;
    let mut first = true;
    loop {
        let mut out: [Option<JournalView>; 4] = [None; 4];
        let page = journal
            .query(&reader, &query(&scope, cursor, 4), &mut out)
            .unwrap();
        assert_eq!(page.records_lost, first);
        first = false;
        seen.extend(
            out[..page.returned]
                .iter()
                .map(|view| view.unwrap().sequence),
        );
        match page.next_after {
            Some(next) => cursor = next,
            None => break,
        }
    }
    assert_eq!(seen, retained);
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));

    // A capability-only query keeps order and skips other subsystems without refusing.
    let mut out = [None; 8];
    let page = journal
        .query(&reader, &query(&[Subsystem::Capability], 0, 8), &mut out)
        .unwrap();
    let capability: Vec<u64> = out[..page.returned]
        .iter()
        .map(|view| view.unwrap().sequence)
        .collect();
    assert_eq!(capability, [6, 9]);

    // Severity filtering applies after the scope check.
    capability_denied(&mut journal, &admin, 11, Severity::Critical);
    let critical = JournalQuery {
        minimum_severity: Severity::Critical,
        ..query(&scope, 0, 8)
    };
    let page = journal.query(&reader, &critical, &mut out).unwrap();
    assert_eq!(page.returned, 1);
    assert_eq!(out[0].unwrap().sequence, 11);
}
