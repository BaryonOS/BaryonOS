//! An editor suggestion never changes a table without an explicit, current choice.
use nieuw_os_table_editor::{
    editor::{Editor, NATIVE_LIMITS},
    Table,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

const CSV: &str =
    "N,M,Total,Product\n1,2,=A2+B2,=A2*B2\n3,4,8,11\n5,6,=A4+B4,=A4*B4\n7,8,=A5+B5,=A5*B5\n";

fn editor() -> Editor {
    let mut editor =
        Editor::document(Table::import(CSV.as_bytes(), NATIVE_LIMITS).unwrap()).unwrap();
    editor.select((2, 2), (0, 0));
    editor
}

fn press(editor: &mut Editor, key: PhysicalKey, control: bool) {
    editor.key(KeyboardEvent {
        key,
        action: KeyAction::Press,
        modifiers: KeyboardModifiers {
            left_control: control,
            ..Default::default()
        },
    });
}

#[test]
fn use_is_one_undoable_change() {
    let mut e = editor();
    let shown = e.formula_gap().unwrap().unwrap();
    assert_eq!(shown.at().to_string(), "C3");
    assert_eq!(shown.current().value.format().as_str(), "8");
    assert_eq!(shown.proposed().value.format().as_str(), "7");
    assert_eq!(shown.formula(), "=A3+B3");
    assert_eq!(e.edits(), 0);
    assert!(!editor().use_gap(&shown).unwrap());
    assert!(e.use_gap(&shown).unwrap());
    assert_eq!(e.edits(), 1);
    assert_eq!(e.table().cell(2, 2), Some(shown.formula()));
    assert!(!e.use_gap(&shown).unwrap());
    press(&mut e, PhysicalKey::Z, true);
    assert_eq!(e.table().export_kept().unwrap(), CSV.as_bytes());
    assert!(!e.use_gap(&shown).unwrap());
    press(&mut e, PhysicalKey::Y, true);
    assert_eq!(e.table().cell(2, 2), Some(shown.formula()));
}

#[test]
fn leave_is_local_to_each_cell_in_this_version() {
    let mut e = editor();
    for column in [2, 3] {
        e.select((2, column), (0, 0));
        let shown = e.formula_gap().unwrap().unwrap();
        assert!(e.leave_gap(&shown).unwrap());
        assert!(!e.use_gap(&shown).unwrap());
    }
    for column in [2, 3] {
        e.select((2, column), (0, 0));
        assert!(e.formula_gap().unwrap().is_none());
    }
    assert_eq!(e.table().export_kept().unwrap(), CSV.as_bytes());
    assert_eq!(e.edits(), 0);
    assert!(!e.can_replay(false));
    e.set(2, 0, "5").unwrap();
    assert!(e.formula_gap().unwrap().is_some());
}

#[test]
fn changed_selection_draft_source_and_cycles_are_not_accepted() {
    let mut e = editor();
    let shown = e.formula_gap().unwrap().unwrap();
    e.select((2, 3), (0, 0));
    assert!(!e.leave_gap(&shown).unwrap());
    e.select((2, 2), (0, 0));
    assert!(!e.use_gap(&shown).unwrap());
    let shown = e.formula_gap().unwrap().unwrap();
    press(&mut e, PhysicalKey::F2, false);
    assert!(!e.use_gap(&shown).unwrap());
    press(&mut e, PhysicalKey::Escape, false);
    let shown = e.formula_gap().unwrap().unwrap();
    for value in ["=C3", "=1/0", "bad"] {
        e.set(2, 0, value).unwrap();
        assert!(e.formula_gap().unwrap().is_none());
        assert!(!e.use_gap(&shown).unwrap());
        assert_eq!(e.table().cell(2, 2), Some("8"));
    }
}
