use system_journal::{
    FaultClass, Incident, IncidentLog, RestartOutcome, ServiceIdentity, LOG_BYTES, MAX_ENTRIES,
};

fn incident(name: u8, seconds: u32) -> Incident {
    let mut code = [0; 32];
    code[0] = name;
    Incident {
        fault: FaultClass::InvalidInstruction,
        service: Some(ServiceIdentity::Network),
        restart: RestartOutcome::Restarted(seconds),
        seconds,
        image: 7,
        code,
    }
}

#[test]
fn every_fault_service_and_outcome_survives_its_bytes() {
    use {FaultClass::*, RestartOutcome::*, ServiceIdentity::*};
    for fault in [
        ProcessExit,
        PageFault,
        ProtectionFault,
        InvalidInstruction,
        StackGuard,
        Timeout,
        ResourceExhaustion,
        ServiceFailure,
        KernelPanic,
    ] {
        for service in [
            None,
            Some(Supervisor),
            Some(BlockStorage),
            Some(ObjectStore),
            Some(Catalog),
            Some(Keyring),
            Some(Network),
            Some(Input),
            Some(Compositor),
            Some(Update),
            Some(Policy),
            Some(Settings),
            Some(Authentication),
        ] {
            for restart in [NotAttempted, Restarted(3), SuppressedByPolicy, Failed] {
                let incident = Incident {
                    fault,
                    service,
                    restart,
                    ..incident(b'X', 5)
                };
                assert_eq!(Incident::from_bytes(&incident.to_bytes()), Some(incident));
            }
        }
    }
    let valid = incident(b'X', 5).to_bytes();
    for (at, value) in [(0, 9), (1, 13), (2, 4), (3, 1), (12, 1), (56, 1), (63, 1)] {
        let mut bytes = valid;
        bytes[at] = value;
        assert_eq!(Incident::from_bytes(&bytes), None, "byte {at}");
    }
}

#[test]
fn a_repeated_incident_is_one_entry_with_its_first_and_last_time() {
    let mut log = IncidentLog::default();
    assert!(log.is_empty());
    log.add(incident(b'A', 1), 100);
    log.add(incident(b'B', 2), 200);
    log.add(incident(b'A', 3), 300);
    let entries: Vec<_> = log.entries().collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].incident, incident(b'B', 2));
    let last = entries[1];
    assert_eq!((last.first, last.last, last.count), (100, 300, 2));
    assert_eq!(last.incident, incident(b'A', 3), "the latest occurrence");
    // Another image is another incident.
    log.add(
        Incident {
            image: 8,
            ..incident(b'A', 1)
        },
        400,
    );
    assert_eq!(log.len(), 3);
}

#[test]
fn a_full_log_drops_what_happened_longest_ago() {
    let mut log = IncidentLog::default();
    for n in 0..MAX_ENTRIES as u8 {
        log.add(incident(n, 0), n.into());
    }
    log.add(incident(0, 0), 1000);
    log.add(incident(200, 0), 1001);
    assert_eq!(log.len(), MAX_ENTRIES);
    let names: Vec<_> = log.entries().map(|entry| entry.incident.code[0]).collect();
    assert_eq!(names[0], 2, "1 is the oldest after 0 came back");
    assert_eq!(names[MAX_ENTRIES - 2..], [0, 200]);
    let again = IncidentLog::from_bytes(log.as_bytes()).unwrap();
    assert_eq!(again, log);
}

#[test]
fn damage_in_any_byte_is_found() {
    let mut log = IncidentLog::default();
    log.add(incident(b'A', 1), 100);
    for at in 0..LOG_BYTES {
        let mut bytes = *log.as_bytes();
        bytes[at] ^= 1;
        assert_eq!(IncidentLog::from_bytes(&bytes), None, "byte {at}");
    }
    assert_eq!(IncidentLog::from_bytes(&[0; LOG_BYTES]), None);
}
