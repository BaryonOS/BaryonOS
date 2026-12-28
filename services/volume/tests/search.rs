//! SEARCH (24): name and current-content search, VOLUME-CONTENT-SEARCH.md section 6.
mod common;

use common::{recover, Local, SimDisk};
use volume_core::{
    client::{Client, Transport},
    service::Service,
    table::Table,
    wire::{self, Header},
    Status, CHUNK, DATA_START, PER_DOMAIN, VOLUME_SECTORS,
};

const EPOCH: u64 = 9;

fn client<'a>(service: &'a mut Service, disk: &'a mut SimDisk, domain: usize) -> Client<Local<'a>> {
    Client::new(
        Local {
            service,
            disk,
            domain,
        },
        EPOCH,
        500 + 1000 * domain as u64,
    )
}

fn save<T: Transport>(
    c: &mut Client<T>,
    object: u64,
    expected: u64,
    name: &[u8],
    text: &[u8],
) -> u64 {
    c.write(object, expected, name, text.len(), |offset, buffer| {
        buffer.copy_from_slice(&text[offset..offset + buffer.len()])
    })
    .unwrap()
    .0
}

fn hits<T: Transport>(c: &mut Client<T>, domain: usize, query: &[u8]) -> Result<Vec<u64>, Status> {
    let mut entries = [wire::ListEntry::EMPTY; PER_DOMAIN];
    let (count, _) = c.search(domain, 0, query, &mut entries)?;
    Ok(entries[..count].iter().map(|entry| entry.object).collect())
}

#[test]
fn served_set_names_search_explicitly() {
    assert!(wire::served(wire::SEARCH));
    assert!(wire::served(wire::SPACE));
    assert!(!wire::served(wire::SPACE + 1));
}

#[test]
fn name_and_content_match_ascii_case_insensitively() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0);
    save(&mut c, 0, 0, b"Notes", b"the Quarterly plan");
    save(&mut c, 1, 0, b"Plan", b"nothing here");
    save(&mut c, 2, 0, b"Other", "Een woord".as_bytes());
    save(&mut c, 3, 0, b"Accent", "Één".as_bytes());
    assert_eq!(hits(&mut c, 0, b"quarterly").unwrap(), [0]);
    assert_eq!(hits(&mut c, 0, b"PLAN").unwrap(), [0, 1]);
    // ASCII folding only: `É` and `é` stay distinct.
    assert_eq!(
        hits(&mut c, 0, "één".as_bytes()).unwrap(),
        Vec::<u64>::new()
    );
    assert_eq!(hits(&mut c, 0, "Één".as_bytes()).unwrap(), [3]);
    // No match is Ok with zero entries.
    assert_eq!(hits(&mut c, 0, b"absent").unwrap(), Vec::<u64>::new());
}

#[test]
fn matches_do_not_span_the_name_and_content_boundary() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0);
    save(&mut c, 0, 0, b"nee", b"dle");
    save(&mut c, 1, 0, b"needle", b"unrelated");
    save(&mut c, 2, 0, b"nee", b"a needle in the content");
    assert_eq!(hits(&mut c, 0, b"NEEDLE").unwrap(), [1, 2]);
}

#[test]
fn match_spans_a_chunk_boundary_and_pages_cover_the_domain() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0);
    let mut text = vec![b'x'; CHUNK + 100];
    text[CHUNK - 3..CHUNK + 3].copy_from_slice(b"needle");
    for object in 0..5u64 {
        save(&mut c, object, 0, b"doc", &text);
    }
    assert_eq!(hits(&mut c, 0, b"NEEDLE").unwrap(), [0, 1, 2, 3, 4]);
}

#[test]
fn other_domains_history_and_deleted_objects_are_invisible() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    {
        let mut other = client(&mut service, &mut disk, 1);
        save(&mut other, PER_DOMAIN as u64, 0, b"secret", b"alpha");
    }
    let mut c = client(&mut service, &mut disk, 0);
    let revision = save(&mut c, 0, 0, b"a", b"alpha");
    save(&mut c, 0, revision, b"a", b"bravo");
    let kept = save(&mut c, 1, 0, b"b", b"charlie");
    // Updated content: the new text matches, the history version does not.
    assert_eq!(hits(&mut c, 0, b"alpha").unwrap(), Vec::<u64>::new());
    assert_eq!(hits(&mut c, 0, b"bravo").unwrap(), [0]);
    c.delete(1, kept).unwrap();
    assert_eq!(hits(&mut c, 0, b"charlie").unwrap(), Vec::<u64>::new());
    // Another domain's base object is refused before any state is read.
    let mut entries = [wire::ListEntry::EMPTY; PER_DOMAIN];
    assert_eq!(
        c.search(1, 0, b"alpha", &mut entries).unwrap_err(),
        Status::Access
    );
}

fn status(service: &mut Service, disk: &mut SimDisk, body: &[u8; wire::SIZE]) -> Status {
    let reply = service.handle(0, body, disk);
    Status::from_code(i64::from(wire::header(&reply).status))
}

#[test]
fn malformed_queries_are_invalid() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0);
    for query in [&b""[..], &[b'q'; 33][..], &[0xff, 0xfe][..]] {
        assert_eq!(hits(&mut c, 0, query).unwrap_err(), Status::Invalid);
    }
    // Shape rules at the service: padding and a length mismatch.
    let mut header = Header::new(wire::SEARCH, 7, EPOCH, 0);
    header.length = 1;
    header.name_length = 1;
    let mut body = wire::encode(&header, b"q");
    assert_eq!(status(&mut service, &mut disk, &body), Status::Ok);
    body[66] = 1;
    assert_eq!(status(&mut service, &mut disk, &body), Status::Invalid);
    header.name_length = 2;
    let body = wire::encode(&header, b"q");
    assert_eq!(status(&mut service, &mut disk, &body), Status::Invalid);
}

#[test]
fn unreadable_or_corrupt_content_is_io_never_an_empty_result() {
    for corrupt in [false, true] {
        let mut disk = SimDisk::new();
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        save(
            &mut client(&mut service, &mut disk, 0),
            0,
            0,
            b"a",
            b"alpha",
        );
        if corrupt {
            for sector in DATA_START..VOLUME_SECTORS {
                disk.durable[sector as usize][0] ^= 0xff;
            }
        } else {
            disk.fail_reads_from = Some(DATA_START);
        }
        let mut c = client(&mut service, &mut disk, 0);
        assert_eq!(hits(&mut c, 0, b"zulu").unwrap_err(), Status::Io);
        // A name hit needs no content read.
        assert_eq!(hits(&mut c, 0, b"a").unwrap(), [0]);
    }
}

#[test]
fn same_entries_after_a_cold_reopen() {
    let mut disk = SimDisk::new();
    let mut service = Service::new(EPOCH, Table::EMPTY, false);
    let mut c = client(&mut service, &mut disk, 0);
    save(&mut c, 3, 0, b"report", b"cold word");
    let before = hits(&mut c, 0, b"word").unwrap();
    assert_eq!(before, [3]);
    let mut disk = SimDisk::from_image(disk.settled());
    let mut service = Service::new(EPOCH, recover(disk.settled()).unwrap(), false);
    assert_eq!(
        hits(&mut client(&mut service, &mut disk, 0), 0, b"word").unwrap(),
        before
    );
}

/// Bumps the reply generation of the listed SEARCH calls (1-based).
struct Moving<'a> {
    inner: Local<'a>,
    calls: usize,
    bump: &'static [usize],
}

impl Transport for Moving<'_> {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        let mut reply = self.inner.call(request)?;
        if wire::header(request).operation == wire::SEARCH {
            self.calls += 1;
            if self.bump.contains(&self.calls) {
                reply[32] = reply[32].wrapping_add(1);
            }
        }
        Ok(reply)
    }
}

/// Bumped calls and the expected search answer.
type Case = (&'static [usize], Result<Vec<u64>, Status>);

#[test]
fn a_domain_change_restarts_once_then_is_stale() {
    let cases: [Case; 2] = [(&[2], Ok(vec![0, 1, 2, 3])), (&[2, 4], Err(Status::Stale))];
    for (bump, expected) in cases {
        let mut disk = SimDisk::new();
        let mut service = Service::new(EPOCH, Table::EMPTY, false);
        {
            let mut c = client(&mut service, &mut disk, 0);
            for object in 0..4u64 {
                save(&mut c, object, 0, b"doc", b"shared");
            }
        }
        let mut c = Client::new(
            Moving {
                inner: Local {
                    service: &mut service,
                    disk: &mut disk,
                    domain: 0,
                },
                calls: 0,
                bump,
            },
            EPOCH,
            5000,
        );
        assert_eq!(hits(&mut c, 0, b"shared"), expected);
    }
}

/// A peer that answers every request with one fixed status.
struct Peer(Status);

impl Transport for Peer {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        if self.0 == Status::Access {
            // Revoked endpoint: the kernel refuses the call itself.
            return Err(Status::Access);
        }
        Ok(wire::error_reply(&wire::header(request), EPOCH, self.0, 0))
    }
}

#[test]
fn older_peer_is_nosys_and_revoked_endpoint_is_access() {
    for status in [Status::NoSys, Status::Access] {
        let mut c = Client::new(Peer(status), EPOCH, 1);
        assert_eq!(hits(&mut c, 0, b"q").unwrap_err(), status);
    }
}
