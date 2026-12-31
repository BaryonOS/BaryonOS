//! Documents from number 48, and their unsaved text in the second row of places (#1658).
use super::*;
use nieuw_os_document_session::volume::Listing;
use volume_core::FIRST_MORE;

const ALL: Listing<'static> = Listing::Documents(ListFilter::All);
const SECOND_ROW: u64 = KEPT.start + PER_DOMAIN as u64;

fn numbers(files: &mut Files, listing: Listing<'_>) -> Vec<u64> {
    let (mut all, mut from) = (Vec::new(), 0);
    while from != wire::LIST_END {
        let page = files.page(listing, from).unwrap();
        all.extend(page.entries().iter().map(|entry| entry.object));
        from = page.next;
    }
    all
}

fn add(files: &mut Files, text: &[u8]) -> u64 {
    let object = files.free_document().unwrap().unwrap();
    files.create_available(object, b"Letter").unwrap();
    type_over(files, text);
    object
}

/// The first row full, and `more` documents behind it.
fn filled(more: u64) -> Image {
    let host = Host::on(Image::new());
    let mut files = files(&host);
    for n in 0..PER_DOMAIN as u64 + more {
        add(&mut files, format!("text {n}").as_bytes());
        files.save().unwrap();
    }
    let image = host.borrow().disk.durable.clone();
    image
}

fn head(version: u32, object: u32, revision: u64) -> Vec<u8> {
    let mut head = b"KEPTTEXT".to_vec();
    head.extend(version.to_le_bytes());
    head.extend(object.to_le_bytes());
    head.extend(revision.to_le_bytes());
    head
}

fn restart(host: &Rc<RefCell<Host>>) -> Rc<RefCell<Host>> {
    let image = host.borrow().disk.durable.clone();
    Host::on(image)
}

#[test]
fn documents_go_on_behind_the_reserved_numbers() {
    let host = Host::on(filled(12));
    let mut run = files(&host);
    let expected: Vec<u64> = (0..8).chain(48..60).collect();
    assert_eq!(numbers(&mut run, ALL), expected);
    assert_eq!(
        numbers(&mut run, Listing::Search(ListFilter::All, b"text 1")),
        [1, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59]
    );
    run.open(55).unwrap();
    assert_eq!(run.draft().unwrap().contents, b"text 15");
    type_over(&mut run, b"changed");
    run.save().unwrap();
    let revision = run.volume_stat(50);
    run.delete_closed(50, revision).unwrap();
    assert_eq!(numbers(&mut run, Listing::Deleted), [50]);
    // One that can come back keeps its number.
    assert_eq!(run.free_document(), Ok(Some(60)));
    // The list of eight is what it was.
    let mut rows = [wire::ListEntry::EMPTY; PER_DOMAIN];
    assert_eq!(run.list(&mut rows), Ok(8));
}

#[test]
fn a_volume_of_the_older_size_has_eight_documents() {
    let host = older_format();
    let mut run = files(&host);
    for n in 0..8 {
        assert_eq!(add(&mut run, b"x"), n);
        run.save().unwrap();
    }
    assert_eq!(run.free_document(), Ok(None));
    assert_eq!(numbers(&mut run, ALL).len(), 8);
}

/// As the test of the same name for the first row: every write and flush.
#[test]
fn a_power_cut_leaves_the_document_and_whole_text() {
    let start = filled(1);
    let long: Vec<u8> = (0..6000).map(|n| b'a' + (n % 23) as u8).collect();
    let mut cut = 0;
    let mut seen = [0; 3];
    loop {
        let host = Host::on(start.clone());
        let mut run = files(&host);
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        let done = (|| {
            run.open(48)?;
            run.replace_contents(b"short")?;
            keep(&mut run)?;
            run.replace_contents(&long)?;
            keep(&mut run)?;
            run.save()?;
            keep(&mut run)
        })()
        .is_ok();
        let image = host.borrow().disk.after(|_| true, None);
        let mut next = files(&Host::on(image));
        let offered = next.find_kept().unwrap().is_some();
        next.open(48).unwrap();
        let stored = next.draft().unwrap().contents.to_vec();
        if offered {
            assert_eq!(stored, b"text 8");
            let kept = next.kept().unwrap();
            assert!(!kept.missing && !kept.changed);
            next.restore_kept().unwrap();
            let text = next.draft().unwrap();
            assert_eq!(text.object, 48);
            assert!(text.contents == b"short" || text.contents == long);
            seen[0] += 1;
        } else if stored == b"text 8" {
            seen[1] += 1;
        } else {
            assert_eq!(stored, long);
            // A copy of what was saved is removed without a question.
            assert_eq!(next.can_keep(48), Ok(()));
            seen[2] += 1;
        }
        if done {
            break;
        }
        cut += 1;
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
}

/// Condition 3 of the decision on #1658: else a new document gets the text of an old one.
#[test]
fn a_number_that_unsaved_text_names_is_not_free() {
    let host = Host::on(filled(0));
    let mut run = files(&host);
    assert_eq!(add(&mut run, b"never saved"), 48);
    keep(&mut run).unwrap();
    let host = restart(&host);
    let mut next = files(&host);
    assert_eq!(next.free_document(), Ok(Some(49)));
    // Both numbers that a commit can add now belong to such a text.
    let both = restart(&host);
    put(&both, SECOND_ROW + 1, &head(1, 49, 0));
    assert_eq!(files(&both).free_document(), Err(Error::Conflict));
    // The person who takes the text back gets its number.
    next.find_kept().unwrap().unwrap();
    assert!(next.kept().unwrap().missing);
    next.restore_kept().unwrap();
    assert_eq!(next.draft().unwrap().object, 48);
    assert_eq!(next.draft().unwrap().contents, b"never saved");

    // The same for the first row.
    let host = Host::on(three_versions());
    let mut run = files(&host);
    assert_eq!(add(&mut run, b"never saved"), 1);
    keep(&mut run).unwrap();
    assert_eq!(files(&restart(&host)).free_document(), Ok(Some(2)));
    // The place in the first row tells the number by itself.
    let host = restart(&host);
    host.borrow_mut().unread = Some(KEPT.start + 2);
    assert_eq!(files(&host).free_document(), Ok(Some(3)));
}

#[test]
fn text_with_an_unknown_head_is_offered_and_never_removed_unasked() {
    let known = head(1, 48, 1);
    let mut other_mark = known.clone();
    other_mark[0] ^= 1;
    for start in [
        head(2, 48, 1),
        other_mark,
        head(1, 47, 1),
        head(1, 7, 1),
        head(1, 1 << 16, 1),
        known[..23].to_vec(),
        Vec::from(b"a"),
    ] {
        let host = Host::on(filled(1));
        let text = [&start[..], if start.len() < 24 { b"" } else { b"text 8" }].concat();
        put(&host, SECOND_ROW + 3, &text);
        for _ in 0..2 {
            let mut next = files(&restart(&host));
            assert!(next.find_kept().unwrap().is_some());
            assert!(next.kept().unwrap().missing);
        }
        let mut next = files(&host);
        assert_eq!(next.free_document(), Ok(Some(49)));
        next.find_kept().unwrap().unwrap();
        next.restore_kept().unwrap();
        assert_eq!(next.draft().unwrap().object, 49);
        assert_eq!(next.draft().unwrap().contents, text);
    }
    // With the known head the same text is the stored document.
    let host = Host::on(filled(1));
    put(&host, SECOND_ROW + 3, &[&known[..], b"text 8"].concat());
    let mut next = files(&host);
    let kept = next.find_kept().unwrap();
    assert!(kept.is_some(), "another name");
}

#[test]
fn two_texts_of_one_document_are_both_offered() {
    let host = Host::on(filled(1));
    let revision = files(&host).volume_stat(48);
    put(&host, 41, &[&head(1, 48, revision)[..], b"one"].concat());
    put(
        &host,
        46,
        &[&head(1, 48, revision - 1)[..], b"two"].concat(),
    );
    let mut next = files(&host);
    next.open(48).unwrap();
    type_over(&mut next, b"three");
    assert_eq!(next.can_keep(48), Err(Error::Conflict));
    assert_eq!(keep(&mut next), Err(Error::Conflict));
    next.discard_changes().unwrap();
    let mut offered = Vec::new();
    while next.find_kept().unwrap().is_some() {
        let changed = next.kept().unwrap().changed;
        next.restore_kept().unwrap();
        offered.push((changed, next.draft().unwrap().contents.to_vec()));
        next.discard_changes().unwrap();
        next.forget_kept().unwrap();
    }
    assert_eq!(offered, [(false, b"one".to_vec()), (true, b"two".to_vec())]);
}

#[test]
fn the_ninth_text_has_no_place_and_the_app_can_ask_first() {
    let host = Host::on(filled(9));
    for n in 0..8 {
        put(&host, SECOND_ROW + n, &head(1, 48 + n as u32, 1));
    }
    let mut run = files(&host);
    run.open(56).unwrap();
    assert_eq!(run.can_keep(56), Err(Error::Service(Status::Full)));
    type_over(&mut run, b"ninth");
    assert_eq!(keep(&mut run), Err(Error::Service(Status::Full)));
    // It can still be saved, and a document of the first row has its own place.
    run.save().unwrap();
    run.open(3).unwrap();
    assert_eq!(run.can_keep(3), Ok(()));
    // Place for one, and this session then keeps one document after another in it.
    run.find_kept().unwrap().unwrap();
    run.discard_kept().unwrap();
    for object in [56, 48] {
        run.open(object).unwrap();
        assert_eq!(run.can_keep(object), Ok(()));
        type_over(&mut run, b"again");
        keep(&mut run).unwrap();
        assert_eq!(run.can_keep(object), Ok(()));
        run.save().unwrap();
    }
}

/// Change a byte of each block on the disk that starts with a head for `object`.
fn damage(image: &mut Image, object: u32) {
    let start = head(1, object, 1);
    let mut found = 0;
    for bytes in image.values_mut().filter(|bytes| bytes.starts_with(&start)) {
        bytes[start.len()] ^= 1;
        found += 1;
    }
    assert!(found > 0);
}

#[test]
fn a_damaged_text_hides_no_other_and_can_be_removed() {
    let host = Host::on(filled(3));
    for (object, text) in [(48, b"one"), (49, b"two")] {
        let mut run = files(&host);
        run.open(object).unwrap();
        type_over(&mut run, text);
        keep(&mut run).unwrap();
    }
    let mut image = host.borrow().disk.durable.clone();
    damage(&mut image, 48);
    let host = Host::on(image);
    let mut run = files(&host);
    assert_eq!(run.free_document(), Ok(Some(51)));
    run.open(50).unwrap();
    assert_eq!(run.can_keep(50), Ok(()));
    type_over(&mut run, b"new");
    keep(&mut run).unwrap();
    run.discard_changes().unwrap();
    run.forget_kept().unwrap();
    run.find_kept().unwrap().unwrap();
    assert!(run.kept().unwrap().missing);
    assert_eq!(run.restore_kept(), Err(Error::Service(Status::Corrupt)));
    run.find_kept().unwrap().unwrap();
    run.restore_kept().unwrap();
    assert_eq!(run.draft().unwrap().contents, b"two");
    run.discard_changes().unwrap();
    run.forget_kept().unwrap();
    // The damaged one is asked about again, and then goes.
    run.find_kept().unwrap().unwrap();
    run.discard_kept().unwrap();
    assert_eq!(run.find_kept(), Ok(None));
}

/// As long as the document and with its name, so the rest of the text is compared too.
#[test]
fn a_text_with_a_damaged_end_hides_no_other() {
    let host = Host::on(filled(2));
    let mut run = files(&host);
    run.open(48).unwrap();
    type_over(&mut run, &[b'a'; 5000]);
    run.save().unwrap();
    let mut text = [b'a'; 5000];
    text[4500..4506].copy_from_slice(b"MARKER");
    type_over(&mut run, &text);
    keep(&mut run).unwrap();
    let mut second = files(&host);
    second.open(49).unwrap();
    type_over(&mut second, b"two");
    keep(&mut second).unwrap();
    let mut image = host.borrow().disk.durable.clone();
    let mut damaged = 0;
    for bytes in image.values_mut() {
        if let Some(at) = bytes.windows(6).position(|bytes| bytes == b"MARKER") {
            bytes[at] ^= 1;
            damaged += 1;
        }
    }
    assert_eq!(damaged, 1);
    let mut run = files(&Host::on(image));
    assert_eq!(run.find_kept().unwrap().unwrap().length, 5024);
    assert_eq!(find(&mut run).unwrap().text, b"two");
}

#[test]
fn a_page_that_cannot_be_read_hides_no_other_documents() {
    let start = filled(4);
    let layout = volume_core::page::Layout::of(SECTORS).unwrap();
    // Documents 0 to 4, and 45 to 49.
    let first = vec![5, 6, 7, 48, 49, 50, 51];
    let second = (0..8).chain([50, 51]).collect();
    for (page, left) in [(0, first), (9, second)] {
        let host = Host::on(start.clone());
        {
            let host = &mut *host.borrow_mut();
            (host.disk.broken).extend([false, true].map(|copy| layout.sector(page, copy)));
            *host.service = Service::new(EPOCH, Table::EMPTY, false);
            (host.service)
                .mount_large(&mut host.disk, SECTORS, [7; 16])
                .unwrap();
        }
        let mut run = files(&host);
        assert_eq!(numbers(&mut run, ALL), left, "page {page}");
        assert_eq!(run.free_document(), Ok(Some(52)), "page {page}");
    }
}

#[test]
fn every_change_gives_a_page_another_generation() {
    let host = Host::on(filled(2));
    let (mut list, mut other) = (files(&host), files(&host));
    let mut seen = vec![list.page(ALL, 0).unwrap().generation];
    let mut changed = |list: &mut Files| {
        let first = list.page(ALL, 0).unwrap().generation;
        assert_eq!(list.page(ALL, FIRST_MORE).unwrap().generation, first);
        assert!(!seen.contains(&first), "{first}");
        seen.push(first);
    };
    other.open(48).unwrap();
    type_over(&mut other, b"changed");
    other.save().unwrap();
    changed(&mut list);
    add(&mut other, b"more");
    other.save().unwrap();
    changed(&mut list);
    let revision = other.volume_stat(49);
    other.delete_closed(49, revision).unwrap();
    changed(&mut list);
}

#[test]
fn restored_text_moves_to_the_row_of_its_new_document() {
    // Of a deleted document 48 to the free number 7.
    let host = Host::on(filled(1));
    let mut run = files(&host);
    run.open(48).unwrap();
    type_over(&mut run, b"after all");
    keep(&mut run).unwrap();
    let mut other = files(&host);
    for object in [48, 7] {
        let revision = other.volume_stat(object);
        other.delete_closed(object, revision).unwrap();
    }
    let mut rows = [nieuw_os_document_session::volume::Deleted::EMPTY; PER_DOMAIN];
    assert_eq!(other.deleted(&mut rows), Ok(1));
    other.purge(&rows[0]).unwrap();
    let start = host.borrow().disk.durable.clone();
    let mut cut = 0;
    loop {
        let host = Host::on(start.clone());
        let mut next = files(&host);
        next.find_kept().unwrap().unwrap();
        next.restore_kept().unwrap();
        assert_eq!(next.draft().unwrap().object, 7);
        let base = host.borrow().disk.changes;
        host.borrow_mut().disk.cut = Some(base + cut);
        let done = keep(&mut next).is_ok();
        let image = host.borrow().disk.after(|_| true, None);
        let mut last = files(&Host::on(image));
        last.find_kept().unwrap().unwrap();
        last.restore_kept().unwrap();
        assert_eq!(last.draft().unwrap().contents, b"after all");
        if done {
            assert!(last.volume_missing(SECOND_ROW));
            assert!(!last.volume_missing(KEPT.start + 7));
            break;
        }
        cut += 1;
    }
    assert!(cut > 5);
}

#[test]
fn a_full_length_text_fits_with_its_head_in_the_same_buffers() {
    let host = Host::on(filled(1));
    let text = vec![b'z'; SIZE];
    let mut run = files(&host);
    run.open(48).unwrap();
    type_over(&mut run, &text);
    keep(&mut run).unwrap();
    assert_eq!(found(&host.borrow().disk.durable).unwrap().text, text);
    assert_eq!(FIRST_MORE, 48);
}

trait Missing {
    fn volume_missing(&mut self, object: u64) -> bool;
}
impl Missing for Files {
    fn volume_missing(&mut self, object: u64) -> bool {
        matches!(
            self.slot(object),
            Ok(nieuw_os_document_session::volume::Slot::Free)
        )
    }
}
