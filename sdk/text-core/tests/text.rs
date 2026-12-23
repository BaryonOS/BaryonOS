use nieuw_os_text_core::*;

const UTF8: Encoding = Encoding::Utf8 { mark: false };
const LE: Encoding = Encoding::Utf16Le { mark: true };
const BE: Encoding = Encoding::Utf16Be { mark: false };
const ALL: [Encoding; 4] = [UTF8, LE, BE, Encoding::Western];

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes, detect(bytes).0, Ending::Lf).unwrap()
}
fn save(document: &Document) -> Vec<u8> {
    document.save(document.encoding(), Losses::Refuse).unwrap()
}
fn wide(text: &str, unit: fn(u16) -> [u8; 2]) -> Vec<u8> {
    text.encode_utf16().flat_map(unit).collect()
}

fn lossy(unreadable: usize, missing: usize, first: Option<char>) -> Error {
    Error::Lossy {
        unreadable,
        missing,
        first,
    }
}

/// Numbers that are the same in every run.
struct Numbers(u64);
impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn the_encoding_is_found_and_a_guess_is_named() {
    let le = wide("\u{feff}日本 é\r\n", u16::to_le_bytes);
    let be = wide("Hello there\n", u16::to_be_bytes);
    for (bytes, encoding, sure) in [
        (&b""[..], UTF8, true),
        ("één\ntwee\n".as_bytes(), UTF8, true),
        (b"\xef\xbb\xbfA\r\n", Encoding::Utf8 { mark: true }, true),
        (&le, LE, true),
        (b"\xfe\xff\0A", Encoding::Utf16Be { mark: true }, true),
        (&be, BE, false),
        (
            &wide("Hello", u16::to_le_bytes),
            Encoding::Utf16Le { mark: false },
            false,
        ),
        ("één nul: \0".as_bytes(), UTF8, false),
        (b"\x80 \xe9\r\n\x81", Encoding::Western, false),
        (b"a\0b\0\xe9", Encoding::Western, false),
        // A mark before something else: Western text, and UTF-32.
        (
            b"\xef\xbb\xbf\xe9t\xe9",
            Encoding::Utf8 { mark: true },
            false,
        ),
        (b"\xff\xfeA\0\0\0", LE, false),
        (b"\xfe\xff\0A\0", Encoding::Utf16Be { mark: true }, false),
    ] {
        assert_eq!(detect(bytes), (encoding, sure), "{bytes:?}");
        assert_eq!(save(&open(bytes)), bytes);
    }
    assert_eq!(open(&le).text(), "日本 é\r\n");
    assert_eq!(open(b"\x80 \xe9\x81").text(), "€ é\u{81}");
}

#[test]
fn every_western_byte_has_its_own_character() {
    let bytes: Vec<u8> = (0x80..=0x9f).collect();
    let document = Document::open(&bytes, Encoding::Western, Ending::Lf).unwrap();
    // Copied from the published table of code page 1252, with its five empty places left out.
    let named: String = document
        .text()
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    assert_eq!(named, "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ");
    let empty: Vec<char> = document.text().chars().filter(|c| c.is_control()).collect();
    assert_eq!(empty, ['\u{81}', '\u{8d}', '\u{8f}', '\u{90}', '\u{9d}']);
}

#[test]
fn an_unchanged_file_keeps_every_byte_in_every_encoding() {
    let mut numbers = Numbers(1);
    for _ in 0..4000 {
        let bytes: Vec<u8> = (0..numbers.below(24))
            .map(|_| b"\r\n\0a\xff\xfe\xef\xbb\xbf\xd8\xdc\x81\xe9\x80"[numbers.below(14)])
            .collect();
        for encoding in ALL {
            let document = Document::open(&bytes, encoding, Ending::Lf).unwrap();
            assert_eq!(save(&document), bytes, "{encoding:?}");
        }
    }
}

#[test]
fn a_change_keeps_the_endings_of_the_other_lines() {
    let mut document = open(b"a\r\nb\nc\rd\r\n");
    assert_eq!(document.ending(), (Ending::CrLf, true));
    document.edit(3..4, "b!\nnew").unwrap();
    assert_eq!(save(&document), b"a\r\nb!\r\nnew\nc\rd\r\n");
    // Pasted breaks of any kind take the ending of this file.
    let mut document = open(b"x\ry\r");
    document.edit(2..3, "1\r\n2\n3\r").unwrap();
    assert_eq!(save(&document), b"x\r1\r2\r3\r\r");
    // A file without endings uses the given one; equal numbers give LF.
    let mut document = Document::open(b"x", UTF8, Ending::CrLf).unwrap();
    document.edit(1..1, "\n").unwrap();
    assert_eq!(save(&document), b"x\r\n");
    assert_eq!(open(b"a\nb\r\n").ending(), (Ending::Lf, true));
}

#[test]
fn two_line_breaks_never_become_one() {
    let mut document = open(b"a\rb\nc");
    document.edit(2..3, "").unwrap();
    assert_eq!(document.text(), "a\r\r\nc");
    let mut document = open(b"a\n\n\rb");
    document.edit(4..4, "\n").unwrap();
    assert_eq!(document.text(), "a\n\n\r\r\nb");
    let mut document = open(b"a\r\rb\n");
    document.edit(4..4, "\n").unwrap();
    assert_eq!(document.text(), "a\r\rb\r\n\n");
}

#[test]
fn any_edit_changes_only_its_own_lines_and_can_be_taken_back() {
    let mut numbers = Numbers(7);
    let parts = ["\r", "\n", "\r\n", "a", "é", "日", ""];
    let mut text = |most: usize| -> String {
        (0..numbers.below(most))
            .map(|_| parts[numbers.below(7)])
            .collect()
    };
    let mut places = Numbers(9);
    for _ in 0..20_000 {
        let (old, with) = (text(12), text(4));
        let mut document = open(old.as_bytes());
        let mut at = [places.below(old.len() + 2), places.below(old.len() + 2)];
        at.sort();
        let cut = |at: usize| {
            !old.is_char_boundary(at) || old[..at].ends_with('\r') && old[at..].starts_with('\n')
        };
        if cut(at[0]) || cut(at[1]) {
            assert_eq!(
                document.edit(at[0]..at[1], &with).unwrap_err(),
                Error::Range
            );
            assert_eq!(document.text(), old);
            continue;
        }
        let plain = |text: &str| {
            lines(text)
                .map(|(line, _)| line.to_owned())
                .collect::<Vec<_>>()
        };
        // The same edit on text where every break is one character.
        let simple = |text: &str| plain(text).join("\n");
        let expected = simple(&old[..at[0]]) + &simple(&with) + &simple(&old[at[1]..]);
        let change = document.edit(at[0]..at[1], &with).unwrap();
        let new = document.text().to_owned();
        assert_eq!(simple(&new), expected, "{old:?} {at:?} {with:?}");
        // The start and the end of the file are the same bytes.
        assert!(new.starts_with(&old[..at[0]]) && new.ends_with(&old[at[1]..]));
        // The other line endings are the same ones; only a deletion may join two.
        let ends = |text: &str| lines(text).filter_map(|(_, end)| end).collect::<Vec<_>>();
        let (before, after, all) = (ends(&old[..at[0]]), ends(&old[at[1]..]), ends(&new));
        assert!(all.starts_with(&before), "{old:?} {at:?} {with:?}");
        let joined =
            with.is_empty() && old[..at[0]].ends_with('\r') && old[at[1]..].starts_with('\n');
        assert!(joined || all.ends_with(&after), "{old:?} {at:?} {with:?}");
        let again = document.undo(change).unwrap();
        assert_eq!(save(&document), old.as_bytes());
        document.undo(again).unwrap();
        assert_eq!(document.text(), new);
    }
}

#[test]
fn a_missing_character_stops_the_save_and_is_named() {
    let document = open("€ é 日 本".as_bytes());
    let western = |losses| document.save(Encoding::Western, losses);
    assert_eq!(western(Losses::Refuse), Err(lossy(0, 2, Some('日'))));
    assert_eq!(western(Losses::Accept).unwrap(), b"\x80 \xe9 ? ?");
    let marked = document
        .save(Encoding::Utf16Be { mark: true }, Losses::Refuse)
        .unwrap();
    assert_eq!(open(&marked).text(), document.text());
    assert_eq!(save(&document), "€ é 日 本".as_bytes());
}

#[test]
fn unreadable_bytes_are_counted_and_not_lost_without_a_yes() {
    let bytes = b"a\xffb\xc3\r\n\xef\xbf\xbd";
    let mut document = Document::open(bytes, UTF8, Ending::Lf).unwrap();
    // The last one is a real U+FFFD in the file.
    assert_eq!(
        (document.unreadable(), document.text()),
        (2, "a\u{fffd}b\u{fffd}\r\n\u{fffd}")
    );
    assert_eq!(save(&document), bytes);
    assert_eq!(document.save(LE, Losses::Refuse), Err(lossy(2, 0, None)));
    let change = document.edit(0..1, "A").unwrap();
    assert_eq!(document.save(UTF8, Losses::Refuse), Err(lossy(2, 0, None)));
    assert_eq!(
        document.save(UTF8, Losses::Accept).unwrap(),
        document.text().as_bytes()
    );
    document.undo(change).unwrap();
    assert_eq!(save(&document), bytes);
    // Half a character at the end, and half of a pair.
    for bytes in [&b"\0A\0"[..], b"\xd8\0\0A"] {
        assert_eq!(
            Document::open(bytes, BE, Ending::Lf).unwrap().unreadable(),
            1
        );
    }
}

#[test]
fn one_ending_for_the_whole_file_can_be_taken_back() {
    let mut document = open(b"a\r\nb\nc\rd");
    let change = document.set_ending(Ending::Cr).unwrap();
    assert_eq!(
        (save(&document), document.ending()),
        (b"a\rb\rc\rd".to_vec(), (Ending::Cr, false))
    );
    document.undo(change).unwrap();
    assert_eq!(save(&document), b"a\r\nb\nc\rd");
    let mut document = open(b"a");
    let change = document.set_ending(Ending::CrLf).unwrap();
    assert_eq!(document.ending(), (Ending::CrLf, false));
    document.undo(change).unwrap();
    assert_eq!(document.ending(), (Ending::Lf, false));
}

#[test]
fn a_damaged_file_follows_its_text_and_not_its_history() {
    let bytes = b"a\xffbc";
    let mut document = Document::open(bytes, UTF8, Ending::Lf).unwrap();
    // A change that changes nothing.
    document.edit(0..1, "a").unwrap();
    assert_eq!(save(&document), bytes);
    document.edit(6..6, "new").unwrap();
    assert_eq!(document.text(), "a\u{fffd}bcnew");
    assert_eq!(document.save(UTF8, Losses::Refuse), Err(lossy(1, 0, None)));
    // Without the unreadable place there is nothing to lose.
    document.edit(1..4, "").unwrap();
    assert_eq!(
        (document.unreadable(), save(&document)),
        (0, b"abcnew".to_vec())
    );
    // Other endings are a change too.
    let mut document = Document::open(b"\xff\n", UTF8, Ending::Lf).unwrap();
    document.set_ending(Ending::Cr).unwrap();
    assert_eq!(document.save(UTF8, Losses::Refuse), Err(lossy(1, 0, None)));
    // A real U+FFFD beside an unreadable place is lost too.
    let document = Document::open(b"a\xffb\xef\xbf\xbd", UTF8, Ending::Lf).unwrap();
    let western = document.save(Encoding::Western, Losses::Refuse);
    assert_eq!(western, Err(lossy(1, 1, Some('\u{fffd}'))));
    // Shorter than the mark it is saved with.
    let document = Document::open(b"\xff", UTF8, Ending::Lf).unwrap();
    let marked = Encoding::Utf8 { mark: true };
    assert_eq!(
        document.save(marked, Losses::Refuse),
        Err(lossy(1, 0, None))
    );
    // One question names everything.
    let document = Document::open("é日本\u{fffd}".as_bytes(), UTF8, Ending::Lf).unwrap();
    assert_eq!(
        document.save(Encoding::Western, Losses::Refuse),
        Err(lossy(0, 3, Some('日')))
    );
    let document = Document::open(b"\xc3\xa9\xe6\x97\xa5\xff", UTF8, Ending::Lf).unwrap();
    assert_eq!(
        document.save(Encoding::Western, Losses::Refuse),
        Err(lossy(1, 1, Some('日')))
    );
}

#[test]
fn an_emptied_file_keeps_its_ending() {
    let mut document = open(b"one\r\ntwo\r\n");
    document.edit(0..10, "").unwrap();
    document.edit(0..0, "x\ny\n").unwrap();
    assert_eq!(save(&document), b"x\r\ny\r\n");
}

#[test]
fn only_the_last_change_can_be_taken_back() {
    let mut document = open(b"x");
    let first = document.edit(0..1, "A").unwrap();
    let second = document.edit(0..1, "B").unwrap();
    let (first, error) = document.undo(first).unwrap_err();
    assert_eq!((error, document.text()), (Error::Order, "B"));
    let again = document.undo(second).unwrap();
    document.undo(first).unwrap();
    assert_eq!(document.text(), "x");
    // The way forward ends when something else is typed.
    document.edit(1..1, "y").unwrap();
    assert_eq!(document.undo(again).unwrap_err().1, Error::Order);
    assert_eq!(document.text(), "xy");
    // Nor a change of another document, also where it would fit: not after as many
    // changes, and not the way forward from the first text.
    let (mut one, mut two) = (open(b"abc"), open(b"xyz"));
    let change = one.edit(0..1, "A").unwrap();
    two.edit(0..1, "X").unwrap();
    let (change, error) = two.undo(change).unwrap_err();
    assert_eq!((error, two.text()), (Error::Order, "Xyz"));
    let again = one.undo(change).unwrap();
    let mut two = open(b"xyz");
    assert_eq!(two.undo(again).unwrap_err().1, Error::Order);
    assert_eq!(two.text(), "xyz");
}
