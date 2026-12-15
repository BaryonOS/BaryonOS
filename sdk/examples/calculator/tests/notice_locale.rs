use nieuw_os_calculator::{
    decimal::{Kind, SCALE},
    model::{Command, Model, Notice, PasteError},
};

#[test]
fn division_by_zero_preserves_input_for_correction() {
    let mut model = Model::new();
    for byte in b"8/0" {
        model.command(Command::Insert(*byte));
    }
    model.command(Command::Evaluate);
    assert!(matches!(model.notice(), Notice::Arithmetic(e) if e.kind == Kind::DivideByZero));
    assert_eq!(
        model.status(),
        if cfg!(feature = "locale-nl") {
            "Delen door nul kan niet."
        } else {
            "Cannot divide by zero."
        }
    );
    assert_eq!(model.expression(), "8/0");
    assert_eq!(model.caret(), 3);
    assert_eq!(model.answer(), None);
    assert!(!model.current());

    model.command(Command::Backspace);
    model.command(Command::Insert(b'2'));
    model.command(Command::Evaluate);
    assert_eq!(model.notice(), Notice::None);
    assert_eq!(model.answer().unwrap().value.raw(), 4 * SCALE);
    assert_eq!((model.evaluations(), model.failures()), (1, 1));
}

#[test]
fn rejected_paste_explains_valid_input_and_keeps_the_selection() {
    let mut model = Model::new();
    model.paste_clipboard("2+3").unwrap();
    model.command(Command::SelectAll);
    assert_eq!(
        model.paste_clipboard("12x456"),
        Err(PasteError::Unsupported)
    );
    assert_eq!(model.notice(), Notice::ClipboardUnsupported);
    assert_eq!(
        model.status(),
        if cfg!(feature = "locale-nl") {
            "Plak alleen getallen en + - * / ( )."
        } else {
            "Paste numbers and + - * / ( ) only."
        }
    );
    assert_eq!(model.expression(), "2+3");
    assert_eq!(model.selection(), 0..3);
    model.paste_clipboard("12*456").unwrap();
    assert_eq!(model.expression(), "12*456");
    assert_eq!(model.notice(), Notice::None);
    assert_eq!(model.evaluations(), 0);
}

#[test]
fn error_messages_fit_the_narrowest_status_line_at_both_scales() {
    use nieuw_os_calculator::{
        decimal::Error,
        render::{Layout, Viewport},
    };
    use nieuw_os_graphics::{Font, Size, Weight};
    for scale in [1, 2] {
        let font = Font::new(Size::Small, Weight::Regular, scale == 2);
        let view = Viewport::new(320 * scale, 484 * scale, scale).unwrap();
        let width = Layout::new(view).status_bounds(scale).width * scale;
        let check = |notice: Notice| {
            let text = notice.label();
            assert!(
                !text.is_empty() && font.measure(text) <= width,
                "{text:?} needs {} px, available {width}",
                font.measure(text)
            );
        };
        for kind in [
            Kind::Empty,
            Kind::Syntax,
            Kind::DivideByZero,
            Kind::Range,
            Kind::TooLong,
            Kind::Nesting,
            Kind::Unsupported,
        ] {
            check(Notice::Arithmetic(Error { kind, position: 0 }));
        }
        for notice in [
            Notice::TooLong,
            Notice::InputLost,
            Notice::ClipboardCopied,
            Notice::ClipboardEmpty,
            Notice::ClipboardSelection,
            Notice::ClipboardTooLong,
            Notice::ClipboardUnavailable,
            Notice::ClipboardUnsupported,
        ] {
            check(notice);
        }
    }
}
