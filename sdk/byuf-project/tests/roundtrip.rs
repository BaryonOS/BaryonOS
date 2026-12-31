//! Real KEY1 and v7 handlers. Only transport, entropy source and disk are host fixtures.
mod common;
use baryon_format::Error as Format;
use byuf_project::{Error, Part, Parts, RecoveryGrant};
use common::{broker, document, random, Host, Memory, Noise};
use keyring_core::Service as Keys;
use nieuw_os_document_session::{volume::Error as VolumeError, SaveOutcome};
use std::{cell::RefCell, rc::Rc};
use volume_core::{
    service::Service,
    table::{self, Table},
    upload, wire, Status, MAX_LENGTH, SECTOR, VOLUME_SECTORS,
};

fn project(markdown: &[u8]) -> Parts<'_> {
    Parts {
        markdown,
        png: PNG,
        index: b"orchard\t1\n",
    }
}
const PNG: &[u8] = include_bytes!("pixel.png");

fn fixture() -> common::Shared {
    let mut disk = Memory(vec![[0; SECTOR]; VOLUME_SECTORS as usize], None);
    table::write_format_marker(&mut disk).unwrap();
    let mut keys = Keys::new();
    keys.start(&mut Noise).unwrap();
    for i in 0..4 {
        assert_eq!(keys.generate(0, &mut Noise), Ok(i));
    }
    Rc::new(RefCell::new(Host {
        keys,
        volume: Service::new(17, Table::EMPTY, false),
        disk,
        unsealed: Vec::new(),
        unseal_limit: usize::MAX,
        break_token: false,
        lose_commit_reply: false,
        stop: None,
        ticks: 0,
        tick: 2,
    }))
}

fn roundtrip() {
    let host = fixture();
    let buffers = || std::array::from_fn(|_| vec![0; MAX_LENGTH]);
    let text = b"# Orchard report\n";
    {
        let mut mem = buffers();
        let mut doc = document(&host, &mut mem);
        let mut user = broker(&host, Some(0), Some(2));
        let mut rng = random(&host, 1);
        let note = || Parts {
            png: &[],
            ..project(b"Draft")
        };
        assert_eq!(
            user.create(
                &mut doc,
                "This title is far too long to save",
                note(),
                &mut rng
            ),
            Err(Error::InvalidPart)
        );
        assert!(doc.draft().is_none());
        let mut other_mem = buffers();
        let mut other = document(&host, &mut other_mem);
        other.create_available(3, b"busy").unwrap();
        other.begin_save().unwrap();
        assert_eq!(
            user.create(&mut doc, "Orchard", note(), &mut rng),
            Err(Error::Volume(VolumeError::Service(Status::Busy)))
        );
        assert!(!doc.is_uncertain());
        assert!(doc.draft().is_none());
        other.cancel_save().unwrap();
        assert_eq!(
            user.create(&mut doc, "Orchard", note(), &mut rng),
            Ok(SaveOutcome::Saved { revision: 1 })
        );
        assert_eq!(doc.draft().unwrap().name, b"protected-0.byuf");
        assert_eq!(user.name(&mut doc).unwrap(), "Orchard.byuf");
        assert_eq!(&doc.draft().unwrap().contents[..4], b"BYUF");
        assert_eq!(
            user.with_part(&mut doc, Part::Png, |_| ()),
            Err(Error::Format(Format::Missing))
        );
        user.with_part(&mut doc, Part::Markdown, |x| assert_eq!(x, b"Draft"))
            .unwrap();
        assert!(user
            .create(&mut doc, "Orchard.byuf", note(), &mut rng)
            .is_err());
        let original = doc.draft().unwrap().contents.to_vec();
        let mut large = vec![0; 64896];
        large[..PNG.len()].copy_from_slice(PNG);
        let oversize = Parts {
            png: &large,
            ..project(b"Too large")
        };
        assert_eq!(
            user.save(&mut doc, None, oversize, &mut rng),
            Err(Error::Format(Format::TooLarge))
        );
        assert_eq!(doc.draft().unwrap().contents, original);
        assert!(!doc.is_dirty());
        assert_eq!(
            user.save(&mut doc, None, project(text), &mut rng),
            Ok(SaveOutcome::Saved { revision: 2 })
        );
        assert_eq!(
            user.save(&mut doc, None, note(), &mut rng),
            Err(Error::Format(Format::Missing))
        );
        assert!(!doc.is_dirty());
        let sealed = doc.draft().unwrap().contents;
        assert_eq!(&sealed[..4], b"BYUF");
        assert!(sealed.len() <= 64896);
        assert!(!sealed.windows(text.len()).any(|x| x == text));
        user.lock().unwrap();
        assert_eq!(
            user.search(&mut doc, "orchard"),
            Err(Error::Format(Format::Locked))
        );
    }
    // Reconstruct both services, without retaining any client or document state.
    {
        let mut h = host.borrow_mut();
        let mut table = Table::EMPTY;
        table::recover(&mut h.disk, &mut table).unwrap();
        h.volume = Service::new(17, table, false);
        let mut secret = [0; keyring_core::SECRET_BYTES];
        let mut blob = [0; keyring_core::RECOVERY_BLOB];
        h.keys
            .export_recovery(&mut Noise, &mut secret, &mut blob)
            .unwrap();
        h.keys = Keys::new();
        h.keys.start(&mut Noise).unwrap();
        h.keys.restore(&secret, &blob, &mut Noise).unwrap();
        h.unsealed.clear();
    }
    let mut mem = buffers();
    let mut doc = document(&host, &mut mem);
    let mut search = broker(&host, None, Some(2));
    assert_eq!(
        search.open(&mut doc, 1),
        Err(Error::Format(Format::Authorization))
    );
    assert!(doc.draft().is_none());
    search.open(&mut doc, 0).unwrap();
    assert!(search.search(&mut doc, "orchard").unwrap());
    assert!(!search.search(&mut doc, "orch").unwrap());
    assert!(search
        .with_part(&mut doc, Part::Markdown, |_| panic!())
        .is_err());
    assert!(host.borrow().unsealed.contains(&2));
    assert!(!host.borrow().unsealed.contains(&0));
    let mut wrong = broker(&host, Some(3), None);
    assert!(wrong
        .with_part(&mut doc, Part::Markdown, |_| panic!())
        .is_err());
    let mut reader = broker(&host, Some(0), None);
    assert!(reader.search(&mut doc, "orchard").is_err());
    for (id, name, part, expected) in [
        (1, b"note.md".as_slice(), Part::Markdown, text.as_slice()),
        (2, b"image.png", Part::Png, PNG),
    ] {
        let mut mem = buffers();
        let mut dest = document(&host, &mut mem);
        reader.export(&mut doc, part, &mut dest, id, name).unwrap();
        dest.release().unwrap();
        dest.open(id).unwrap();
        assert_eq!(dest.draft().unwrap().contents, expected);
        assert!(reader.export(&mut doc, part, &mut dest, id, name).is_err());
    }
    let mut editor = broker(&host, Some(0), Some(2));
    let mut rng = random(&host, 1);
    let confirmed = doc.draft().unwrap().contents.to_vec();
    host.borrow_mut().break_token = true;
    assert!(editor
        .save(&mut doc, None, project(b"discard"), &mut rng)
        .is_err());
    host.borrow_mut().break_token = false;
    assert!(!doc.is_dirty());
    assert_eq!(doc.draft().unwrap().contents, confirmed);
    let mut fresh = buffers();
    let mut check = document(&host, &mut fresh);
    editor.open(&mut check, 0).unwrap();
    editor
        .with_part(&mut check, Part::Markdown, |x| assert_eq!(x, text))
        .unwrap();
    // A corrupted token closes the channel. Retry only on an authorised channel.
    assert!(doc.is_closed());
    assert_eq!(host.borrow_mut().volume.detach(1), 1);
    let mut other_mem = buffers();
    let mut other = document(&host, &mut other_mem);
    other.create_available(3, b"busy").unwrap();
    other.begin_save().unwrap();
    let mut active_mem = buffers();
    let mut doc = document(&host, &mut active_mem);
    editor.open(&mut doc, 0).unwrap();
    assert_eq!(
        editor.save(&mut doc, None, project(b"retained"), &mut rng),
        Err(Error::Volume(VolumeError::Service(Status::Busy)))
    );
    assert_eq!(doc.draft().unwrap().contents, confirmed);
    assert!(!doc.is_dirty());
    other.cancel_save().unwrap();
    assert_eq!(
        editor.save(&mut doc, None, project(b"retained"), &mut rng),
        Ok(SaveOutcome::Saved { revision: 3 })
    );
    editor
        .with_part(&mut doc, Part::Markdown, |x| assert_eq!(x, b"retained"))
        .unwrap();
    host.borrow_mut().lose_commit_reply = true;
    assert!(editor
        .save(&mut doc, None, project(b"pending"), &mut rng)
        .is_err());
    assert!(doc.is_uncertain());
    let pending = doc.draft().unwrap().contents.to_vec();
    assert!(pending.starts_with(b"BYUF"));
    assert!(editor
        .save(&mut doc, None, project(b"later"), &mut rng)
        .is_err());
    assert_eq!(doc.draft().unwrap().contents, pending);
    host.borrow_mut().lose_commit_reply = false;
    check.release().unwrap();
    editor.open(&mut check, 0).unwrap();
    editor
        .with_part(&mut check, Part::Markdown, |x| assert_eq!(x, b"pending"))
        .unwrap();
    // Revisions 1 to 4 are Draft (no image), text, retained and pending.
    // A grant for another object, version or current revision changes nothing.
    // Neither does a missing key grant or failed entropy.
    let grant = |current, version| RecoveryGrant {
        object: 0,
        current,
        version,
    };
    let pending = check.draft().unwrap().contents.to_vec();
    for (object, current, version) in [
        (1, 4, 2),
        (0, 3, 2),
        (0, 5, 2),
        (0, 4, 0),
        (0, 4, 1),
        (0, 4, 4),
        (0, 4, u64::MAX),
    ] {
        let wrong = RecoveryGrant {
            object,
            current,
            version,
        };
        assert!(editor.restore(&mut check, wrong, None, &mut rng).is_err());
    }
    for (content, search) in [(Some(0), None), (None, Some(2)), (Some(3), Some(2))] {
        assert_eq!(
            broker(&host, content, search).restore(&mut check, grant(4, 2), None, &mut rng),
            Err(Error::Format(Format::Authorization))
        );
    }
    assert_eq!(
        editor.restore(&mut check, grant(4, 2), None, &mut |_| Err(Format::Locked)),
        Err(Error::Format(Format::Locked))
    );
    assert!(!check.is_dirty());
    assert_eq!(check.draft().unwrap().contents, pending);
    // The approved revision 2 becomes revision 5 and opens in a new session.
    assert_eq!(
        editor.restore(&mut check, grant(4, 2), None, &mut rng),
        Ok(SaveOutcome::Saved { revision: 5 })
    );
    let mut later_mem = buffers();
    let mut later = document(&host, &mut later_mem);
    editor.open(&mut later, 0).unwrap();
    for (part, expected) in [(Part::Markdown, text.as_slice()), (Part::Png, PNG)] {
        editor
            .with_part(&mut later, part, |x| assert_eq!(x, expected))
            .unwrap();
    }
    assert!(editor.search(&mut later, "orchard").unwrap());
    // The replaced version is kept and can be restored too.
    assert_eq!(
        editor.restore(&mut later, grant(5, 4), None, &mut rng),
        Ok(SaveOutcome::Saved { revision: 6 })
    );
    editor
        .with_part(&mut later, Part::Markdown, |x| assert_eq!(x, b"pending"))
        .unwrap();
    // The other session is stale now and cannot restore over the newer revision.
    assert_eq!(
        editor.restore(&mut check, grant(5, 4), None, &mut rng),
        Err(Error::Volume(VolumeError::Conflict))
    );
    // The volume's own RESTORE copies bytes that are bound to another revision.
    // The document session refuses it, but another volume client could do it.
    assert_eq!(
        later.restore_history(6, 1),
        Err(VolumeError::ProtectedProject)
    );
    let mut raw = wire::Header::new(wire::RESTORE, 1 << 40, 17, 0);
    raw.revision = 6;
    raw.aux = 1;
    {
        let host = &mut *host.borrow_mut();
        let body = upload::wrap(wire::encode(&raw, &[]), 0);
        let reply = host.volume.handle_for(0, 1, &body, &mut host.disk);
        let reply = wire::header(&reply);
        assert_eq!((reply.status, reply.revision), (0, 7));
    }
    assert!(editor.open(&mut check, 0).is_err());
    later.release().unwrap();
    later.open(0).unwrap();
    // The broker recovers from that unreadable current version.
    assert_eq!(
        editor.restore(&mut later, grant(7, 6), None, &mut rng),
        Ok(SaveOutcome::Saved { revision: 8 })
    );
    editor
        .with_part(&mut later, Part::Markdown, |x| assert_eq!(x, b"pending"))
        .unwrap();
    check.release().unwrap();
    editor.open(&mut check, 0).unwrap();
    host.borrow_mut().keys = Keys::new();
    assert!(editor.search(&mut check, "orchard").is_err());
    assert!(editor
        .with_part(&mut check, Part::Markdown, |_| panic!())
        .is_err());
}

#[test]
fn key1_v7_lock_recovery_search_export_and_token_rejection() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(roundtrip)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn checked_parts_are_reused() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let host = fixture();
            let mut mem = std::array::from_fn(|_| vec![0; MAX_LENGTH]);
            let mut doc = document(&host, &mut mem);
            let mut user = broker(&host, Some(0), Some(2));
            let mut rng = random(&host, 1);
            let text = vec![b'a'; 48000];
            user.create(&mut doc, "Orchard", project(&text), &mut rng)
                .unwrap();
            host.borrow_mut().unsealed.clear();
            user.save(&mut doc, None, project(b"Newer"), &mut rng)
                .unwrap();
            let saved = std::mem::take(&mut host.borrow_mut().unsealed);
            user.restore(
                &mut doc,
                RecoveryGrant {
                    object: 0,
                    current: 2,
                    version: 1,
                },
                None,
                &mut rng,
            )
            .unwrap();
            let restored = std::mem::take(&mut host.borrow_mut().unsealed);
            // Each revision has one directory and four parts. Authenticate the
            // old revision once and seal the new revision once in either case.
            assert_eq!(saved.len(), 10);
            user.with_part(&mut doc, Part::Markdown, |x| assert_eq!(x, text))
                .unwrap();
            assert_eq!(saved, restored);
        })
        .unwrap()
        .join()
        .unwrap();
}
