//! The SEM1 tree of the window against what the same window draws and answers.
use super::*;
use nieuw_os_table_editor::document_view::sem1;
use ui_core::semantics::{decode, encode, Live, Node, Role, States, MAX_NODES, MAX_SNAPSHOT_BYTES};

/// The tree of a window of this size, as the other side of a channel reads it.
fn tree<T>(sheets: &Sheets, size: (u32, u32), scale: u32, read: impl FnOnce(&[Node]) -> T) -> T {
    let view = View::new(sheets, size.0, size.1, scale);
    let mut text = vec![0; sem1::TEXT_BYTES];
    let mut nodes = [Node::default(); MAX_NODES];
    let count = view.sem1_nodes(&mut text, &mut nodes).unwrap();
    let mut bytes = vec![0; MAX_SNAPSHOT_BYTES];
    let length = encode(&nodes[..count], size, &mut bytes).unwrap();
    let mut received = [Node::default(); MAX_NODES];
    let count = decode(&bytes[..length], size, &mut received).unwrap();
    read(&received[..count])
}
fn node<'a>(nodes: &[Node<'a>], id: u32) -> Node<'a> {
    *nodes.iter().find(|node| node.id == id).unwrap()
}

/// Every drawn text is in the tree, one node has the focus, and each control is where
/// a click finds it.
pub fn matches_the_window(sheets: &Sheets, size: (u32, u32), scale: u32, texts: &[probe::Drawn]) {
    let view = View::new(sheets, size.0, size.1, scale);
    tree(sheets, size, scale, |nodes| {
        let words: Vec<&str> = nodes
            .iter()
            .flat_map(|n| [Some(n.label), n.description, n.value])
            .flatten()
            .collect();
        let words = words.join(" ");
        // Shorter forms of words that the tree has in full, and the place in a list,
        // which the tree has as a number.
        let short = [
            "···",
            "…",
            UI.editor_unsaved_compact(),
            UI.sheets_replaces_all(),
        ];
        for drawn in texts {
            let text = &*drawn.text;
            // A cell and what is typed for it are one line, but two parts of a node.
            let parts = text.replace(": ", " ");
            let place = text.split_once(" / ").is_some_and(|(at, all)| {
                let at = at.parse::<u32>().unwrap() - 1;
                let all = all.parse().unwrap();
                nodes.iter().any(|n| n.position == Some((at, all)))
            });
            assert!(
                words.contains(text) || words.contains(&parts) || place || short.contains(&text),
                "{text:?} is not in {words:?}"
            );
        }
        let focused = |n: &&Node| n.states.contains(States::FOCUSED);
        assert_eq!(nodes.iter().filter(focused).count(), 1, "{words}");
        let mut buttons = 0;
        for n in nodes {
            let (x, y) = (
                n.bounds.x + n.bounds.width / 2,
                n.bounds.y + n.bounds.height / 2,
            );
            let enabled = n.states.contains(States::ENABLED);
            match (n.role, view.hit(x, y)) {
                (Role::Button | Role::MenuItem, Some(target)) => {
                    let expected = match target {
                        Target::Action(action) => sem1::ACTION + action as u32,
                        Target::Pinned(action) => sem1::PIN + action as u32,
                        Target::Find => sem1::FIND,
                        Target::UseGap => sem1::USE_GAP,
                        Target::LeaveGap => sem1::LEAVE_GAP,
                        _ => 0,
                    };
                    assert_eq!(n.id, expected, "{target:?}");
                    buttons += u32::from(n.id & 0xff00_0000 == sem1::ACTION);
                }
                // The menu shows its choices also when they cannot be chosen.
                (Role::Button, None) => assert!(!enabled, "{n:?}"),
                (Role::CheckBox, target) => {
                    let index = n.position.unwrap().0;
                    assert_eq!(target, Some(Target::Change(index as usize)));
                    assert_eq!(n.id, sem1::CHANGE + index);
                }
                (Role::Cell, target) if sheets.ask().is_none() => {
                    let Some(Target::Cell((row, column), _)) = target else {
                        panic!("{target:?} {n:?}")
                    };
                    assert_eq!(n.id, sem1::CELL + (row * 256 + column) as u32);
                }
                _ => {}
            }
        }
        let shown = sheets.actions().iter().filter(|action| {
            !matches!(action, Action::Changes | Action::Again)
                && (sheets.is_available(**action) || sheets.ask() == Some(Ask::Menu))
        });
        assert_eq!(buttons as usize, shown.count());
        if let Some(changes) = sheets.review().and_then(|r| r.changes()) {
            says_each_outcome(sheets, changes, nodes);
        }
    });
}

/// Both values of each change in view, and which one stays.
fn says_each_outcome(sheets: &Sheets, changes: &[Change], nodes: &[Node]) {
    let rows = nodes.iter().filter(|n| n.role == Role::CheckBox);
    assert_ne!(rows.clone().count(), 0);
    for n in rows {
        let change = changes[n.position.unwrap().0 as usize];
        let (row, column) = change.cell();
        let value = |editor: &Editor| {
            let value = editor.table().cell(row, column).unwrap();
            if value.is_empty() {
                UI.empty_short().to_owned()
            } else {
                value.to_owned()
            }
        };
        let (own, new) = (
            value(sheets.cells()),
            value(sheets.review().unwrap().stored()),
        );
        let expected = if change.take {
            UI.reset_becomes()
                .replace("{now}", &own)
                .replace("{new}", &new)
        } else {
            let stays = UI.reset_stays().replace("{now}", &own);
            format!("{stays}. {}: {new}", UI.conflict_theirs())
        };
        assert_eq!(n.value, Some(&*expected));
        assert_eq!(n.states.contains(States::CHECKED), change.take);
    }
}

#[test]
fn a_change_says_the_cell_both_values_and_the_outcome() {
    use PhysicalKey::*;
    let (_, mut sheets) = differing(OWN, NEWER);
    keys(&mut sheets, &[Tab, Down, Space]);
    tree(&sheets, (640, SIZE.1), 1, |nodes| {
        let said = |index| {
            let n = node(nodes, sem1::CHANGE + index);
            (n.label.to_owned(), n.value.unwrap().to_owned())
        };
        let texts = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        if UI.language_tag() == "en" {
            assert_eq!(said(0), texts("A1", "9, becomes a"));
            assert_eq!(said(1), texts("B1", "b, stays. Stored: B"));
        }
        assert!(node(nodes, sem1::CHANGE + 1)
            .states
            .contains(States::FOCUSED));
        let choice = node(nodes, sem1::ACTION + Action::ReadNew as u32);
        assert_eq!(choice.described_by, Some(sem1::REPLACES));
        let mine = node(nodes, sem1::ACTION + Action::SaveMine as u32);
        assert_eq!(mine.described_by, Some(sem1::SAVES));
    });
}

/// The notes about Undo and Versions, also in windows that do not draw them.
#[test]
fn a_low_window_still_describes_what_each_choice_does() {
    let (_, values) = differing(OWN, NEWER);
    let (_, size) = differing(OWN, b"x,y,z\n");
    for (sheets, replaces) in [
        (&values, UI.sheets_newer_note()),
        (&size, UI.sheets_other_shape()),
    ] {
        let mut left_out = 0;
        for height in (183..484).step_by(7) {
            let mut out = vec![0; 320 * height as usize];
            let texts = probe::record(|| {
                View::new(sheets, 320, height, 1).tile(0, 0, 320, height, &mut out)
            });
            matches_the_window(sheets, (320, height), 1, &texts);
            let drawn: Vec<_> = texts.iter().map(|t| &*t.text).collect();
            let drawn = drawn.join(" ");
            let words = [
                UI.sheets_newer_title(),
                replaces,
                UI.sheets_save_mine_note(),
            ];
            left_out += u32::from(words.iter().any(|words| !drawn.contains(words)));
            tree(sheets, (320, height), 1, |nodes| {
                assert_eq!(node(nodes, sem1::DIALOG).label, UI.sheets_newer_title());
                assert_eq!(node(nodes, sem1::REPLACES).label, replaces);
                let saves = node(nodes, sem1::SAVES).label;
                assert_eq!(saves, UI.sheets_save_mine_note());
                if std::ptr::eq(sheets, &size) {
                    let lines = [
                        UI.sheets_rows().replace("{own}", "2").replace("{new}", "1"),
                        UI.sheets_columns()
                            .replace("{own}", "2")
                            .replace("{new}", "3"),
                    ];
                    for (id, line) in (sem1::SIZES..).zip(&lines) {
                        assert_eq!(node(nodes, id).label, line);
                    }
                }
            });
        }
        assert_ne!(left_out, 0);
    }
}

#[test]
fn a_cell_says_its_place_its_result_and_its_formula() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"Item,Sum\n2,=A2*3\n4,=1/0\n");
    keys(&mut sheets, &[Down, Right]);
    tree(&sheets, SIZE, 1, |nodes| {
        let sum = node(nodes, sem1::CELL + 256 + 1);
        assert_eq!(
            (sum.label, sum.value, sum.description, sum.position),
            ("B2", Some("6"), Some("=A2*3"), Some((1, 2)))
        );
        assert!(sum.states.contains(States::FOCUSED | States::SELECTED));
        assert_eq!(node(nodes, sum.parent).position, Some((1, 3)));
        let failed = node(nodes, sem1::CELL + 512 + 1);
        assert_eq!(failed.value, Some(UI.sheets_error()));
        assert!(failed.states.contains(States::INVALID));
        let line = node(nodes, sem1::EDIT);
        assert_eq!((line.label, line.value), ("B2", Some("=A2*3")));
        assert_eq!(line.selection, None);
    });
    keys(&mut sheets, &[F2, Left]);
    tree(&sheets, SIZE, 1, |nodes| {
        let line = node(nodes, sem1::EDIT);
        assert!(line.states.contains(States::FOCUSED));
        assert_eq!(line.selection, Some((4, 4)));
    });
}

#[test]
fn a_warning_is_announced_and_a_state_is_not_urgent() {
    let live = |sheets: &Sheets, id| {
        tree(sheets, SIZE, 1, |nodes| {
            let n = node(nodes, id);
            (n.role, n.live)
        })
    };
    let warning = (Role::Alert, Live::Assertive);
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    assert_eq!(live(&sheets, sem1::NOTICE), (Role::Status, Live::Polite));
    host.borrow_mut().end();
    sheets.right_ended();
    assert_eq!(live(&sheets, sem1::NOTICE), warning);

    // The menu does not say it, so the title still does.
    keys(&mut sheets, &[PhysicalKey::Menu]);
    assert_eq!(live(&sheets, sem1::NOTICE), warning);

    let mut refused = opened(b"a\nb\n").1;
    keys(&mut refused, &[PhysicalKey::Menu]);
    refused.choose(Action::DeleteColumn);
    assert_eq!(live(&refused, sem1::REASON), warning);
    // The command was refused, not the text of the cell.
    tree(&refused, SIZE, 1, |nodes| {
        let line = node(nodes, sem1::EDIT);
        assert!(!line.states.contains(States::INVALID));
    });

    let (host, mut again) = differing(OWN, NEWER);
    host.borrow_mut().save(FILE, b"x,b\nc,d\n");
    again.choose(Action::ReadNew);
    assert_eq!(live(&again, sem1::WARNING), warning);
    tree(&again, SIZE, 1, |nodes| {
        let warning = node(nodes, sem1::WARNING);
        assert!(warning.states.contains(States::FOCUSED));
        assert_eq!(warning.label, UI.sheets_again_replaced());
        assert_eq!(node(nodes, sem1::DIALOG).described_by, Some(sem1::WARNING));
        // The title does not say it a second time.
        assert_eq!(node(nodes, sem1::NOTICE).live, Live::Off);
    });
}

/// Without the right to write, Save leaves the question that is open.
#[test]
fn the_question_keeps_the_keyboard_when_saving_is_no_longer_possible() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    sheets.request_close();
    while sheets.focus() != Action::Save {
        keys(&mut sheets, &[PhysicalKey::Tab]);
    }
    host.borrow_mut().end();
    sheets.right_ended();
    assert_eq!(sheets.actions(), [Action::Keep, Action::Discard]);
    // `tree` checks that one element has the keyboard.
    tree(&sheets, SIZE, 1, |nodes| {
        let keep = node(nodes, sem1::ACTION + Action::Keep as u32);
        assert!(keep.states.contains(States::FOCUSED));
    });
    keys(&mut sheets, &[PhysicalKey::Enter]);
    assert_eq!(sheets.ask(), None);
}

/// Files opens a newer version while the question before a close is open.
#[test]
fn the_question_keeps_the_keyboard_when_the_file_opens_again() {
    let (host, mut sheets) = opened(TABLE);
    edit(&mut sheets);
    sheets.request_close();
    while sheets.focus() != Action::Save {
        keys(&mut sheets, &[PhysicalKey::Tab]);
    }
    let revision = host.borrow_mut().save(FILE, b"x,b\nc,d\n");
    sheets.open(FILE, revision, true);
    assert!(sheets.actions().contains(&sheets.focus()));
    tree(&sheets, SIZE, 1, |_| {});
}

/// 100 rows of 16 cells in the largest window: more cells in view than a tree holds.
#[test]
fn the_largest_table_fits_with_the_header_and_the_cursor() {
    // Each result is a text that is cut off, so that it is composed again.
    let row = "=$A$1,".repeat(15) + "1\n";
    let content = format!("{},{}{}", "i".repeat(200), ",".repeat(14), "\n") + &row.repeat(99);
    let (_, mut sheets) = opened(content.as_bytes());
    let size = (1920, 1080);
    for (row, column) in [(0, 0), (20, 15), (39, 3), (99, 15)] {
        sheets.click(Some(Target::Cell((row, column), (row.min(60), 0))), false);
        assert_eq!(sheets.cells().cursor(), (row, column));
        tree(&sheets, size, 1, |nodes| {
            assert!(nodes.len() > MAX_NODES - 17);
            let at = node(nodes, sem1::CELL + (row * 256 + column) as u32);
            assert!(at.states.contains(States::FOCUSED));
            assert_eq!(node(nodes, sem1::ROW).position, Some((0, 100)));
        });
    }
    // Less room gives fewer rows, and no room for both rows is refused.
    let view = View::new(&sheets, size.0, size.1, 1);
    let nodes = |text: usize, nodes: usize| {
        let (mut text, mut nodes) = (vec![0; text], vec![Node::default(); nodes]);
        // Not one allocation: the memory of the app has no room left for a tree.
        with(Heap::Limited(0), || view.sem1_nodes(&mut text, &mut nodes))
    };
    assert!((40..=48).contains(&nodes(sem1::TEXT_BYTES, 48).unwrap()));
    assert!(nodes(sem1::TEXT_BYTES, 30).is_err());
    assert!(nodes(8, 48).is_err());

    // The longest texts that the list of changes composes.
    let table = |cell: &str| format!("{cell}\n").repeat(120);
    let (own, newer) = ("o".repeat(256), "n".repeat(256));
    let (_, mut sheets) = differing(table(&own).as_bytes(), table(&newer).as_bytes());
    for index in 0..120 {
        sheets.click(Some(Target::Change(index)), false);
    }
    tree(&sheets, size, 1, |nodes| {
        let rows = nodes.iter().filter(|n| n.role == Role::CheckBox);
        assert!(rows.count() > 20);
    });
}

#[test]
fn a_search_a_goal_and_a_proposed_formula_say_what_they_found() {
    use PhysicalKey::*;
    let (_, mut sheets) = opened(b"Units,Rate,Total\n2,3,=A2*B2");
    keys(&mut sheets, &[Down, Right, Right]);
    let check = |sheets: &mut Sheets| {
        for (size, percent) in [((640, SIZE.1), 100), ((320, 183), 100), ((400, 260), 200)] {
            sheets.system_text(percent);
            let mut out = vec![0; (size.0 * size.1) as usize];
            let texts = probe::record(|| {
                View::new(sheets, size.0, size.1, 1).tile(0, 0, size.0, size.1, &mut out)
            });
            matches_the_window(sheets, size, 1, &texts);
        }
        sheets.system_text(100);
    };
    keys(&mut sheets, &[Menu]);
    check(&mut sheets);
    sheets.choose(Action::Target);
    check(&mut sheets);
    keys(&mut sheets, &[Digit1, Digit2]);
    check(&mut sheets);
    tree(&sheets, SIZE, 1, |nodes| {
        let field = node(nodes, sem1::FIELD);
        assert_eq!((field.label, field.value), ("C2", Some("12")));
        assert_eq!(node(nodes, sem1::ANSWER + 1).label, "C2 = 12");
    });
    keys(&mut sheets, &[Escape]);
    sheets.click(Some(Target::Find), false);
    check(&mut sheets);
    keys(&mut sheets, &[Z, Z]);
    check(&mut sheets);
    tree(&sheets, SIZE, 1, |nodes| {
        assert_eq!(node(nodes, sem1::FIELD).value, Some("zz"));
        assert_eq!(node(nodes, sem1::ANSWER).label, UI.fs_no_matches());
    });
    let csv = b"N,M,Total\n1,2,=A2+B2\n3,4,8\n5,6,=A4+B4\n7,8,=A5+B5\n";
    let (_, mut sheets) = opened(csv);
    keys(&mut sheets, &[Down, Down, Right, Right]);
    tree(&sheets, (640, SIZE.1), 1, |nodes| {
        let gap = node(nodes, sem1::GAP);
        assert!(gap.label.ends_with("7  (=A3+B3)"), "{}", gap.label);
        assert_eq!(node(nodes, sem1::USE_GAP).label, UI.sheet_use());
        assert_eq!(node(nodes, sem1::LEAVE_GAP).label, UI.sheet_leave());
    });
    // What a formula gives with the number that is being typed.
    keys(&mut sheets, &[Up, Home, Digit4]);
    check(&mut sheets);
}
