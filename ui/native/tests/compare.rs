use nieuw_os_graphics::{Font, Size, Weight};
use nieuw_os_materiaal::compare::{rows, Kind, Line, Page, LINES};
use nieuw_os_materiaal::text::Proportional;

fn kinds(current: &str, proposed: &str) -> Vec<(Kind, usize)> {
    rows(current, proposed)
        .map(|row| (row.kind, row.number))
        .collect()
}
fn metrics(width: u32) -> Proportional {
    Proportional::new(Font::new(Size::Body, Weight::Regular, false), width)
}

#[test]
fn edits_insertions_and_removals_keep_later_lines_paired() {
    use Kind::*;
    assert_eq!(
        kinds("a\nb\nc", "a\nb\nc"),
        [(Same, 1), (Same, 2), (Same, 3)]
    );
    assert_eq!(
        kinds("a\nb\nc", "a\nX\nc"),
        [(Same, 1), (Changed, 2), (Same, 3)]
    );
    assert_eq!(
        kinds("a\nb\nc", "a\nnew\nb\nc"),
        [(Same, 1), (OnlyProposed, 2), (Same, 2), (Same, 3)]
    );
    assert_eq!(
        kinds("a\nold\nb", "a\nb"),
        [(Same, 1), (OnlyCurrent, 2), (Same, 3)]
    );
    assert_eq!(kinds("", ""), []);
    assert_eq!(kinds("", "a"), [(OnlyProposed, 1)]);
    // A final line end is a real difference, not "no differences".
    assert_eq!(kinds("a\n", "a"), [(Same, 1), (OnlyCurrent, 2)]);
}

#[test]
fn every_byte_of_both_texts_is_covered_in_order() {
    let mut seed = 7u32;
    let mut random = |limit: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % limit
    };
    for _ in 0..500 {
        let mut text = || {
            (0..random(90))
                .map(|_| ["", "a", "b é", "c", "d\r", "e"][random(6) as usize])
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (current, proposed) = (text(), text());
        let (mut a, mut b, mut different) = (vec![], vec![], false);
        for row in rows(&current, &proposed) {
            let left = row.current.map(|(from, to)| &current[from..to]);
            let right = row.proposed.map(|(from, to)| &proposed[from..to]);
            match row.kind {
                Kind::Same => assert_eq!(left, right),
                Kind::Changed => assert!(left.is_some() && right.is_some()),
                Kind::OnlyCurrent => assert!(left.is_some() && right.is_none()),
                Kind::OnlyProposed => assert!(left.is_none() && right.is_some()),
            }
            different |= row.kind != Kind::Same;
            a.extend(left);
            b.extend(right);
        }
        assert_eq!(a.join("\n"), current);
        assert_eq!(b.join("\n"), proposed);
        assert_eq!(different, current != proposed);
    }
}

#[test]
fn differences_come_first_and_paging_reaches_all_of_a_long_text() {
    // The only difference is far beyond the 2048 bytes of the old preview.
    let same = "An unchanged line of an ordinary note.\n".repeat(400);
    let current = format!("{same}now");
    let proposed = format!("{same}{}", "earlier word ".repeat(60));
    for (width, stacked) in [(300, false), (300, true)] {
        let page = |top| Page::new((&current, &proposed), metrics(width), stacked, top, 9);
        let first = page(0);
        assert_eq!(first.differences, 1);
        assert_eq!(first.lines()[0], Line::Differences);
        assert!(matches!(first.lines()[1], Line::Caption(row) if row.number == 401));
        assert!(first.lines().iter().any(
            |line| matches!(line, Line::Text { current: Some((from, to)), .. } if &current[*from..*to] == "now")
        ));
        let (mut top, mut seen, mut whole) = (0, String::new(), false);
        while top < first.total {
            let page = page(top);
            // The last page is full, so it can repeat lines of the one before.
            for line in &page.lines()[top - page.top..] {
                whole |= *line == Line::Whole;
                if let (
                    false,
                    Line::Text {
                        proposed: Some((from, to)),
                        ..
                    },
                ) = (whole, line)
                {
                    seen.push_str(&proposed[*from..*to]);
                }
            }
            top += 9;
        }
        assert!(whole);
        assert_eq!(seen, "earlier word ".repeat(60));
        assert_eq!(page(usize::MAX).top, first.total - 9);
    }
}

#[test]
fn equal_texts_have_no_differences_and_a_page_stays_bounded() {
    let text = "one\ntwo\n".repeat(50);
    let page = Page::new((&text, &text), metrics(200), false, 0, 500);
    assert_eq!(page.differences, 0);
    assert_eq!(page.lines()[1], Line::Whole);
    assert_eq!(page.lines().len(), LINES);
}
