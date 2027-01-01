//! Host tests against the real volume-core service and an in-memory disk.
extern crate std;
use std::vec;
use std::vec::Vec;

use super::*;
use nieuw_os_settings_core::SettingsStore;
use volume_core::{service::Service, table::Table, wire, Disk, SECTOR, VOLUME_SECTORS_V4};

const EPOCH: u64 = 7;

struct Memory {
    sectors: Vec<[u8; SECTOR]>,
    fail_flush_in: u8,
    /// Writes and flushes until the power fails.
    steps_left: usize,
}

impl Memory {
    fn step(&mut self) -> Result<(), Status> {
        self.steps_left = self.steps_left.checked_sub(1).ok_or(Status::Io)?;
        Ok(())
    }
}

impl Disk for Memory {
    fn read(&mut self, sector: u64, buffer: &mut [u8; SECTOR]) -> Result<(), Status> {
        *buffer = *self.sectors.get(sector as usize).ok_or(Status::Range)?;
        Ok(())
    }
    fn write(&mut self, sector: u64, buffer: &[u8; SECTOR]) -> Result<(), Status> {
        self.step()?;
        *self.sectors.get_mut(sector as usize).ok_or(Status::Range)? = *buffer;
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Status> {
        self.step()?;
        if self.fail_flush_in > 0 {
            self.fail_flush_in -= 1;
            if self.fail_flush_in == 0 {
                return Err(Status::Io);
            }
        }
        Ok(())
    }
}

/// The service as seen from one kernel-bound domain; optionally refuses COMMIT.
struct Local {
    service: Service,
    disk: Memory,
    domain: usize,
    fail_commit: bool,
    fail_read: bool,
    /// The answer to the next COMMIT comes after the caller gave up.
    late_commit: bool,
    waiting: Vec<[u8; wire::SIZE]>,
    /// Requests that get this error instead of their answer; the flag tells
    /// whether the service still handles them.
    lost: Vec<(u16, bool, Status)>,
}

impl Transport for Local {
    fn call(&mut self, request: &[u8; wire::SIZE]) -> Result<[u8; wire::SIZE], Status> {
        if self.fail_commit && wire::header(request).operation == wire::COMMIT {
            return Err(Status::Io);
        }
        if self.fail_read && wire::header(request).operation == wire::STAT {
            return Err(Status::Io);
        }
        let operation = wire::header(request).operation;
        let lost = self.lost.iter().find(|lost| lost.0 == operation).copied();
        if let Some((_, false, status)) = lost {
            return Err(status);
        }
        let answer = self.service.handle(self.domain, request, &mut self.disk);
        if let Some((.., status)) = lost {
            return Err(status);
        }
        self.waiting.push(answer);
        if operation == wire::COMMIT && core::mem::take(&mut self.late_commit) {
            return Err(Status::Unknown);
        }
        // The native receive loop has the same rule.
        self.waiting
            .drain(..)
            .find(|reply| answers(request, reply))
            .ok_or(Status::Unknown)
    }
}

fn media(domain: usize) -> VolumeMedia<Local> {
    let local = Local {
        service: Service::new(EPOCH, Table::EMPTY, false),
        // Large enough for the v4 system-domain extension.
        disk: Memory {
            sectors: vec![[0; SECTOR]; VOLUME_SECTORS_V4 as usize],
            fail_flush_in: 0,
            steps_left: usize::MAX,
        },
        domain,
        fail_commit: false,
        fail_read: false,
        late_commit: false,
        waiting: vec![],
        lost: Vec::new(),
    };
    VolumeMedia::new(Client::new(local, EPOCH, 1), domain)
}

/// Same disk and service, as another domain.
fn rebind(media: VolumeMedia<Local>, domain: usize) -> VolumeMedia<Local> {
    let mut local = media.client.transport;
    local.domain = domain;
    VolumeMedia::new(Client::new(local, EPOCH, 50_000), domain)
}

#[test]
fn absent_objects_read_as_blank_and_recover_refuses() {
    let mut media = media(0);
    let mut slot = [0xaa; SLOT_LEN];
    assert_eq!(media.read(0, &mut slot), Ok(()));
    assert_eq!(slot, [0; SLOT_LEN]);
    assert_eq!(media.read(2, &mut slot), Err(MediaError::Io));
    assert_eq!(
        SettingsStore::new().recover(&mut media),
        Err(Error::NotInitialized)
    );
    assert_eq!(media.flush(), Ok(()));
}

#[test]
fn initialize_set_recover_revert_survive_new_stores() {
    let mut media = media(0);
    let mut store = SettingsStore::new();
    assert_eq!(store.initialize(&mut media, first(0)), Ok(1));
    assert_eq!(store.set(&mut media, second(0)), Ok(2));
    let mut again = SettingsStore::new();
    assert_eq!(again.recover(&mut media), Ok(2));
    assert_eq!(again.get(), Ok(second(0)));
    assert_eq!(again.revert(&mut media), Ok(3));
    let mut third = SettingsStore::new();
    assert_eq!(third.recover(&mut media), Ok(3));
    assert_eq!(third.get(), Ok(first(0)));
    // Slot objects are exactly objects 0 and 1 of domain 0.
    let table = media.client.transport.service.table();
    assert_eq!(table.entries[0].revision, 2);
    assert_eq!(table.entries[1].revision, 1);
    assert!(table.entries[2..].iter().all(|e| e.revision == 0));
}

#[test]
fn wrong_length_object_is_refused() {
    let mut media = media(0);
    let short = [1u8; SLOT_LEN - 1];
    media
        .client
        .write(0, 0, NAMES[0], short.len(), |o, b| {
            b.copy_from_slice(&short[o..o + b.len()])
        })
        .unwrap();
    let mut slot = [0; SLOT_LEN];
    assert_eq!(media.read(0, &mut slot), Err(MediaError::Io));
    assert_eq!(
        SettingsStore::new().recover(&mut media),
        Err(Error::Media(MediaError::Io))
    );
}

#[test]
fn failed_commit_poisons_flush_and_later_writes() {
    let mut media = media(0);
    media.client.transport.fail_commit = true;
    let mut store = SettingsStore::new();
    assert_eq!(
        store.initialize(&mut media, first(0)),
        Err(Error::Media(MediaError::Io))
    );
    assert_eq!(media.flush(), Err(MediaError::Io));
    media.client.transport.fail_commit = false;
    assert_eq!(media.write(0, &[0; SLOT_LEN]), Err(MediaError::Io));
    // The abandoned upload was aborted and nothing was committed.
    assert!(media.client.transport.service.session(0).is_none());
    assert_eq!(
        media.client.transport.service.table().entries[0].revision,
        0
    );
}

/// Nothing was uploaded, so the next save may try again.
#[test]
fn a_failed_lookup_and_a_full_volume_leave_later_writes_alone() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    media.client.transport.fail_read = true;
    assert_eq!(media.write(0, &[1; SLOT_LEN]), Err(MediaError::Io));
    media.client.transport.fail_read = false;
    assert_eq!(media.flush(), Ok(()));
    // Other records of two chunks, without earlier versions, fill the pool.
    let last = (18..)
        .take_while(|&object| {
            let length = 2 * volume_core::CHUNK;
            let reply = media
                .client
                .write_reply(object, 0, b"other", length, |_, buffer| buffer.fill(1));
            matches!(reply, Ok(reply) if Status::from_code(reply.status.into()) == Status::Ok)
        })
        .last()
        .unwrap();
    assert_eq!(media.write(0, &[1; SLOT_LEN]), Err(MediaError::Full));
    assert_eq!(media.flush(), Ok(()));
    media.client.delete(last, 1).unwrap();
    assert_eq!(media.write(0, &[1; SLOT_LEN]), Ok(()));
}

#[test]
fn domains_are_independent_and_foreign_objects_refused() {
    let mut a = media(0);
    let mut store = SettingsStore::new();
    assert_eq!(store.initialize(&mut a, first(0)), Ok(1));
    let mut b = rebind(a, 1);
    assert_eq!(b.object(0), PER_DOMAIN as u64);
    assert!(matches!(b.client.stat(0), Err((Status::Access, _))));
    let mut other = SettingsStore::new();
    assert_eq!(other.recover(&mut b), Err(Error::NotInitialized));
    assert_eq!(other.initialize(&mut b, first(1)), Ok(1));
    assert_eq!(other.set(&mut b, second(1)), Ok(2));
    let mut a = rebind(b, 0);
    let mut again = SettingsStore::new();
    assert_eq!(again.recover(&mut a), Ok(1));
    assert_eq!(again.get(), Ok(first(0)));
}

#[test]
fn read_only_service_recovers_without_writing() {
    let mut writable = media(0);
    let mut store = SettingsStore::new();
    store.initialize(&mut writable, first(0)).unwrap();
    store.set(&mut writable, second(0)).unwrap();
    let mut local = writable.client.transport;
    let mut disk = local.disk;
    local.service = Service::recover(EPOCH, true, &mut disk).unwrap();
    local.disk = disk;
    let before = local.disk.sectors.clone();
    let mut media = VolumeMedia::new(Client::new(local, EPOCH, 9), 0);
    let mut cold = SettingsStore::new();
    assert_eq!(cold.recover(&mut media), Ok(2));
    assert_eq!(cold.get(), Ok(second(0)));
    assert!(cold.set(&mut media, first(0)).is_err());
    assert_eq!(media.client.transport.disk.sectors, before);
}

#[test]
fn report_encodings_are_fixed() {
    assert_eq!(encode(first(0)), 1 | 100 << 16);
    assert_eq!(encode(second(0)), 2 | 1 << 8 | 150 << 16 | 1 << 32);
    assert_eq!(encode(first(1)), 125 << 16 | 1 << 32);
    assert_eq!(encode(second(1)), 1 | 1 << 8 | 200 << 16);
    assert_eq!(code(Error::Corrupt), 5);
    assert_eq!(code(Error::UnsupportedVersion), 6);
    assert_eq!(code(Error::ReadbackMismatch), 11);
}

mod records;

mod service {
    use super::{encode, first, media, second, Local, VolumeMedia, NAMES, SLOT_LEN};
    use super::{vec, Vec};
    use crate::proto::{Service as Svc, *};
    use nieuw_os_settings_core::Timers;
    use nieuw_os_settings_core::{Language, MediaError, Motion, PointerSize, SettingsMedia, Zone};

    const PEER: u64 = 42;

    fn call<M: SettingsMedia>(service: &mut Svc<M>, op: u16, id: u64, value: u64) -> (u64, u64) {
        let request = Request {
            op,
            id,
            epoch: 9,
            value,
        };
        let bytes = service.handle(PEER, 0, TAG, &request.encode()).unwrap();
        // Exact echo of op, id and epoch is checked by parse_reply.
        parse_reply(&bytes, request).unwrap()
    }

    fn ready() -> Svc<VolumeMedia<Local>> {
        let mut service = Svc::new(media(0), PEER);
        let value = encode(first(0));
        assert_eq!(call(&mut service, OP_SET, 1, value), (COMMITTED, value));
        service
    }

    /// #1862: the answer to the desktop says that the last saved change may be missing.
    #[test]
    fn an_answer_says_that_a_saved_change_may_be_missing() {
        let mut service = ready();
        for (id, damage) in [(2, false), (3, true)] {
            let mut local = service.into_media().client.transport;
            if damage {
                let table = volume_core::table::address(
                    volume_core::table::Table::slot(local.service.table().generation),
                    0,
                );
                local.disk.sectors[table as usize + 1][100] ^= 0x40;
            }
            local.service = super::Service::recover(super::EPOCH, false, &mut local.disk).unwrap();
            let mut volume = VolumeMedia::new(super::Client::new(local, super::EPOCH, 100 * id), 0);
            let lost = volume.change_lost();
            service = Svc::new(volume, PEER);
            assert!(service.is_readable());
            service.set_change_lost(lost);
            let request = Request {
                op: OP_GET,
                id,
                epoch: 9,
                value: 0,
            };
            let mut reply = service.handle(PEER, 0, TAG, &request.encode()).unwrap();
            assert!(parse_reply(&reply, request).is_some());
            assert_eq!(change_lost(&reply), damage);
            for (at, value) in [(40, 2), (41, 57), (43, 3), (44, 1)] {
                let old = core::mem::replace(&mut reply[at], value);
                assert!(parse_reply(&reply, request).is_none());
                reply[at] = old;
            }
        }
        // Without an answer nothing is claimed.
        service.media_mut().client.transport.lost = vec![(
            volume_core::wire::DOMAIN_STAT,
            false,
            volume_core::Status::Io,
        )];
        assert!(!service.media_mut().change_lost());
    }

    #[test]
    fn decode_round_trips_and_is_strict() {
        let pointer = first(1).with_pointer(PointerSize::ExtraLarge, true);
        for settings in [
            first(0),
            first(1),
            second(0),
            second(1),
            defaults(),
            pointer,
            pointer.with_right_primary(true),
            defaults().with_right_primary(true),
            pointer.with_timers(Timers::default().next_lock().next_blank()),
            pointer.with_language(Language::from_code("nl").unwrap()),
            pointer.with_zone(Zone::Eastern),
            pointer.with_zone(Zone::from_number(400).unwrap()),
            pointer.with_hide_documents(true),
        ] {
            assert_eq!(decode(encode(settings)), Some(settings));
        }
        // The value word is the stored settings bytes, little-endian.
        assert_eq!(encode(pointer), 125 << 16 | 1 << 32 | 2 << 40 | 1 << 48);
        let good = encode(first(0));
        for bad in [
            good | 3,               // theme
            good & !(0xffff << 16), // scale 0
            good & !(0xffff << 16) | 301 << 16,
            good | 1 << 36,           // unused high bit
            good | 3 << 40,           // pointer size
            good | 5 << 50,           // blank timer
            good | 4 << 53,           // lock timer
            good | 25 << 56,          // language
            good | 63 << 9 | 7 << 33, // time zone
        ] {
            assert_eq!(decode(bad), None, "{bad:#x}");
        }
    }

    #[test]
    fn malformed_requests_get_no_reply_and_change_nothing() {
        let mut service = ready();
        let good = Request {
            op: OP_SET,
            id: 5,
            epoch: 9,
            value: encode(second(0)),
        }
        .encode();
        let mut variants: Vec<(u64, usize, u64, Vec<u8>)> = vec![
            (PEER + 1, 0, TAG, good.to_vec()),
            (PEER, 1, TAG, good.to_vec()),
            (PEER, 0, TAG ^ 1, good.to_vec()),
            (PEER, 0, TAG, good[..SIZE - 1].to_vec()),
        ];
        for (offset, byte) in [(0, b'X'), (4, 2), (6, 9), (24, 1), (40, 1), (SIZE - 1, 1)] {
            let mut bytes = good;
            bytes[offset] ^= byte;
            variants.push((PEER, 0, TAG, bytes.to_vec()));
        }
        let mut get = Request {
            op: OP_GET,
            id: 6,
            epoch: 9,
            value: 0,
        }
        .encode();
        get[32] = 1;
        variants.push((PEER, 0, TAG, get.to_vec()));
        let mut reply_op = good;
        reply_op[6..8].copy_from_slice(&(OP_SET | REPLY).to_le_bytes());
        variants.push((PEER, 0, TAG, reply_op.to_vec()));
        for (count, (sender, caps, tag, bytes)) in variants.iter().enumerate() {
            assert_eq!(service.handle(*sender, *caps, *tag, bytes), None, "{count}");
        }
        assert_eq!(service.dropped(), variants.len() as u64);
        assert_eq!(
            call(&mut service, OP_GET, 7, 0),
            (COMMITTED, encode(first(0)))
        );
    }

    #[test]
    fn invalid_set_is_rejected_without_writing() {
        let mut service = ready();
        let generation = service.generation();
        assert_eq!(
            call(&mut service, OP_SET, 2, 3),
            (REJECTED, encode(first(0)))
        );
        assert_eq!(service.generation(), generation);
        assert_eq!(
            call(&mut service, OP_GET, 3, 0),
            (COMMITTED, encode(first(0)))
        );
    }

    #[test]
    fn motion_and_zone_share_a_byte_without_accepting_partial_codes() {
        let mut service = ready();
        let base = first(0).with_zone(Zone::Eastern);
        let off = base.with_motion(Motion::None);
        let value = encode(base) | 0x81 << 8;
        assert_eq!(encode(off), value);
        assert_eq!(decode(value), Some(off));
        assert_eq!(call(&mut service, OP_SET, 2, value), (COMMITTED, value));
        let generation = service.generation();
        for (id, bad) in [(3, value & !(1 << 8)), (4, value | 7 << 33)] {
            assert_eq!(call(&mut service, OP_SET, id, bad), (REJECTED, value));
            assert_eq!(service.generation(), generation);
        }
        assert_eq!(call(&mut service, OP_GET, 5, 0), (COMMITTED, value));
    }

    #[test]
    fn a_correction_is_stored_beside_the_settings_and_answered_with_them() {
        fn ask(service: &mut Svc<VolumeMedia<Local>>, op: u16, value: u64) -> (u64, u64, i8) {
            let request = Request {
                op,
                id: 7,
                epoch: 9,
                value,
            };
            let reply = service.handle(PEER, 0, TAG, &request.encode()).unwrap();
            let (status, value) = parse_reply(&reply, request).unwrap();
            (status, value, correction(&reply).quarters())
        }
        // On a blank store the defaults come with it.
        let mut service = Svc::new(media(1), PEER);
        let base = encode(defaults());
        assert_eq!(ask(&mut service, OP_GET, 0), (DEFAULTED, base, 0));
        assert_eq!(ask(&mut service, OP_CORRECT, 252), (COMMITTED, base, -4));
        assert_eq!(service.generation(), Ok(1));
        let value = encode(first(1));
        assert_eq!(ask(&mut service, OP_SET, value), (COMMITTED, value, -4));
        let generation = service.generation();
        for bad in [57, 128, 199, 256, u64::MAX] {
            assert_eq!(ask(&mut service, OP_CORRECT, bad), (REJECTED, value, -4));
        }
        assert_eq!(service.generation(), generation);
        let mut again = Svc::new(service.into_media(), PEER);
        assert_eq!(ask(&mut again, OP_GET, 0), (COMMITTED, value, -4));
        assert_eq!(ask(&mut again, OP_CORRECT, 0), (COMMITTED, value, 0));
        assert_eq!(ask(&mut again, OP_CORRECT, 252), (COMMITTED, value, -4));
        // Not certain whether it is stored: the last confirmed correction stays.
        again.media_mut().client.transport.disk.fail_flush_in = 2;
        assert_eq!(ask(&mut again, OP_CORRECT, 4), (FAILED, value, -4));
        assert_eq!(ask(&mut again, OP_GET, 0), (COMMITTED, value, -4));
    }

    #[test]
    fn a_keyboard_layout_is_stored_beside_the_settings_and_answered_with_them() {
        fn ask(service: &mut Svc<VolumeMedia<Local>>, op: u16, value: u64) -> (u64, u64, u8, i8) {
            let request = Request {
                op,
                id: 7,
                epoch: 9,
                value,
            };
            let reply = service.handle(PEER, 0, TAG, &request.encode()).unwrap();
            let (status, value) = parse_reply(&reply, request).unwrap();
            let quarters = correction(&reply).quarters();
            (status, value, keyboard(&reply), quarters)
        }
        // On a blank store the defaults come with it.
        let mut service = Svc::new(media(1), PEER);
        let base = encode(defaults());
        assert_eq!(ask(&mut service, OP_GET, 0), (DEFAULTED, base, 0, 0));
        assert_eq!(ask(&mut service, OP_KEYBOARD, 5), (COMMITTED, base, 5, 0));
        assert_eq!(service.generation(), Ok(1));
        assert_eq!(ask(&mut service, OP_CORRECT, 4), (COMMITTED, base, 5, 4));
        let value = encode(first(1));
        assert_eq!(ask(&mut service, OP_SET, value), (COMMITTED, value, 5, 4));
        let generation = service.generation();
        for bad in [256, u64::MAX] {
            assert_eq!(ask(&mut service, OP_KEYBOARD, bad), (REJECTED, value, 5, 4));
        }
        assert_eq!(service.generation(), generation);
        // A number of a later system stays.
        assert_eq!(
            ask(&mut service, OP_KEYBOARD, 255),
            (COMMITTED, value, 255, 4)
        );
        let mut again = Svc::new(service.into_media(), PEER);
        assert_eq!(ask(&mut again, OP_GET, 0), (COMMITTED, value, 255, 4));
        // Not certain whether it is stored: the last confirmed number stays.
        again.media_mut().client.transport.disk.fail_flush_in = 2;
        assert_eq!(ask(&mut again, OP_KEYBOARD, 8), (FAILED, value, 255, 4));
        assert_eq!(ask(&mut again, OP_GET, 0), (COMMITTED, value, 255, 4));
    }

    #[test]
    fn set_commits_and_get_returns_it() {
        let mut service = ready();
        let value = encode(second(0));
        assert_eq!(call(&mut service, OP_SET, 2, value), (COMMITTED, value));
        assert_eq!(call(&mut service, OP_GET, 3, 0), (COMMITTED, value));
        // A new service over the same medium sees the committed record.
        let mut again = Svc::new(service.into_media(), PEER);
        assert_eq!(call(&mut again, OP_GET, 4, 0), (COMMITTED, value));
    }

    #[test]
    fn right_primary_persists_without_forcing_visibility_or_allowing_unknown_flags() {
        let mut service = Svc::new(media(2), PEER);
        let right = encode(first(0)) | 1 << 49;
        assert_eq!(call(&mut service, OP_SET, 1, right), (COMMITTED, right));
        let mut again = Svc::new(service.into_media(), PEER);
        assert_eq!(call(&mut again, OP_GET, 2, 0), (COMMITTED, right));
        assert_eq!(
            call(&mut again, OP_SET, 3, right | 5 << 50),
            (REJECTED, right)
        );
        assert_eq!(again.generation(), Ok(1));
    }

    #[test]
    fn system_domain_set_persists_for_a_new_service() {
        let mut service = Svc::new(media(2), PEER);
        assert_eq!(
            call(&mut service, OP_GET, 1, 0),
            (DEFAULTED, encode(defaults()))
        );
        let value = encode(second(1));
        assert_eq!(call(&mut service, OP_SET, 2, value), (COMMITTED, value));
        assert_eq!(service.media_mut().object(0), 16);
        let mut again = Svc::new(service.into_media(), PEER);
        assert_eq!(call(&mut again, OP_GET, 3, 0), (COMMITTED, value));
    }

    #[test]
    fn a_late_answer_to_the_log_does_not_reach_the_settings() {
        let mut service = Svc::new(media(2), PEER);
        let volume = service.media_mut();
        volume.client.transport.late_commit = true;
        let incident = super::incident(b'A');
        assert_eq!(volume.append(incident, 5), Err(super::Status::Unknown));
        assert_eq!(volume.client.transport.waiting.len(), 1);
        for (id, theme) in [(1, 0), (2, 1)] {
            let value = encode(second(theme));
            assert_eq!(call(&mut service, OP_SET, id, value), (COMMITTED, value));
        }
        // The write that nobody waited for did reach the disk.
        assert_eq!(service.media_mut().load().unwrap().0.len(), 1);
    }

    #[test]
    fn a_rebound_compositor_replaces_the_old_sender() {
        let mut service = ready();
        let get = Request {
            op: OP_GET,
            id: 2,
            epoch: 9,
            value: 0,
        }
        .encode();
        service.set_compositor(PEER + 1);
        assert_eq!(service.handle(PEER, 0, TAG, &get), None);
        assert_eq!(service.dropped(), 1);
        assert!(service.handle(PEER + 1, 0, TAG, &get).is_some());
    }

    #[test]
    fn failed_write_replies_failed_and_keeps_previous() {
        let mut service = ready();
        service.media_mut().client.transport.fail_commit = true;
        let value = encode(second(0));
        assert_eq!(
            call(&mut service, OP_SET, 2, value),
            (FAILED, encode(first(0)))
        );
        assert_eq!(
            call(&mut service, OP_GET, 3, 0),
            (COMMITTED, encode(first(0)))
        );
    }

    #[test]
    fn only_a_confirmed_data_flush_abort_allows_an_explicit_retry() {
        let old = encode(first(0));
        let new = encode(second(0));
        for fail_flush in [1, 2] {
            let mut service = ready();
            service.media_mut().client.transport.disk.fail_flush_in = fail_flush;
            assert_eq!(call(&mut service, OP_SET, 2, new), (FAILED, old));
            assert_eq!(call(&mut service, OP_GET, 3, 0), (COMMITTED, old));
            let media = service.media_mut();
            assert_eq!(media.client.transport.disk.fail_flush_in, 0);
            assert_eq!(
                media.client.transport.service.table().entries[1].revision,
                0
            );
            assert_eq!(media.poisoned, fail_flush == 2);
            let retry = call(&mut service, OP_SET, 4, new);
            if fail_flush == 1 {
                assert_eq!(retry, (COMMITTED, new));
                let mut recovered = super::SettingsStore::new();
                assert_eq!(recovered.recover(service.media_mut()), Ok(2));
                assert_eq!(recovered.get(), Ok(second(0)));
            } else {
                assert_eq!(retry, (FAILED, old));
            }
        }
    }

    #[test]
    fn blank_store_defaults_then_first_set_initializes() {
        let mut service = Svc::new(media(0), PEER);
        assert_eq!(
            call(&mut service, OP_GET, 1, 0),
            (DEFAULTED, encode(defaults()))
        );
        let value = encode(second(0));
        assert_eq!(call(&mut service, OP_SET, 2, value), (COMMITTED, value));
        assert_eq!(call(&mut service, OP_GET, 3, 0), (COMMITTED, value));
    }

    #[test]
    fn corrupt_store_defaults_and_is_never_reformatted() {
        let mut m = media(0);
        m.client
            .write(0, 0, NAMES[0], SLOT_LEN, |_, b| b.fill(0xa5))
            .unwrap();
        let mut service = Svc::new(m, PEER);
        assert_eq!(
            call(&mut service, OP_GET, 1, 0),
            (DEFAULTED, encode(defaults()))
        );
        let value = encode(second(0));
        for (op, value) in [(OP_SET, value), (OP_CORRECT, 4), (OP_KEYBOARD, 5)] {
            assert_eq!(
                call(&mut service, op, 2, value),
                (FAILED, encode(defaults()))
            );
        }
    }

    /// A record of schema 14, generation 9, with a byte that no schema uses yet: clock four
    /// quarters ahead, keyboard layout 5, dark, Athens, text of 200 per cent, high contrast, a
    /// large pointer, lock after a minute, sticky keys and Dutch. The digest is from Python's
    /// hashlib.
    fn later_record() -> [u8; SLOT_LEN] {
        let mut record = [0; SLOT_LEN];
        record[..8].copy_from_slice(b"BOSSET01");
        (record[8], record[13], record[14], record[16], record[50]) = (14, 4, 5, 9, 1);
        record[24..32].copy_from_slice(&LATER);
        record[64..].copy_from_slice(&[
            134, 195, 141, 61, 79, 212, 225, 157, 93, 169, 65, 145, 251, 25, 140, 152, 123, 53, 11,
            158, 118, 32, 13, 104, 31, 45, 95, 110, 49, 201, 228, 131,
        ]);
        record
    }
    const LATER: [u8; 8] = [2, 10, 200, 0, 1, 1, 96, 146];

    #[test]
    fn after_a_step_back_the_choices_still_count_and_nothing_is_written_over() {
        let known = (u64::from_le_bytes(LATER), 4, 5);
        assert!(decode(known.0).is_some());
        for (wrong_bit, (base, quarters, layout)) in
            [(false, known), (true, (encode(defaults()), 0, 0))]
        {
            let mut record = later_record();
            record[30] ^= u8::from(wrong_bit);
            let mut m = media(0);
            m.client
                .write(0, 0, NAMES[0], SLOT_LEN, |at, b| {
                    b.copy_from_slice(&record[at..][..b.len()])
                })
                .unwrap();
            let mut service = Svc::new(m, PEER);
            for (op, value, status) in [
                (OP_GET, 0, DEFAULTED),
                (OP_SET, encode(second(0)), FAILED),
                (OP_CORRECT, 4, FAILED),
                (OP_KEYBOARD, 8, FAILED),
                (OP_GET, 0, DEFAULTED),
            ] {
                let request = Request {
                    op,
                    id: 1,
                    epoch: 2,
                    value,
                };
                let reply = service.handle(PEER, 0, TAG, &request.encode()).unwrap();
                assert_eq!(parse_reply(&reply, request), Some((status, base)));
                assert_eq!(keyboard(&reply), layout);
                assert_eq!(correction(&reply).quarters(), quarters);
                assert_eq!(damaged(&reply), status == DEFAULTED && wrong_bit);
                assert_eq!(later(&reply), status == DEFAULTED && !wrong_bit);
            }
            // The later system finds its record as it left it.
            let mut kept = [0; SLOT_LEN];
            service.into_media().read(0, &mut kept).unwrap();
            assert_eq!(kept, record);
        }
    }

    /// Two slots, of which one can fail to read.
    struct Slots([[u8; SLOT_LEN]; 2], Option<usize>);
    impl SettingsMedia for Slots {
        fn read(&mut self, slot: usize, output: &mut [u8; SLOT_LEN]) -> Result<(), MediaError> {
            *output = self.0[slot];
            if self.1 == Some(slot) {
                Err(MediaError::Io)
            } else {
                Ok(())
            }
        }
        fn write(&mut self, _: usize, _: &[u8; SLOT_LEN]) -> Result<(), MediaError> {
            unreachable!("nothing is written over a later record")
        }
        fn flush(&mut self) -> Result<(), MediaError> {
            Ok(())
        }
    }

    #[test]
    fn a_later_record_beside_a_failed_read_does_not_become_defaults() {
        let slots = [later_record(), [0; SLOT_LEN]];
        for slot in 0..2 {
            // At the start it is an uncertain medium, which the client asks again.
            let mut service = Svc::new(Slots(slots, Some(slot)), PEER);
            assert_eq!(call(&mut service, OP_GET, 1, 0), (UNAVAILABLE, 0));
            // Later on, the choices that were read stay.
            let mut service = Svc::new(Slots(slots, None), PEER);
            let known = (DEFAULTED, u64::from_le_bytes(LATER));
            assert_eq!(call(&mut service, OP_GET, 1, 0), known);
            service.media_mut().1 = Some(slot);
            assert_eq!(call(&mut service, OP_SET, 2, encode(second(0))).0, FAILED);
            assert_eq!(call(&mut service, OP_GET, 3, 0), known);
        }
    }

    #[test]
    fn two_later_records_of_one_generation_are_damage() {
        let mut service = Svc::new(Slots([later_record(); 2], None), PEER);
        let get = Request {
            op: OP_GET,
            id: 1,
            epoch: 9,
            value: 0,
        };
        let reply = service.handle(PEER, 0, TAG, &get.encode()).unwrap();
        assert_eq!(
            parse_reply(&reply, get),
            Some((DEFAULTED, encode(defaults())))
        );
        assert!(damaged(&reply) && !later(&reply));
    }

    #[test]
    fn only_a_damaged_store_says_that_choices_are_hidden() {
        let request = |op, id, value| Request {
            op,
            id,
            epoch: 9,
            value,
        };
        for harm in [false, true] {
            let mut m = media(0);
            if harm {
                m.client
                    .write(0, 0, NAMES[0], SLOT_LEN, |_, b| b.fill(0xa5))
                    .unwrap();
            }
            let mut service = Svc::new(m, PEER);
            let get = request(OP_GET, 1, 0);
            let mut reply = service.handle(PEER, 0, TAG, &get.encode()).unwrap();
            assert_eq!(parse_reply(&reply, get).unwrap().0, DEFAULTED);
            assert_eq!(damaged(&reply), harm);
            assert!(!later(&reply));
            reply[43] = 3;
            assert_eq!(parse_reply(&reply, get), None);
            let set = request(OP_SET, 2, encode(second(0)));
            let mut reply = service.handle(PEER, 0, TAG, &set.encode()).unwrap();
            assert!(!damaged(&reply));
            reply[43] = 1;
            assert_eq!(parse_reply(&reply, set), None, "only with DEFAULTED");
        }
    }

    #[test]
    fn media_read_error_is_unavailable() {
        let mut m = media(0);
        m.client.transport.fail_read = true;
        let mut service = Svc::new(m, PEER);
        assert_eq!(call(&mut service, OP_GET, 1, 0), (UNAVAILABLE, 0));
    }
}

fn incident(name: u8) -> system_journal::Incident {
    system_journal::Incident {
        fault: system_journal::FaultClass::ProcessExit,
        service: Some(system_journal::ServiceIdentity::Network),
        restart: system_journal::RestartOutcome::Restarted(1),
        seconds: 1,
        image: 0,
        code: [name; 32],
    }
}

/// The settings alone fill the pool of the system domain with their versions.
#[test]
fn an_incident_without_an_answer_is_looked_up_and_not_counted_twice() {
    for landed in [true, false] {
        let mut media = media(volume_core::SYSTEM_DOMAIN);
        assert_eq!(media.append(incident(1), 5), Ok(()));
        assert_eq!(media.log_write, None);
        // The service ends before its answer.
        media.client.transport.lost = vec![(wire::COMMIT, landed, Status::Unknown)];
        assert!(media.append(incident(2), 6).is_err());
        let before = media.log_write.unwrap();
        media.client.transport.lost.clear();
        media.client.transport.fail_read = true;
        assert_eq!(media.log_landed(before), Err(Status::Io));
        media.client.transport.fail_read = false;
        assert_eq!(media.log_landed(before), Ok(landed));
        assert_eq!(media.load().unwrap().0.len(), 1 + usize::from(landed));
    }
}

#[test]
fn an_unanswered_incident_is_checked_before_the_next_write() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    let mut reports = incidents::Reports::default();
    media.client.transport.lost = vec![(wire::COMMIT, true, Status::Unknown)];
    reports.append(&mut media, 0, Some(incident(1)), 1);
    assert_eq!(reports.next(2), None);
    media.client.transport.fail_read = true;
    reports.check(&mut media);
    assert_eq!(reports.next(2), None);
    media.client.transport.fail_read = false;
    reports.check(&mut media);
    assert_eq!(reports.counts(), (1, 0));
    assert_eq!(reports.next(2), Some(1));

    media.client.transport.lost = vec![(wire::COMMIT, false, Status::Unknown)];
    reports.append(&mut media, 1, Some(incident(2)), 2);
    reports.reconnect(&mut media);
    assert_eq!(reports.next(2), None);
    media.client.transport.lost.clear();
    reports.check(&mut media);
    assert_eq!(reports.next(2), Some(1));
    reports.append(&mut media, 1, Some(incident(2)), 2);
    assert_eq!(reports.counts(), (2, 0));
    assert_eq!(reports.next(2), None);
    let (log, revision) = media.load().unwrap();
    assert_eq!((log.len(), revision), (2, 2));
}

#[test]
fn making_room_before_reconciliation_cannot_confirm_a_lost_incident() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    let mut reports = incidents::Reports::default();
    let object = media.object(incidents::SLOT) as usize;
    reports.append(&mut media, 0, Some(incident(0)), 0);
    let earlier = media.client.transport.service.table().entries[object].current;
    reports.append(&mut media, 1, Some(incident(1)), 1);
    media.client.transport.lost = vec![(wire::COMMIT, false, Status::Unknown)];
    reports.append(&mut media, 2, Some(incident(2)), 2);
    media.client.transport.lost.clear();
    let mut local = media.client.transport;
    // Before #1598 the system domain retained earlier versions.
    let mut table = *local.service.table();
    table.entries[object].history[0] = earlier;
    table.entries[object].history_count = 1;
    let slot = Table::slot(table.generation);
    for index in 0..volume_core::table::copy_sectors(table.format) {
        let sector = volume_core::table::address(slot, index);
        local.disk.sectors[sector as usize] = table.encode_sector(index);
    }
    local.service = Service::recover(EPOCH, false, &mut local.disk).unwrap();
    let mut media = VolumeMedia::new(
        Client::new(local, EPOCH, 50_000),
        volume_core::SYSTEM_DOMAIN,
    );
    reports.reconnect(&mut media);
    media.client.transport.fail_read = true;
    reports.check(&mut media);
    media.client.transport.fail_read = false;
    let _ = media.make_room();
    reports.check(&mut media);
    assert_eq!(reports.next(3), Some(2));
    assert_eq!(reports.counts(), (2, 0));
    assert!(media.make_room());
}

#[test]
fn the_settings_and_the_incident_log_both_always_find_room() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    let mut store = SettingsStore::new();
    assert_eq!(store.initialize(&mut media, first(0)), Ok(1));
    for round in 0..60 {
        // Runs of one kind and alternating saves.
        if round % 20 < 10 || round % 2 == 0 {
            let value = if round % 4 < 2 { second(0) } else { first(0) };
            let next = store.generation().unwrap() + 1;
            assert_eq!(store.set(&mut media, value), Ok(next), "{round}");
        }
        if round % 20 >= 5 {
            assert_eq!(
                media.append(incident(round as u8), round),
                Ok(()),
                "{round}"
            );
        }
        let mut again = SettingsStore::new();
        assert_eq!(again.recover(&mut media), store.generation());
        assert_eq!(again.get(), store.get());
    }
    let (log, _) = media.load().unwrap();
    assert_eq!(log.len(), system_journal::MAX_ENTRIES);
    assert_eq!(log.entries().last().unwrap().incident, incident(59));
}

/// Without an earlier version there is nothing to drop, and nothing changes.
#[test]
fn making_room_without_old_versions_writes_nothing() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    assert!(!media.make_room());
    assert_eq!(media.append(incident(b'A'), 5), Ok(()));
    let generation = media.client.transport.service.table().generation;
    assert!(!media.make_room());
    let table = media.client.transport.service.table();
    assert_eq!(table.generation, generation);
}

#[test]
fn an_append_outside_the_system_domain_touches_nothing() {
    for domain in [0, 1] {
        let mut media = media(domain);
        assert_eq!(media.append(incident(b'A'), 5), Err(Status::Range));
        assert!(!media.make_room());
        let table = media.client.transport.service.table();
        assert!(table.entries.iter().all(|entry| entry.revision == 0));
    }
}

#[test]
fn a_failed_append_keeps_the_log_and_a_damaged_log_is_named() {
    let mut media = media(volume_core::SYSTEM_DOMAIN);
    assert_eq!(media.load().unwrap().0.len(), 0);
    assert_eq!(media.append(incident(b'A'), 5), Ok(()));
    media.client.transport.fail_commit = true;
    assert_eq!(media.append(incident(b'B'), 6), Err(Status::Io));
    media.client.transport.fail_commit = false;
    let (log, revision) = media.load().unwrap();
    assert_eq!(log.entries().next().unwrap().incident, incident(b'A'));
    assert_eq!(log.len(), 1);

    let object = media.object(incidents::SLOT);
    media
        .client
        .write(object, revision, incidents::NAME, 8, |_, part| part.fill(1))
        .unwrap();
    assert_eq!(media.load(), Err((Status::Corrupt, revision + 1)));
    assert_eq!(media.log_landed(revision), Ok(true));
    assert_eq!(media.log_landed(revision + 1), Ok(false));
    assert_eq!(media.append(incident(b'C'), 7), Ok(()));
    let (log, _) = media.load().unwrap();
    let codes: Vec<_> = log.entries().map(|entry| entry.incident.code).collect();
    assert_eq!(codes.len(), 2);
    assert!(codes[0].starts_with(b"LOG_DAMAGED"));
    assert_eq!(codes[1], incident(b'C').code);
}

#[test]
fn a_log_of_a_later_version_stays_as_it_is() {
    for length in [
        system_journal::LOG_BYTES,
        system_journal::LOG_BYTES + 40,
        16,
    ] {
        let mut media = media(volume_core::SYSTEM_DOMAIN);
        media.append(incident(b'A'), 5).unwrap();
        let (log, revision) = media.load().unwrap();
        let mut later = vec![0; length];
        let header = length.min(system_journal::LOG_BYTES);
        later[..header].copy_from_slice(&log.as_bytes()[..header]);
        later[8] += 1;
        let object = media.object(incidents::SLOT);
        media
            .client
            .write(object, revision, incidents::NAME, length, |offset, part| {
                part.copy_from_slice(&later[offset..offset + part.len()])
            })
            .unwrap();
        assert_eq!(media.append(incident(b'B'), 6), Err(Status::NoSys));
        assert_eq!(media.client.stat(object).unwrap().revision, revision + 1);
    }
}
