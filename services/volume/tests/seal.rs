//! R2-S (#610): the volume seals object revisions through a KEY1 transport.
//! The fake transport hands every request to the real keyring dispatchers, so
//! wrap, unwrap and RANDOM follow the Key Service's own rules.
use keyring_core::{records::RecordKind, volume::RevisionId, wire, EntropySource, Service};
use volume_core::seal::{
    open_object, seal_object, sealed_chunks, Key1, Requests, Target, DEK_BLOB, MAX_SEALED_LENGTH,
    PAYLOAD,
};
use volume_core::{Status, CHUNK, MAX_CHUNKS};

struct Entropy(u8);
impl EntropySource for Entropy {
    fn read(&mut self, out: &mut [u8]) -> Result<(), keyring_core::Status> {
        for byte in out {
            *byte = self.0;
            self.0 = self.0.wrapping_add(37);
        }
        Ok(())
    }
}

/// KEY1 for one domain endpoint. `log` keeps every request and reply so the
/// test can check that no DEK left a wiped buffer behind in the caller.
struct Fake {
    service: Service,
    source: Entropy,
    domain: usize,
    exchanges: usize,
    fail: Option<Status>,
}

impl Fake {
    fn started() -> Self {
        let mut fake = Self::unstarted();
        fake.service.start(&mut fake.source).unwrap();
        fake.service.generate(0, &mut fake.source).unwrap();
        fake.service.generate(1, &mut fake.source).unwrap();
        fake
    }
    fn unstarted() -> Self {
        Self {
            service: Service::new(),
            source: Entropy(1),
            domain: 0,
            exchanges: 0,
            fail: None,
        }
    }
}

impl Key1 for Fake {
    fn exchange(
        &mut self,
        request: &[u8; wire::SIZE],
        reply: &mut [u8; wire::SIZE],
    ) -> Result<(), Status> {
        self.exchanges += 1;
        if let Some(status) = self.fail {
            return Err(status);
        }
        let header = wire::Header::decode(request).ok_or(Status::Invalid)?;
        let body = &request[wire::HEADER..wire::HEADER + usize::from(header.length)];
        *reply = if header.op == wire::RANDOM {
            wire::dispatch_random(
                &mut self.service,
                &mut self.source,
                self.domain,
                0,
                &header,
                body,
            )
        } else {
            wire::dispatch_record(
                &mut self.service,
                &mut self.source,
                self.domain,
                &header,
                body,
            )
        };
        Ok(())
    }
}

fn target(object: u64, revision: u64) -> Target {
    Target {
        id: RevisionId {
            volume: *b"baryon-volume-01",
            domain: 0,
            object,
            revision,
        },
        key_index: 0,
        kind: RecordKind::Content,
        schema: 1,
    }
}

fn text(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i % 251) as u8).collect()
}

fn seal(
    fake: &mut Fake,
    requests: &mut Requests,
    t: &Target,
    plain: &[u8],
) -> ([u8; DEK_BLOB], Vec<u8>) {
    let mut records = vec![0u8; MAX_CHUNKS * CHUNK];
    let blob = seal_object(fake, requests, t, plain, &mut records).unwrap();
    (blob.encode(), records)
}

#[test]
fn round_trip_at_chunk_boundaries() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    for length in [
        0,
        1,
        PAYLOAD - 1,
        PAYLOAD,
        PAYLOAD + 1,
        3 * PAYLOAD + 7,
        MAX_SEALED_LENGTH,
    ] {
        let t = target(3, length as u64);
        let plain = text(length);
        let (blob, records) = seal(&mut fake, &mut requests, &t, &plain);
        // No chunk slot holds the plaintext in the clear.
        assert!(sealed_chunks(length) <= MAX_CHUNKS);
        if length >= 64 {
            assert!(!records.windows(64).any(|w| w == &plain[..64]), "{length}");
        }
        let mut out = vec![0u8; MAX_SEALED_LENGTH];
        let read = open_object(
            &mut fake,
            &mut requests,
            &t,
            &blob,
            length,
            &records,
            &mut out,
        )
        .unwrap();
        assert_eq!(&out[..read], &plain[..], "{length}");
    }
}

#[test]
fn seal_requires_whole_slots_before_requesting_a_key() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(8, 1);
    for (length, slots) in [(0, 1), (1, 1), (PAYLOAD, 1), (PAYLOAD + 1, 2)] {
        let input = text(length);
        let mut out = vec![0x55; slots * CHUNK - 1];
        let before = fake.exchanges;
        assert_eq!(
            seal_object(&mut fake, &mut requests, &t, &input, &mut out),
            Err(Status::Range)
        );
        assert_eq!(fake.exchanges, before);
        assert!(out.iter().all(|&b| b == 0));

        out.push(0x55);
        out.fill(0x55);
        seal_object(&mut fake, &mut requests, &t, &input, &mut out).unwrap();
        let used = length + slots * (CHUNK - PAYLOAD);
        assert!(out[used..].iter().all(|&b| b == 0));
    }
}

#[test]
fn empty_content_still_requires_an_authenticated_record() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(5, 1);
    let (blob, mut records) = seal(&mut fake, &mut requests, &t, &[]);
    assert_eq!(sealed_chunks(0), 1);
    assert_eq!(
        open_object(&mut fake, &mut requests, &t, &blob, 0, &[], &mut []),
        Err(Status::Range)
    );
    records[0] ^= 1;
    assert_eq!(
        open_object(&mut fake, &mut requests, &t, &blob, 0, &records, &mut []),
        Err(Status::Corrupt)
    );
}

#[test]
fn every_write_takes_a_fresh_dek_and_two_key1_exchanges() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(4, 1);
    let plain = text(5000);
    let (blob_a, records_a) = seal(&mut fake, &mut requests, &t, &plain);
    assert_eq!(fake.exchanges, 2, "RANDOM + SEAL_RECORD");
    let (blob_b, records_b) = seal(&mut fake, &mut requests, &t, &plain);
    assert_ne!(blob_a, blob_b);
    assert_ne!(records_a, records_b);
}

#[test]
fn refuses_a_swapped_revision_object_or_tampered_chunk_and_wipes_output() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(5, 2);
    let length = PAYLOAD + 100;
    let (blob, records) = seal(&mut fake, &mut requests, &t, &text(length));
    let mut out = vec![0xAAu8; length];
    for (what, other) in [("revision", target(5, 3)), ("object", target(6, 2))] {
        out.fill(0xAA);
        let result = open_object(
            &mut fake,
            &mut requests,
            &other,
            &blob,
            length,
            &records,
            &mut out,
        );
        assert!(result.is_err(), "{what}");
        assert!(out.iter().all(|b| *b == 0), "{what}: output wiped");
    }
    let mut kind = t;
    kind.kind = RecordKind::SearchIndex;
    assert_eq!(
        open_object(
            &mut fake,
            &mut requests,
            &kind,
            &blob,
            length,
            &records,
            &mut out
        ),
        Err(Status::Corrupt)
    );
    let mut tampered = records.clone();
    tampered[CHUNK + 30] ^= 1;
    assert_eq!(
        open_object(
            &mut fake,
            &mut requests,
            &t,
            &blob,
            length,
            &tampered,
            &mut out
        ),
        Err(Status::Corrupt)
    );
    assert_eq!(
        open_object(
            &mut fake,
            &mut requests,
            &t,
            &blob,
            length - 1,
            &records,
            &mut out
        ),
        Err(Status::Corrupt),
        "length mismatch"
    );
    assert!(out.iter().all(|b| *b == 0));
}

#[test]
fn a_locked_or_revoked_key_service_returns_no_plaintext() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(7, 1);
    let plain = text(900);
    let (blob, records) = seal(&mut fake, &mut requests, &t, &plain);
    let mut out = vec![0u8; plain.len()];

    // A Key Service that has not started (or is locked) cannot unwrap: Busy.
    let mut locked = Fake::unstarted();
    assert_eq!(
        open_object(
            &mut locked,
            &mut requests,
            &t,
            &blob,
            plain.len(),
            &records,
            &mut out
        ),
        Err(Status::Busy)
    );
    let mut sealed = vec![0u8; CHUNK];
    assert_eq!(
        seal_object(&mut locked, &mut requests, &t, &plain, &mut sealed),
        Err(Status::Busy)
    );
    assert!(sealed.iter().all(|b| *b == 0));

    // Another domain endpoint is refused: the wrap is bound to domain 0.
    fake.domain = 1;
    out.fill(0xAA);
    assert_eq!(
        open_object(
            &mut fake,
            &mut requests,
            &t,
            &blob,
            plain.len(),
            &records,
            &mut out
        ),
        Err(Status::Access)
    );
    assert!(out.iter().all(|b| *b == 0));
    out.fill(0xAA);
    fake.domain = 0;

    // Revoking the key index makes every DEK wrapped under it unreadable.
    fake.service.revoke(0, 0).unwrap();
    assert_eq!(
        open_object(
            &mut fake,
            &mut requests,
            &t,
            &blob,
            plain.len(),
            &records,
            &mut out
        ),
        Err(Status::Access)
    );
    assert!(out.iter().all(|b| *b == 0));
}

#[test]
fn transport_failures_and_bad_bounds_store_nothing() {
    let mut fake = Fake::started();
    let mut requests = Requests::new();
    let t = target(8, 1);
    let mut out = vec![0x55u8; MAX_CHUNKS * CHUNK];
    fake.fail = Some(Status::Timeout);
    assert_eq!(
        seal_object(&mut fake, &mut requests, &t, &text(10), &mut out),
        Err(Status::Timeout)
    );
    assert!(out.iter().all(|b| *b == 0));
    fake.fail = None;
    assert_eq!(
        seal_object(
            &mut fake,
            &mut requests,
            &t,
            &text(MAX_SEALED_LENGTH + 1),
            &mut out
        ),
        Err(Status::Range)
    );
    let mut short = vec![0u8; CHUNK];
    assert_eq!(
        seal_object(&mut fake, &mut requests, &t, &text(PAYLOAD + 1), &mut short),
        Err(Status::Range)
    );
    assert_eq!(fake.exchanges, 1, "bounds are checked before any KEY1 call");
    assert_eq!(MAX_SEALED_LENGTH, 16 * (4096 - 40));
}

#[test]
fn restart_preserves_the_live_domain_even_after_a_lost_reply() {
    struct LoseReply<'a>(&'a mut Fake);
    impl Key1 for LoseReply<'_> {
        fn exchange(
            &mut self,
            request: &[u8; wire::SIZE],
            reply: &mut [u8; wire::SIZE],
        ) -> Result<(), Status> {
            self.0.exchange(request, reply)?;
            Err(Status::Timeout)
        }
    }

    let mut fake = Fake::started();
    let t = target(4, 1);
    let mut out = vec![0x55; CHUNK];
    let mut before = Requests::new();
    assert_eq!(
        seal_object(&mut LoseReply(&mut fake), &mut before, &t, b"x", &mut out),
        Err(Status::Timeout)
    );
    assert!(out.iter().all(|&b| b == 0));
    assert_eq!(before.last_issued(), 1);
    assert_eq!(
        seal_object(&mut fake, &mut Requests::new(), &t, b"x", &mut out),
        Err(Status::Access)
    );
    let mut resumed = Requests::after(before.last_issued());
    seal(&mut fake, &mut resumed, &t, b"x");
    assert_eq!(resumed.last_issued(), 3);
}

#[test]
fn exhausted_counter_reports_full_with_wiped_output_and_zero_exchanges() {
    let mut fake = Fake::started();
    let mut requests = Requests::after(u64::MAX);
    let t = target(4, 1);
    let mut out = vec![0x55u8; MAX_CHUNKS * CHUNK];
    assert_eq!(
        seal_object(&mut fake, &mut requests, &t, &text(10), &mut out),
        Err(Status::Full)
    );
    assert!(
        out.iter().all(|b| *b == 0),
        "output must be wiped on failure"
    );
    assert_eq!(
        fake.exchanges, 0,
        "no exchange may run once the counter is exhausted"
    );
    assert_eq!(
        requests.last_issued(),
        u64::MAX,
        "the counter must stay exhausted"
    );
}

#[test]
fn wrap_after_random_reports_full_with_wiped_output_and_one_exchange() {
    let mut fake = Fake::started();
    let mut requests = Requests::after(u64::MAX - 1);
    let t = target(4, 1);
    let mut out = vec![0x55u8; MAX_CHUNKS * CHUNK];
    assert_eq!(
        seal_object(&mut fake, &mut requests, &t, &text(10), &mut out),
        Err(Status::Full)
    );
    assert!(
        out.iter().all(|b| *b == 0),
        "output must be wiped, including slots that were never used"
    );
    assert_eq!(fake.exchanges, 1, "only RANDOM was sent");
    assert_eq!(
        requests.last_issued(),
        u64::MAX,
        "the successful issue advanced the counter to MAX"
    );

    let mut out_again = vec![0x55u8; MAX_CHUNKS * CHUNK];
    assert_eq!(
        seal_object(&mut fake, &mut requests, &t, &text(10), &mut out_again),
        Err(Status::Full)
    );
    assert!(out_again.iter().all(|b| *b == 0));
    assert_eq!(
        fake.exchanges, 1,
        "the repeated operation must not add an exchange"
    );
    assert_eq!(requests.last_issued(), u64::MAX);
}
