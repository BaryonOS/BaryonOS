//! Check 1a and the facility-lost latch (2.2, 4.3): the N28 check-1a rows,
//! B's n1 on #794 (the first request after loss) and the host part of N45.
//! HOST MODEL only: whether the kernel reports loss from the facility's exit
//! onward with no window is *[unproven]* and needs N45 natively. The
//! volume-side bindings of the lanes are not modelled (rollout stage R4).
mod common;

use common::*;
use destination_core::{
    service::{Meta, Outcome, State},
    wire::{self, Header},
    Status,
};

const REVOKED: i32 = -10;
const CLOSED: i32 = -9;

/// E1 sealed; lane 1 bound for export with an entry half written; lane 2
/// bound for verify of E1; lane 3 unbound. Returns the harness, E1, the
/// writing entry and the archive bytes.
fn scenario() -> (H, u64, u64, Vec<u8>) {
    let mut h = H::formatted();
    let e1 = h.export(1, &archive(1, 1, 300, 1));
    assert_eq!(h.bind(1, wire::BIND_EXPORT, 0), Status::Ok);
    let bytes = archive(2, 1, 600, 2);
    let created = h.create(1, b"backup");
    let entry = wire::header(&created.reply.unwrap()).entry;
    let half = bytes.len() / 2;
    for (index, chunk) in bytes[..half].chunks(wire::DATA).enumerate() {
        let offset = (index * wire::DATA) as u64;
        assert_eq!(h.append(1, entry, offset, chunk).status, Status::Ok);
    }
    assert_eq!(h.bind(2, wire::BIND_VERIFY, e1), Status::Ok);
    assert!(h.svc.writing());
    (h, e1, entry, bytes)
}

fn send(h: &mut H, lane: usize, sender: u64, header: Header, data: &[u8], caps: u32) -> Outcome {
    let mut header = header;
    header.length = data.len() as u32;
    send_body(h, lane, sender, wire::encode(&header, data), caps)
}

fn send_body(h: &mut H, lane: usize, sender: u64, body: [u8; wire::SIZE], caps: u32) -> Outcome {
    h.send(
        Meta {
            lane,
            sender_pid: sender,
            cap_count: caps,
        },
        &body,
    )
}

/// Next well-formed header for `lane`: next request ID, current epoch.
fn next(h: &mut H, lane: usize, operation: u16) -> Header {
    h.next_id[lane] += 1;
    let mut header = req(operation);
    header.request_id = h.next_id[lane];
    header.epoch = h.generation[lane];
    header
}

/// The loss step has run: latch set, every operation lane unbound, the
/// writing entry discarded, nothing written.
fn lost(h: &H, mutations: usize, context: &str) {
    assert!(h.svc.facility_lost(), "{context}: latch set");
    for lane in 1..wire::LANES {
        assert_eq!(h.svc.binding(lane), None, "{context}: lane {lane} unbound");
    }
    assert!(!h.svc.writing(), "{context}: writing entry discarded");
    assert_eq!(h.mutations(), mutations, "{context}: no device write");
}

/// B n1 on #794: the first request after loss runs the loss step whatever a
/// later check would say. A mutant that puts check 3, 4 or 6 before 1a
/// answers `Access` too, but leaves the latch unset and the lanes bound;
/// this test observes that state. Also the malformed header (check 2).
#[test]
fn n1_first_request_after_loss_runs_the_loss_step() {
    type Case = fn(&mut H, u64, u64) -> Outcome;
    let cases: [(&str, Case); 6] = [
        ("check 3: unbound lane", |h, _, _| {
            let header = next(h, 3, wire::INFO);
            send(h, 3, PORTAL, header, &[], 0)
        }),
        ("check 4: other sender", |h, _, _| {
            let header = next(h, 1, wire::INFO);
            send(h, 1, OTHER, header, &[], 0)
        }),
        ("check 6: VERIFY on the export lane", |h, e1, _| {
            let mut header = next(h, 1, wire::VERIFY);
            header.entry = e1;
            send(h, 1, PORTAL, header, &[], 0)
        }),
        ("check 6: APPEND on the verify lane", |h, _, entry| {
            let mut header = next(h, 2, wire::APPEND);
            header.entry = entry;
            send(h, 2, PORTAL, header, &[1], 0)
        }),
        ("check 6: APPEND on the control lane", |h, _, entry| {
            let mut header = next(h, 0, wire::APPEND);
            header.entry = entry;
            send(h, 0, DIALOG, header, &[1], 0)
        }),
        ("check 2: malformed header", |h, _, _| {
            let header = next(h, 1, wire::INFO);
            let mut body = wire::encode(&header, &[]);
            body[0] = 9;
            send_body(h, 1, PORTAL, body, 0)
        }),
    ];
    for (index, (context, case)) in cases.into_iter().enumerate() {
        let (mut h, e1, entry, _) = scenario();
        h.facility.error = Some(if index % 2 == 0 { REVOKED } else { CLOSED });
        let (mutations, denials) = (h.mutations(), h.svc.denials);
        let outcome = case(&mut h, e1, entry);
        assert_eq!(outcome.status, Status::Access, "{context}");
        assert!(!outcome.close_caps, "{context}");
        assert_eq!(h.svc.denials, denials + 1, "{context}: refused before 7");
        lost(&h, mutations, context);
    }
}

/// B C1 on #818: any failed probe is loss, not only `Revoked` -10 and
/// `Closed` -9. A check 1a that matches those two codes alone passes every
/// other test here; this row kills it with `Invalid` -1 and an unlisted code.
#[test]
fn any_probe_error_runs_the_loss_step() {
    for error in [-1, -77, i32::MIN] {
        let (mut h, ..) = scenario();
        h.facility.error = Some(error);
        let mutations = h.mutations();
        let header = next(&mut h, 1, wire::INFO);
        assert_eq!(
            send(&mut h, 1, PORTAL, header, &[], 0).status,
            Status::Access,
            "error {error}"
        );
        lost(&h, mutations, &format!("error {error}"));
    }
}

/// N28 check-1a rows with the latch set, on both lanes: check 1 stays first
/// (`Invalid`, handles closed); checks 2, 5 and 7 come after 1a (`Access`
/// instead of `Invalid`, `NoSys`, `Stale` or a state code).
#[test]
fn n28_check_1a_latched_pairs_both_lanes() {
    for lane in [0, 1] {
        let sender = if lane == 0 { DIALOG } else { PORTAL };
        let (mut h, ..) = scenario();
        h.facility.error = Some(REVOKED);
        let header = next(&mut h, lane, wire::INFO);
        assert_eq!(
            send(&mut h, lane, sender, header, &[], 0).status,
            Status::Access
        );
        assert!(h.svc.facility_lost());

        // 1a with 1: check 1 decides and closes the handles.
        let header = next(&mut h, lane, wire::INFO);
        let outcome = send(&mut h, lane, sender, header, &[], 1);
        assert_eq!(
            (outcome.status, outcome.close_caps),
            (Status::Invalid, true),
            "lane {lane}: 1"
        );

        // 1a with 2: a bad version is `Access`, not `Invalid`; a bad operation
        // is `Access`, not `NoSys`.
        let header = next(&mut h, lane, wire::INFO);
        let mut body = wire::encode(&header, &[]);
        body[0] = 9;
        assert_eq!(
            send_body(&mut h, lane, sender, body, 0).status,
            Status::Access,
            "lane {lane}: 2"
        );
        let mut header = next(&mut h, lane, wire::INFO);
        header.operation = 99;
        assert_eq!(
            send(&mut h, lane, sender, header, &[], 0).status,
            Status::Access,
            "lane {lane}: 2 op"
        );

        // 1a with 5: a stale epoch and a replayed request ID are `Access`.
        let mut header = next(&mut h, lane, wire::INFO);
        header.epoch = 99;
        assert_eq!(
            send(&mut h, lane, sender, header, &[], 0).status,
            Status::Access,
            "lane {lane}: 5"
        );
        let mut header = next(&mut h, lane, wire::INFO);
        header.request_id = 1;
        assert_eq!(
            send(&mut h, lane, sender, header, &[], 0).status,
            Status::Access,
            "lane {lane}: 5 id"
        );
    }

    // 1a with 7: a blank instance answers `Access`, not its state code.
    for lane in [0, 1] {
        let sender = if lane == 0 { DIALOG } else { PORTAL };
        let mut h = H::blank();
        assert_eq!(h.svc.state(), State::Blank);
        h.facility.error = Some(CLOSED);
        let header = next(&mut h, lane, wire::INFO);
        assert_eq!(
            send(&mut h, lane, sender, header, &[], 0).status,
            Status::Access,
            "lane {lane}: 7"
        );
        assert!(h.svc.facility_lost());
    }
}

/// Check 1 refuses before check 1a runs: no probe, no loss step, handles
/// closed. The next request that passes check 1 runs the loss step.
#[test]
fn check_1_refusal_does_not_probe() {
    let (mut h, ..) = scenario();
    h.facility.error = Some(REVOKED);
    let probes = h.facility.probes;
    let header = next(&mut h, 1, wire::INFO);
    let outcome = send(&mut h, 1, PORTAL, header, &[], 2);
    assert_eq!(
        (outcome.status, outcome.close_caps),
        (Status::Invalid, true)
    );
    assert_eq!(
        h.facility.probes, probes,
        "check 1 refuses before the probe"
    );
    assert!(!h.svc.facility_lost() && h.svc.binding(1).is_some());
    let mutations = h.mutations();
    let header = next(&mut h, 1, wire::INFO);
    assert_eq!(
        send(&mut h, 1, PORTAL, header, &[], 0).status,
        Status::Access
    );
    lost(&h, mutations, "after check 1");
}

/// N45 host rows: the facility is lost (a) before step 3 (UNBIND) of 3.4
/// rule 3, (b) between steps 3 and 4; (c) a regained control SEND handle (a
/// later successful probe) changes nothing. Queued and later SEND, SEAL and
/// VERIFY are `Access`; nothing commits; earlier sealed entries still verify
/// after the reboot, and the catalog has no new entry.
#[test]
fn n45_loss_during_a_revocation_host_rows() {
    for between_steps in [false, true] {
        let context = if between_steps { "(b)" } else { "(a)" };
        let (mut h, e1, entry, bytes) = scenario();
        if between_steps {
            assert_eq!(h.unbind(1), Status::Ok, "{context}: step 3");
            assert!(!h.svc.writing());
            assert!(
                h.svc.binding(2).is_some(),
                "{context}: verify lane still bound"
            );
        }
        let mutations = h.mutations();
        h.facility.error = Some(if between_steps { CLOSED } else { REVOKED });

        // The queued SEND and SEAL, then the portal's retries and a VERIFY.
        let half = bytes.len() / 2;
        let tail = &bytes[half..][..wire::DATA.min(bytes.len() - half)];
        for _ in 0..2 {
            assert_eq!(
                h.append(1, entry, half as u64, tail).status,
                Status::Access,
                "{context}"
            );
            assert_eq!(
                h.seal(1, entry, bytes.len() as u64).status,
                Status::Access,
                "{context}"
            );
            assert_eq!(h.verify_entry(2, e1), Status::Access, "{context}");
        }
        lost(&h, mutations, context);

        // (c) the facility comes back: the latch holds, no lane is bound again.
        h.facility.error = None;
        assert_eq!(
            h.bind(1, wire::BIND_EXPORT, 0),
            Status::Access,
            "{context} (c)"
        );
        assert_eq!(
            h.bind(3, wire::BIND_VERIFY, e1),
            Status::Access,
            "{context} (c)"
        );
        assert_eq!(h.unbind(2), Status::Access, "{context} (c)");
        let probes = h.facility.probes;
        assert_eq!(h.info().0, Status::Access, "{context} (c)");
        assert_eq!(h.facility.probes, probes, "{context}: latched, no probe");
        lost(&h, mutations, context);

        // Only a reboot clears the latch; E1 still verifies; no new entry.
        let mut fresh = h.reboot();
        assert!(!fresh.svc.facility_lost());
        assert_eq!(fresh.list_ids(0), (Status::Ok, vec![e1]), "{context}");
        assert_eq!(fresh.bind(2, wire::BIND_VERIFY, e1), Status::Ok);
        assert_eq!(fresh.verify_entry(2, e1), Status::Ok, "{context}");
    }
}
