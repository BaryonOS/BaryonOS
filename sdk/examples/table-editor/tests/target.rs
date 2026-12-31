//! An editor suggestion never changes a table without an explicit, current choice.
use nieuw_os_table_editor::{
    editor::{Editor, NATIVE_LIMITS},
    Table,
};
use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};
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
use nieuw_os_spreadsheet::{typed_number, Address, Calculation, Value};
const CSV: &str = "A,B,C\n2,3.5,=A2+B2\n";
fn editor() -> Editor {
    let mut e = Editor::document(Table::import(CSV.as_bytes(), NATIVE_LIMITS).unwrap()).unwrap();
    e.select((1, 2), (0, 0));
    e
}
#[test]
fn current_choice_only_and_one_undo() {
    let want = typed_number("8.25").unwrap().unwrap().value;
    let mut e = editor();
    assert!(e.can_target());
    let choices = e.target(want).unwrap();
    assert_eq!(choices.iter().flatten().count(), 2);
    assert_eq!(e.edits(), 0);
    for shown in choices.iter().flatten() {
        let mut other = editor();
        assert!(!other.apply_target(shown).unwrap());
        let fresh = other
            .target(want)
            .unwrap()
            .into_iter()
            .flatten()
            .find(|c| c.proposal() == shown.proposal())
            .unwrap();
        assert!(other.apply_target(&fresh).unwrap());
        assert_eq!(other.edits(), 1);
        assert_eq!(
            Calculation::new(|at| other.input(at))
                .unwrap()
                .value(Address::parse("C2").unwrap()),
            Ok(Value::Number(shown.proposal().gives))
        );
        press(&mut other, PhysicalKey::Z, true);
        assert_eq!(other.table().export_kept().unwrap(), CSV.as_bytes());
        assert!(!other.apply_target(&fresh).unwrap());
        press(&mut other, PhysicalKey::Y, true);
        assert_ne!(other.table().export_kept().unwrap(), CSV.as_bytes());
    }
    e.select((1, 0), (0, 0));
    assert!(!e.can_target());
    assert!(!e.apply_target(choices[0].as_ref().unwrap()).unwrap());
    e.set(1, 2, "=A2/B2").unwrap();
    e.set(1, 1, "0").unwrap();
    e.select((1, 2), (0, 0));
    assert_eq!(e.target(want).unwrap(), [None; 2]);
}

#[test]
fn target_menu_tracks_selection_edits_and_undo() {
    let mut e = editor();
    e.set(1, 2, "=A2/B2").unwrap();
    assert!(e.can_target());
    e.select((1, 1), (0, 0));
    assert!(!e.can_target());
    e.select((1, 2), (0, 0));
    assert!(e.can_target());
    e.set(1, 1, "0").unwrap();
    assert!(!e.can_target());
    press(&mut e, PhysicalKey::Z, true);
    assert!(e.can_target());
    e.set(1, 0, "9999999999").unwrap();
    e.set(1, 2, "=A2*B2").unwrap();
    assert!(!e.can_target());
}
