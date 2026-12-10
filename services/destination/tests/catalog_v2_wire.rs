//! N-V20 field rows for DELETE and RECORD-VERIFY (S09-CATALOG-V2 5.4, 6).
use destination_core::{
    wire::{self, control_v2_fields, Header, DELETE, RECORD_VERIFY},
    ID,
};

fn delete(origin: u32) -> Header {
    let mut h = Header::new(DELETE, 1, 1, 3);
    h.count = origin;
    h.length = ID as u32;
    h
}

fn record_verify() -> Header {
    Header::new(RECORD_VERIFY, 1, 1, 3)
}

#[test]
fn delete_origins() {
    for origin in [wire::ORIGIN_USER, wire::ORIGIN_POLICY, wire::ORIGIN_ADMIN] {
        assert!(control_v2_fields(&delete(origin)), "origin {origin}");
    }
    for origin in [0, 4, u32::MAX] {
        assert!(!control_v2_fields(&delete(origin)), "origin {origin}");
    }
}

#[test]
fn delete_field_rules() {
    let cases: [fn(&mut Header); 6] = [
        |h| h.entry = 0,
        |h| h.offset = 1,
        |h| h.name_length = 1,
        |h| h.aux = 1,
        |h| h.length = 0,
        |h| h.length = ID as u32 + 1,
    ];
    for (index, case) in cases.iter().enumerate() {
        let mut h = delete(wire::ORIGIN_USER);
        case(&mut h);
        assert!(!control_v2_fields(&h), "case {index}");
    }
}

#[test]
fn record_verify_field_rules() {
    assert!(control_v2_fields(&record_verify()));
    let cases: [fn(&mut Header); 6] = [
        |h| h.entry = 0,
        |h| h.offset = 1,
        |h| h.name_length = 1,
        |h| h.aux = 1,
        |h| h.length = ID as u32,
        |h| h.count = 1,
    ];
    for (index, case) in cases.iter().enumerate() {
        let mut h = record_verify();
        case(&mut h);
        assert!(!control_v2_fields(&h), "case {index}");
    }
}

#[test]
fn other_operations_and_v1_validate() {
    // META (13) and v1 operations are not covered by this rule.
    for operation in [wire::SEAL, 13, wire::FORMAT] {
        let mut h = delete(wire::ORIGIN_USER);
        h.operation = operation;
        assert!(!control_v2_fields(&h), "operation {operation}");
    }
    // Unwired: v1 check 2 still answers `NoSys` for the v2 operations.
    let body = wire::encode(&delete(wire::ORIGIN_USER), &[7; ID]);
    assert_eq!(wire::validate(&body), Err(destination_core::Status::NoSys));
}
