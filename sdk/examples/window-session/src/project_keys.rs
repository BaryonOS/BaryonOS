//! Init's step for the key state behind protected projects (TEST profile).
//!
//! The Key Service forgets its keys at power-off. Init holds its management
//! ingress: it stores the wrapped key state once, after the project service
//! made its three keys, and restores it at every later start. No other key
//! operation exists in this image, so the expected generation and record
//! revision are fixed here, outside the volume that could be rolled back.
//! shortcut: public secret and compiled-in floor, until the TPM anchor and the
//! sealed secret exist (ADR-B02-T3-ANCHOR-20261127, #564).
use keyring_core::{
    persistent::{stored_object, Owner, SnapshotInfo, PERSISTENT_BLOB},
    random::clear_bytes,
    wire as kw, Status as KeyStatus, DOMAINS, SECRET_BYTES,
};
use volume_core::{
    client::{Client, Transport},
    Status,
};

const SECRET: [u8; SECRET_BYTES] = *b"synthetic-project-recovery-value";
/// The one synthetic account of this profile.
const OWNER: Owner = Owner {
    volume: *b"NOS-PROJECT-VOL1",
    account: 1,
};
/// The key state of the first account, in volume domain 1, which only init may use.
const PLACE: (u64, &[u8]) = match stored_object(0) {
    Some(place) => place,
    None => panic!("the first account has a place"),
};
const OBJECT: u64 = PLACE.0;
const NAME: &[u8] = PLACE.1;
const _: () = assert!(OBJECT == volume_core::KEY_STATES.start);
const REVISION: u64 = 1;
const EXPECTED: SnapshotInfo = SnapshotInfo {
    generation: 3,
    created: [0, 0, 3, 0],
    revoked: [0; DOMAINS],
};

/// One exchange on the Key Service's management ingress; `None` if it failed.
pub trait Admin {
    fn call(&mut self, request: &[u8; kw::SIZE]) -> Option<[u8; kw::SIZE]>;
}

/// The control byte that init sends to the project service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Next {
    /// No key state was ever stored: make the keys and report back.
    Provision = 1,
    /// The key state is durable: projects may be written.
    Serve = 2,
    /// Refuse every request. Never answered by making new keys, which would
    /// silently abandon the projects sealed under the old ones.
    Unavailable = 3,
}

fn exchange(
    keys: &mut impl Admin,
    request: Option<[u8; kw::SIZE]>,
) -> Result<([u8; kw::SIZE], usize), KeyStatus> {
    let mut request = request.ok_or(KeyStatus::Invalid)?;
    let sent = kw::Header::decode(&request);
    let reply = keys.call(&request);
    clear_bytes(&mut request);
    let (sent, reply) = sent.zip(reply).ok_or(KeyStatus::Invalid)?;
    let header = kw::Header::decode(&reply).ok_or(KeyStatus::Invalid)?;
    if header.op != sent.op | kw::REPLY
        || header.index != sent.index
        || header.request != sent.request
    {
        return Err(KeyStatus::Invalid);
    }
    match KeyStatus::from_code(header.status) {
        KeyStatus::Ok => Ok((reply, usize::from(header.length))),
        error => Err(error),
    }
}

fn load<T: Transport>(store: &mut Client<T>, keys: &mut impl Admin) -> Result<(), KeyStatus> {
    let mut blob = [0; PERSISTENT_BLOB];
    let read = store
        .read(OBJECT, REVISION, PERSISTENT_BLOB, |offset, data| {
            blob[offset..offset + data.len()].copy_from_slice(data)
        })
        .map_err(|_| KeyStatus::Invalid)?;
    if read != PERSISTENT_BLOB {
        return Err(KeyStatus::Invalid);
    }
    let request = kw::restore_persistent_request(1, &OWNER, &SECRET, EXPECTED.generation, &blob);
    let (reply, length) = exchange(keys, request)?;
    let info = reply.get(kw::HEADER..kw::HEADER + length);
    match info.and_then(kw::decode_snapshot_info) {
        Some(EXPECTED) => Ok(()),
        _ => Err(KeyStatus::Invalid),
    }
}

/// The first step of every start. `None`: the Key Service has no random bytes yet, so ask
/// again later. The stored state is right then, and nothing changed.
pub fn restore<T: Transport>(store: &mut Client<T>, keys: &mut impl Admin) -> Option<Next> {
    Some(match store.stat(OBJECT) {
        // Revision 0: the object never existed, so it was not deleted either.
        Err((Status::NotFound, 0)) => Next::Provision,
        Ok(stat)
            if stat.revision == REVISION
                && stat.length == PERSISTENT_BLOB
                && &stat.name[..stat.name_length] == NAME =>
        {
            match load(store, keys) {
                Ok(()) => Next::Serve,
                Err(KeyStatus::NotReady) => return None,
                Err(_) => Next::Unavailable,
            }
        }
        _ => Next::Unavailable,
    })
}

fn save<T: Transport>(store: &mut Client<T>, keys: &mut impl Admin) -> Option<()> {
    let request = kw::export_persistent_request(2, &OWNER, &SECRET);
    let (reply, length) = exchange(keys, request).ok()?;
    if length != kw::EXPORT_PERSISTENT_REPLY {
        return None;
    }
    let (blob, info) = reply[kw::HEADER..kw::HEADER + length].split_at(PERSISTENT_BLOB);
    if kw::decode_snapshot_info(info)? != EXPECTED {
        return None;
    }
    let (revision, _) = store
        .write(OBJECT, 0, NAME, PERSISTENT_BLOB, |offset, out| {
            out.copy_from_slice(&blob[offset..offset + out.len()])
        })
        .ok()?;
    (revision == REVISION).then_some(())
}

/// After `Provision`, once the project service reported its three keys. An
/// unconfirmed commit is `Unavailable` now; the next start finds out whether
/// it reached the disk.
pub fn commit<T: Transport>(store: &mut Client<T>, keys: &mut impl Admin) -> Next {
    save(store, keys).map_or(Next::Unavailable, |()| Next::Serve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyring_core::{EntropySource, Service as Keys};
    use std::{vec, vec::Vec};
    use volume_core::{
        service::Service as Volume, table, wire as vw, Disk, SECTOR, VOLUME_SECTORS,
    };

    struct Memory(Vec<[u8; SECTOR]>);
    impl Disk for Memory {
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Status> {
            *out = self.0[sector as usize];
            Ok(())
        }
        fn write(&mut self, sector: u64, data: &[u8; SECTOR]) -> Result<(), Status> {
            self.0[sector as usize] = *data;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Status> {
            Ok(())
        }
    }
    struct Noise(u8);
    impl EntropySource for Noise {
        fn read(&mut self, out: &mut [u8]) -> Result<(), KeyStatus> {
            for byte in out {
                self.0 = self.0.wrapping_mul(29).wrapping_add(71);
                *byte = self.0;
            }
            Ok(())
        }
    }
    /// The volume service as init reaches it: its second domain.
    struct Store(Volume, Memory);
    impl Transport for Store {
        fn call(&mut self, request: &[u8; vw::SIZE]) -> Result<[u8; vw::SIZE], Status> {
            Ok(self.0.handle(1, request, &mut self.1))
        }
    }
    struct Manager(Keys, bool);
    impl Admin for Manager {
        fn call(&mut self, request: &[u8; kw::SIZE]) -> Option<[u8; kw::SIZE]> {
            let header = kw::Header::decode(request).unwrap();
            let body = &request[kw::HEADER..kw::HEADER + usize::from(header.length)];
            let reply = kw::dispatch_management(&mut self.0, &mut Noise(9), &header, body);
            self.1.then_some(reply)
        }
    }
    fn store() -> Client<Store> {
        let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS as usize]);
        table::write_format_marker(&mut disk).unwrap();
        let volume = Volume::new(1, table::Table::EMPTY, false);
        Client::new(Store(volume, disk), 1, 1)
    }
    fn keys(made: usize) -> Manager {
        let mut keys = Keys::new();
        keys.start(&mut Noise(made as u8)).unwrap();
        for index in 0..made {
            assert_eq!(keys.generate(2, &mut Noise(index as u8)), Ok(index as u8));
        }
        Manager(keys, true)
    }
    fn put(store: &mut Client<Store>, expected: u64, bytes: &[u8]) {
        store
            .write(OBJECT, expected, NAME, bytes.len(), |at, out| {
                out.copy_from_slice(&bytes[at..at + out.len()])
            })
            .unwrap();
    }

    #[test]
    fn a_new_key_service_gets_the_stored_keys_back() {
        let mut store = store();
        let mut first = keys(3);
        assert_eq!(restore(&mut store, &mut first), Some(Next::Provision));
        assert_eq!(commit(&mut store, &mut first), Next::Serve);
        for _ in 0..2 {
            let mut later = keys(0);
            assert_eq!(restore(&mut store, &mut later), Some(Next::Serve));
            assert_eq!(later.0.snapshot_info(), EXPECTED);
        }
        // A second commit cannot replace the stored state.
        assert_eq!(commit(&mut store, &mut first), Next::Unavailable);
        assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Serve));
    }

    #[test]
    fn only_the_complete_key_set_is_stored() {
        for made in [0, 2, 4] {
            let mut store = store();
            assert_eq!(commit(&mut store, &mut keys(made)), Next::Unavailable);
            assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Provision));
        }
    }

    #[test]
    fn a_wrong_state_is_refused_and_never_replaced() {
        // Wrong bytes, a wrong length, and a genuine state with too few keys.
        let mut early = keys(2);
        let request = kw::export_persistent_request(2, &OWNER, &SECRET);
        let (reply, _) = exchange(&mut early, request).unwrap();
        let early = &reply[kw::HEADER..kw::HEADER + PERSISTENT_BLOB];
        for bytes in [&[7; PERSISTENT_BLOB][..], &[7; 16], early] {
            let mut store = store();
            put(&mut store, 0, bytes);
            assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Unavailable));
        }
        // What a later release wrote stays as it is, whatever its length.
        let mut newer = [7; PERSISTENT_BLOB + 8];
        newer[..PERSISTENT_BLOB].copy_from_slice(early);
        newer[8] += 1;
        for bytes in [&newer[..PERSISTENT_BLOB], &newer] {
            let mut store = store();
            put(&mut store, 0, bytes);
            let before = store.stat(OBJECT).unwrap();
            assert!(keyring_core::persistent::is_newer(bytes));
            assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Unavailable));
            assert_eq!(commit(&mut store, &mut keys(3)), Next::Unavailable);
            assert_eq!(store.stat(OBJECT).unwrap(), before);
        }
        // Rewritten, deleted, and a Key Service that does not answer.
        let mut store = store();
        assert_eq!(commit(&mut store, &mut keys(3)), Next::Serve);
        // Without random bytes yet: ask again, and the same state is accepted then.
        let mut late = Manager(Keys::new(), true);
        assert_eq!(restore(&mut store, &mut late), None);
        late.0.start(&mut Noise(3)).unwrap();
        assert_eq!(restore(&mut store, &mut late), Some(Next::Serve));
        let mut silent = keys(0);
        silent.1 = false;
        assert_eq!(restore(&mut store, &mut silent), Some(Next::Unavailable));
        put(&mut store, 1, &[7; PERSISTENT_BLOB]);
        assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Unavailable));
        store.delete(OBJECT, 2).unwrap();
        assert_eq!(restore(&mut store, &mut keys(0)), Some(Next::Unavailable));
    }
}
