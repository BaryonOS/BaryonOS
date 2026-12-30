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
fn equal_and_spacing_only_lines_are_named_for_what_they_are() {
    use Kind::*;
    // The equal blank line stands inside a block of changed lines.
    assert_eq!(
        kinds("title1\n\nbody\nend", "title2\n\nbody2\nend"),
        [(Changed, 1), (Same, 2), (Changed, 3), (Same, 4)]
    );
    assert_eq!(
        kinds("a\r\n\r\nb c", "a\n\nb  c"),
        [(Spacing, 1), (Spacing, 2), (Spacing, 3)]
    );
}

#[test]
fn a_long_added_or_removed_block_does_not_change_the_lines_after_it() {
    let base = (0..200).map(|n| format!("line {n}")).collect::<Vec<_>>();
    for extra in [31, 32, 33, 150] {
        for at in [0, 100] {
            let mut longer = base.clone();
            longer.splice(at..at, (0..extra).map(|n| format!("extra {n}")));
            let (short, long) = (base.join("\n"), longer.join("\n"));
            for (current, proposed, kind) in [
                (&short, &long, Kind::OnlyProposed),
                (&long, &short, Kind::OnlyCurrent),
            ] {
                let kinds = kinds(current, proposed);
                let count = |wanted| kinds.iter().filter(|(kind, _)| *kind == wanted).count();
                assert_eq!(
                    (count(kind), count(Kind::Same)),
                    (extra, 200),
                    "{extra} at {at}"
                );
            }
        }
    }
}

#[test]
fn another_or_unknown_name_is_the_first_difference() {
    let page = |name| Page::new(("a", "a"), ("New", name), metrics(300), false, 0, 9);
    assert_eq!(page(Some("New")).differences, 0);
    for (name, kind) in [(Some("Old"), Kind::Changed), (None, Kind::Unknown)] {
        let page = page(name);
        assert_eq!(page.differences, 1);
        assert!(matches!(page.lines()[1], Line::Caption(row) if row.kind == kind));
        let Line::Text {
            row,
            current,
            proposed,
        } = page.lines()[2]
        else {
            panic!("the names stand below their caption");
        };
        assert_eq!(
            row.texts(("a", "a"), ("New", name)),
            ("New", name.unwrap_or(""))
        );
        assert_eq!((current, proposed), (Some((0, 3)), name.map(|_| (0, 3))));
        assert_eq!(page.lines()[3], Line::Whole);
    }
}

#[test]
fn the_whole_text_and_its_parts_hold_both_sides_on_every_page() {
    let current = format!("one\n{}\nthree", "é mot ".repeat(400));
    let proposed = format!("one\n{}\nthree\nfour", "ë word ".repeat(300));
    for stacked in [false, true] {
        let page = |top| {
            Page::new(
                (&current, &proposed),
                ("n", Some("n")),
                metrics(300),
                stacked,
                top,
                LINES,
            )
        };
        let (mut top, mut whole) = (0, false);
        let mut sides = [String::new(), String::new()];
        while top < page(0).total {
            let page = page(top);
            for (at, line) in page.lines().iter().enumerate() {
                let skipped = at < top - page.top;
                whole |= !skipped && *line == Line::Whole;
                let Line::Text {
                    current: a,
                    proposed: b,
                    ..
                } = *line
                else {
                    continue;
                };
                for (side, (text, span)) in [(&current, a), (&proposed, b)].into_iter().enumerate()
                {
                    if let (true, false, Some((from, to))) = (whole, skipped, span) {
                        sides[side].push_str(&text[from..to]);
                    }
                    // Each visible span is in exactly one part of bounded size.
                    let parts = (0..=at)
                        .filter_map(|first| page.part(first, side == 1))
                        .filter(|(first, last, _)| (*first..=*last).contains(&at))
                        .collect::<Vec<_>>();
                    assert_eq!(parts.len(), usize::from(span.is_some()));
                    for (_, _, (from, to)) in parts {
                        assert!(to - from <= 1024 && text.is_char_boundary(from));
                        assert!(span.is_some_and(|span| from <= span.0 && span.1 <= to));
                    }
                }
            }
            top += LINES;
        }
        let expected = |text: &str| text.replace('\n', "");
        assert_eq!(sides[0], expected(&current));
        if stacked {
            // Equal lines are shown once, on the current side.
            assert_eq!(
                sides[1],
                expected(&proposed).replace("one", "").replace("three", "")
            );
        } else {
            assert_eq!(sides[1], expected(&proposed));
        }
    }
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
                .map(|_| ["", "a", "b é", "c", "d\r", "d"][random(6) as usize])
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
                Kind::Changed => assert!(left.unwrap() != right.unwrap()),
                Kind::Spacing => {
                    let words = |line: &str| line.split_whitespace().collect::<String>();
                    assert_ne!(left, right);
                    assert_eq!(words(left.unwrap()), words(right.unwrap()));
                }
                Kind::Unknown => unreachable!("only a name can be unknown"),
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
        let page = |top| {
            Page::new(
                (&current, &proposed),
                ("n", Some("n")),
                metrics(width),
                stacked,
                top,
                9,
            )
        };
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
    let page = Page::new(
        (&text, &text),
        ("n", Some("n")),
        metrics(200),
        false,
        0,
        500,
    );
    assert_eq!(page.differences, 0);
    assert_eq!(page.lines()[1], Line::Whole);
    assert_eq!(page.lines().len(), LINES);
}

#[test]
fn a_complete_change_is_shown_once_in_both_layouts() {
    for stacked in [false, true] {
        let page = Page::new(
            ("Today", "Yesterday"),
            ("Note", Some("Note")),
            metrics(300),
            stacked,
            0,
            9,
        );
        assert_eq!(page.differences, 1);
        assert!(!page.lines().contains(&Line::Whole));
        for current in [true, false] {
            let spans: Vec<_> = page
                .lines()
                .iter()
                .filter_map(|line| match line {
                    Line::Text {
                        current: left,
                        proposed: right,
                        ..
                    } => {
                        if current {
                            *left
                        } else {
                            *right
                        }
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(spans, [(0, if current { 5 } else { 9 })]);
        }
    }
}
