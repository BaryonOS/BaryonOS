//! Startup words, init control, and the probe against the real service.
#[path = "../../../byuf-project/tests/common/mod.rs"]
mod common;
use byuf_service::{
    wire::{op, Header, Status, HEADER, TAG},
    Service,
};
use capability_core::{Engine, Error, Message, SEND};
use common::{broker, document_in, Host, Memory, Noise, Port, Shared};
use keyring_core::{EntropySource, Service as Keys};
use nieuw_os_project_service::{
    command, peer_gone,
    probe::{self, Link},
    refuse, Command, Config, CONTROL,
};
use nieuw_os_sdk_runtime::Received;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};
use volume_core::{
    service::Service as VolumeService,
    table::{self, Table},
    MAX_LENGTH, PROJECT_DOMAIN, SECTOR, VOLUME_SECTORS_V5,
};

const FILES: u64 = 7;

fn words() -> BTreeMap<u64, u64> {
    let mut words: BTreeMap<u64, u64> = [56, 64, 88, 96, 104, 112, 120, 128, 136, 144]
        .into_iter()
        .map(|at| (at, (1 << 32) | at))
        .collect();
    words.extend([
        (0, 2),
        (32, 17),
        (152, FILES),
        (168, 1),
        (176, 3),
        (184, 4),
        (192, 1),
    ]);
    words
}
fn read(words: &BTreeMap<u64, u64>) -> Option<Config> {
    Config::read(|at| words.get(&at).copied().unwrap_or(0))
}
fn received(sender: u64, tag: u64, payload: &[u8]) -> Received {
    let mut m = Message::new();
    m.sender_pid = sender;
    m.tag = tag;
    m.len = payload.len() as u32;
    m.data[..payload.len()].copy_from_slice(payload);
    Received::from_bytes(m.encode(), payload.len() as u64).unwrap()
}

#[test]
fn every_startup_word_is_required_except_the_shell() {
    let all = words();
    let c = read(&all).unwrap();
    assert_eq!((c.key_domain, c.epoch), (2, 1));
    assert!(c.shell.is_none());
    for at in all.keys() {
        let mut w = all.clone();
        w.remove(at);
        assert!(read(&w).is_none(), "word {at}");
    }
    let shell = [(80, (1 << 32) | 80), (160, 9)];
    for present in 1..4 {
        let mut w = all.clone();
        w.extend((0..2).filter(|i| present & (1 << i) != 0).map(|i| shell[i]));
        assert_eq!(read(&w).is_some(), present == 3, "shell words {present}");
    }
    // System key domains, a long epoch, a shared handle and a shared process.
    for (at, value) in [
        (0, 0),
        (0, 1),
        (0, 3),
        (0, 4),
        (192, 1 << 32),
        (64, (1 << 32) | 56),
        (152, 3),
    ] {
        let mut w = all.clone();
        w.insert(at, value);
        assert!(read(&w).is_none(), "word {at} = {value}");
    }
}

#[test]
fn an_ended_peer_is_told_apart_from_a_broken_service() {
    const SERVICE: u64 = 1;
    let gone = |e: Error| peer_gone(nieuw_os_sdk_runtime::Error::Kernel(e.code() as i16));
    for (full, exits) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut e = Engine::new();
        e.register(SERVICE).unwrap();
        e.register(FILES).unwrap();
        let theirs = e.create_endpoint(FILES).unwrap();
        let send = e.bootstrap_delegate(FILES, theirs, SERVICE, SEND).unwrap();
        while full && e.send(SERVICE, send, &Message::new()).is_ok() {}
        if full {
            let again = e.send(SERVICE, send, &Message::new()).unwrap_err();
            assert_eq!((again, gone(again)), (Error::Again, false));
        }
        if exits {
            e.exit(FILES).unwrap();
        } else {
            e.close(FILES, theirs).unwrap();
        }
        assert!(gone(e.send(SERVICE, send, &Message::new()).unwrap_err()));
        // The service's own mistakes still end it.
        assert!(!gone(
            e.send(SERVICE, send + 1, &Message::new()).unwrap_err()
        ));
    }
}

#[test]
fn only_init_controls_the_service() {
    let of = |sender, tag, payload: &[u8], generated| {
        command(&received(sender, tag, payload), 1, generated)
    };
    assert_eq!(of(1, CONTROL, &[1], false), Some(Command::Generate));
    assert_eq!(of(1, CONTROL, &[1], true), None);
    assert_eq!(of(1, CONTROL, &[2], true), Some(Command::Serve));
    assert_eq!(of(1, CONTROL, &[3], false), Some(Command::Refuse));
    for (sender, tag, payload) in [
        (FILES, CONTROL, &[2][..]),
        (1, TAG, &[2]),
        (1, CONTROL, &[]),
        (1, CONTROL, &[0]),
        (1, CONTROL, &[4]),
        (1, CONTROL, &[2, 0]),
    ] {
        assert_eq!(of(sender, tag, payload, false), None);
    }
}

#[test]
fn without_keys_every_request_is_refused() {
    let open = Header {
        op: op::OPEN,
        request: 5,
        object: 1,
        ..Header::default()
    }
    .encode();
    let reply = refuse(&received(FILES, TAG, &open), FILES).unwrap();
    let m = Message::decode(reply.as_bytes()).unwrap();
    assert_eq!(m.len as usize, HEADER);
    let (h, _) = Header::decode(&m.data[..HEADER]).unwrap();
    assert_eq!(
        (h.op, h.request, h.status),
        (op::OPEN, 5, Status::Unavailable as u8)
    );
    assert!(refuse(&received(8, TAG, &open), FILES).is_none());
    assert!(refuse(&received(FILES, CONTROL, &open), FILES).is_none());
    assert!(refuse(&received(FILES, TAG, &open[1..]), FILES).is_none());
}

/// The service process after init reported unusable keys.
struct Refusing;
impl Link for Refusing {
    fn call(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let out = refuse(&received(FILES, TAG, frame), FILES)?;
        let m = Message::decode(out.as_bytes()).unwrap();
        Some(m.data[..m.len as usize].to_vec())
    }
    fn report(&mut self, _: u64, _: u64) {
        panic!("a refused probe has no revision");
    }
}
#[test]
fn the_probe_reports_unavailable_projects() {
    assert_eq!(probe::run(&mut Refusing), Ok(probe::UNAVAILABLE));
}

struct Direct<'a> {
    service: Service<'a, Port, Port>,
    words: BTreeMap<u64, u64>,
    /// Lose power before this request number.
    cut: usize,
}
impl Link for Direct<'_> {
    fn call(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        self.cut = self.cut.checked_sub(1)?;
        let mut rng = |out: &mut [u8]| Noise.read(out).map_err(|_| baryon_format::Error::Locked);
        let out = self
            .service
            .handle(&received(FILES, TAG, frame), &mut rng)?;
        let m = Message::decode(out.as_bytes()).unwrap();
        Some(m.data[..m.len as usize].to_vec())
    }
    fn report(&mut self, word: u64, value: u64) {
        self.words.insert(word, value);
    }
}
/// A new service process on the stored volume and keys.
fn boot(host: &Shared, cut: usize) -> (Result<u64, u64>, [u64; 2]) {
    let mut mem: [Vec<u8>; 3] = std::array::from_fn(|_| vec![0; MAX_LENGTH]);
    let keys = broker(host, Some(0), Some(2));
    let mut link = Direct {
        service: Service::new(
            FILES,
            0,
            1,
            true,
            keys,
            document_in(host, &mut mem, PROJECT_DOMAIN),
        ),
        words: BTreeMap::new(),
        cut,
    };
    let result = probe::run(&mut link);
    let word = |at| link.words.get(&at).copied().unwrap_or(0);
    (result, [word(probe::FOUND), word(probe::SAVED)])
}

#[test]
fn the_probe_continues_after_every_restart_and_power_cut() {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS_V5 as usize], None);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..3 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    let host: Shared = Rc::new(RefCell::new(Host {
        keys,
        volume: VolumeService::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        unseal_limit: usize::MAX,
        break_token: false,
        lose_commit_reply: false,
        stop: None,
        ticks: 0,
        tick: 2,
    }));
    assert_eq!(boot(&host, usize::MAX), (Ok(probe::PASSED), [0, 3]));
    assert_eq!(boot(&host, usize::MAX), (Ok(probe::PASSED), [3, 5]));
    let revision = || host.borrow().volume.table().entries[probe::OBJECT as usize].revision;
    let mut reached = BTreeSet::new();
    for cut in 0.. {
        let stored = revision();
        let (result, [found, _]) = boot(&host, cut);
        assert!(cut == 0 || found == stored, "cut {cut}: {found}");
        reached.insert(revision() - stored);
        if result.is_ok() {
            break;
        }
        assert!(cut < 1000, "{result:?}");
    }
    // Cut before the text was saved, between the text and the name, and after both.
    assert_eq!(reached, BTreeSet::from([0, 1, 2]));
    assert_ne!(probe::text(3), probe::text(4));
}
