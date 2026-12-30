use nieuw_os_calculator::{
    decimal::{self, Kind, Value, SCALE},
    exact::{evaluate, Answer},
    model::{Command, Model},
    render::{self, Layout, Rect, Viewport},
};
use nieuw_os_graphics::{
    text::labels::UI,
    theme::{ORBITAAL_CONTRAST, ORBITAAL_DARK, ORBITAAL_LIGHT},
    Canvas, Font, Rect as GraphicRect, Size, Weight,
};

fn shown(answer: Answer) -> (String, bool, String) {
    let fraction = answer.fraction.map_or(String::new(), |(n, d)| {
        format!("{}/{}", n.format().as_str(), d.format().as_str())
    });
    (
        answer.value.format().as_str().into(),
        answer.rounded,
        fraction,
    )
}

fn from_decimal(answer: decimal::Evaluation) -> Answer {
    Answer {
        value: answer.value,
        rounded: answer.rounded,
        fraction: None,
    }
}

#[test]
fn known_values_are_exact_reduced_and_rounded_once() {
    for (text, value, rounded, fraction) in [
        ("1/3", "0,333333333", true, "1/3"),
        ("2/3", "0,666666667", true, "2/3"),
        ("-1/7", "-0,142857143", true, "-1/7"),
        ("1/-7", "-0,142857143", true, "-1/7"),
        ("-1/-7", "0,142857143", true, "1/7"),
        ("4/6", "0,666666667", true, "2/3"),
        ("1/3*3", "1", false, ""),
        ("1/3-1/3", "0", false, ""),
        ("1/3+1/6", "0,5", false, ""),
        ("0.1/3", "0,033333333", true, "1/30"),
        ("0,1 / 3", "0,033333333", true, "1/30"),
        ("((1/3)+(2/(3+4)))*-(5)", "-3,095238095", true, "-65/21"),
        ("--(1/3)", "0,333333333", true, "1/3"),
        ("10000/3", "3333,333333333", true, "10000/3"),
        ("1/7*1234567.89", "176366,841428571", true, "123456789/700"),
        // Nine decimals fit; a tenth does not. A tie goes to the even digit.
        ("0.123456789", "0,123456789", false, ""),
        ("0.1234567892", "0,123456789", true, "308641973/2500000000"),
        ("0.0000000005", "0", true, "1/2000000000"),
        ("0.0000000015", "0,000000002", true, "3/2000000000"),
        ("-0.0000000025", "-0,000000002", true, "-1/400000000"),
        // Ten digits fit in either part, eleven do not.
        ("1/9999999999", "0", true, "1/9999999999"),
        ("0.0000000001", "0", true, ""),
        ("9999999998/3", "3333333332,666666667", true, "9999999998/3"),
        ("9999999998/3+3", "3333333335,666666667", true, ""),
        // Too wide to show, yet the value is the exact one rounded: `decimal` has 0,999999999.
        ("1/3*3.0000000003", "1", true, ""),
        ("\t1 /\t3 * 3", "1", false, ""),
    ] {
        let expected = (value.to_owned(), rounded, fraction.to_owned());
        assert_eq!(shown(evaluate(text).unwrap()), expected, "{text}");
    }
}

#[test]
fn every_answer_matches_the_independent_fraction_reference() {
    let output = std::process::Command::new("python3")
        .args(["-I", "-B", "tests/exact_oracle.py"])
        .output()
        .expect("python3 is the independent reference; not run is not a pass");
    assert!(output.status.success(), "{output:?}");
    let [mut fractions, mut finite, mut wide, mut unknown, mut refused, mut large] = [0; 6];
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let mut fields = line.split('\t');
        let text = fields.next().unwrap();
        let exact: Vec<i128> = fields.map(|field| field.parse().unwrap()).collect();
        let expected = match (decimal::evaluate(text), exact.as_slice()) {
            (Err(error), _) => {
                refused += 1;
                Err(error)
            }
            (Ok(answer), []) => {
                unknown += 1;
                Ok(from_decimal(answer))
            }
            (Ok(_), [_, _]) => {
                large += 1;
                Err(out_of_range(text))
            }
            (Ok(_), &[billionths, n, d]) => {
                let rounded = SCALE % d != 0;
                let ten_digits = n.abs().max(d) < 10_000_000_000;
                *match (rounded, ten_digits) {
                    (false, _) => &mut finite,
                    (true, true) => &mut fractions,
                    (true, false) => &mut wide,
                } += 1;
                let part = |n| Value::from_raw(n * SCALE).unwrap();
                Ok(Answer {
                    value: Value::from_raw(billionths).unwrap(),
                    rounded,
                    fraction: (rounded && ten_digits).then(|| (part(n), part(d))),
                })
            }
            _ => panic!("{line}"),
        };
        assert_eq!(evaluate(text), expected, "{text}");
    }
    let counts = [fractions, finite, wide, unknown, refused, large];
    assert!(counts.iter().all(|count| *count >= 100), "{counts:?}");
}

#[test]
fn input_is_refused_exactly_where_the_decimal_reader_refuses_it() {
    let mut inputs: Vec<String> = [
        "",
        " ",
        ".",
        "1..2",
        "1,2.3",
        "2(3)",
        "(1",
        "1+",
        "1 2",
        ")1(",
        "1/3)",
        "1/3 2",
        "(1/3",
        "1/0",
        "1/(3-3)",
        "-1/-0",
        "1/3/0",
        "1/(1/3-1/3)",
        "1/0.0000000004",
        "\u{221e}",
        "2^3",
        "NaN",
        "1e2",
        "1/3=",
        "9999999999.9999999995",
        "9999999999*9999999999",
        "9999999999/0.000000001",
        "9999999999.999999999+0.000000001",
        "-9999999999.999999999-0.000000001",
        "1/3+99999999999",
    ]
    .map(String::from)
    .to_vec();
    for depth in [32, 33] {
        inputs.push(format!("{}1/3{}", "(".repeat(depth), ")".repeat(depth)));
        inputs.push(format!("{}1/3", "-".repeat(depth)));
    }
    inputs.push(format!("1/3{}", " ".repeat(253)));
    inputs.push(format!("1/3{}", " ".repeat(254)));
    let mut seed = 7u64;
    let mut draw = |alphabet: &[u8], length: usize| -> String {
        (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                alphabet[(seed >> 32) as usize % alphabet.len()] as char
            })
            .collect()
    };
    for length in 0..4000 {
        inputs.push(draw(b"0123+-*/()., ", length % 12));
        inputs.push(draw(b"1379/", length % 257));
    }
    let mut accepted = 0;
    for text in inputs {
        let decimal = decimal::evaluate(&text);
        let answer = evaluate(&text);
        assert_eq!(answer.err(), decimal.err(), "{text}");
        if let (Ok(answer), Ok(decimal)) = (answer, decimal) {
            accepted += 1;
            if !decimal.rounded {
                assert_eq!(answer, from_decimal(decimal), "{text}");
            }
        }
    }
    assert!(accepted > 500, "{accepted}");
    assert_eq!(evaluate("1/(3-3)").unwrap_err().kind, Kind::DivideByZero);
}

#[test]
fn a_calculation_that_grows_too_large_keeps_the_rounded_decimal_answer() {
    let near = "(4999999999+1/8388608/16777216)";
    for text in [
        // Each of these would wrap around to a plausible answer without its check:
        // the digits of a literal (2^128 + 1), then its scale.
        "3.40282366920938463463374607431768211457",
        "0.000000000100000000000000000000000000000",
        // A product of numerators (2^128 + 1), then one of denominators (2^128 - 2^64).
        "5.9649589127497217*0.5704689200685129054721",
        "9999999967/4294967296/4294967296*(9999999967/4294967295/4294967297)",
        // Either cross term of a sum, its denominators, the sum and the difference.
        "1844674407.3709551617+1/4294967296/4294967296",
        "1/4294967296/4294967296+1844674407.3709551617",
        "9/4294967296/4294967296+1/4294967296/4294967297",
        &format!("{near}+{near}"),
        &format!("{near}--{near}"),
        // The step to nine decimals, its remainder doubled, and the shown denominator.
        "0.1234567890123456789012345678901",
        "0.00000000090000000000000000000000000001",
        "1/4294967296/4294967296/4294967296/8388608",
        // Exactly 1/0, which `decimal` accepts.
        "1/(1/3*3-1)",
    ] {
        let decimal = decimal::evaluate(text).unwrap();
        assert!(decimal.rounded, "{text}");
        assert_eq!(evaluate(text).unwrap(), from_decimal(decimal), "{text}");
    }
}

fn out_of_range(text: &str) -> decimal::Error {
    decimal::Error {
        kind: decimal::Kind::Range,
        position: text.len(),
    }
}

#[test]
fn an_exact_value_out_of_range_is_an_error_and_not_a_small_wrong_answer() {
    for (text, stepwise) in [
        // The first factor rounds to zero.
        ("0.0000000004*9999999999*9999999999", "0"),
        ("-0.0000000004*9999999999*9999999999", "0"),
        // Its billionths no longer fit in 128 bits.
        ("0.0000000004*9999999999*9999999999*9999999999", "0"),
        // Exactly ten billion, and a tie that rounds up to it.
        ("(1/3+1/3+1/3)*5000000000*2", "9999999990"),
        ("9999999999.9999999994+0.0000000001", "9999999999,999999999"),
    ] {
        let decimal = decimal::evaluate(text).unwrap();
        assert_eq!(decimal.value.format().as_str(), stepwise, "{text}");
        assert_eq!(evaluate(text), Err(out_of_range(text)), "{text}");
    }
    let last = evaluate("9999999999.9999999994+0.00000000009").unwrap();
    assert_eq!(last.value.format().as_str(), "9999999999,999999999");

    let mut model = Model::new();
    calculate(&mut model, "1/3");
    let answer = model.answer();
    calculate(&mut model, "0.0000000004*9999999999*9999999999");
    assert_eq!(model.status(), UI.calc_digits());
    assert_eq!(model.answer(), answer);
    assert!(!model.current());
}

fn calculate(model: &mut Model, expression: &str) {
    model.command(Command::SelectAll);
    model.paste_clipboard(expression).unwrap();
    model.command(Command::Evaluate);
}

#[test]
fn copy_history_and_undo_use_the_one_exactly_rounded_value() {
    let text = "1/7*1234567.89";
    let value = "176366,841428571";
    let mut model = Model::new();
    calculate(&mut model, text);
    let answer = model.answer();
    assert_ne!(
        answer.unwrap().value,
        decimal::evaluate(text).unwrap().value
    );
    model.command(Command::SelectResult);
    assert_eq!(model.clipboard_selection(), value);

    calculate(&mut model, "1/3*3");
    assert!(!model.answer().unwrap().rounded);
    model.command(Command::RecallOlder);
    model.command(Command::RecallOlder);
    assert_eq!(model.expression(), text);
    model.command(Command::Evaluate);
    assert_eq!(model.answer(), answer);

    model.command(Command::Undo);
    assert_eq!(model.expression(), "1/3*3");
    assert!(!model.current());
    assert_eq!(model.answer(), answer);
    model.command(Command::Redo);
    assert_eq!(model.expression(), text);
    model.command(Command::Evaluate);
    assert_eq!(model.answer(), answer);

    // The History view puts the newest value in the expression.
    model.pointer(Some(20), true, false);
    model.pointer(Some(20), false, true);
    model.command(Command::Activate);
    assert_eq!(model.expression(), value);
}

fn image(model: &Model, view: Viewport) -> Vec<u32> {
    let mut image = vec![0; (view.width() * view.height()) as usize];
    for y in (0..view.height()).step_by(8) {
        for x in (0..view.width()).step_by(32) {
            let tile = Rect {
                x,
                y,
                width: 32.min(view.width() - x),
                height: 8.min(view.height() - y),
            };
            let mut pixels = [0; 256];
            render::render_tile(model, view, tile, &mut pixels).unwrap();
            for (row, line) in pixels[..(tile.width * tile.height) as usize]
                .chunks_exact(tile.width as usize)
                .enumerate()
            {
                let at = ((y + row as u32) * view.width() + x) as usize;
                image[at..at + line.len()].copy_from_slice(line);
            }
        }
    }
    image
}

const VIEWS: [(u32, u32, u32); 6] = [
    (320, 240, 1),
    (320, 484, 1),
    (640, 480, 2),
    (640, 608, 2),
    (640, 968, 2),
    (768, 536, 1),
];

/// The complete result line: every pixel of it is compared, so an answer that
/// is cut, covered or moved fails.
fn line(pixels: &[u32], view: Viewport) -> Vec<u32> {
    let layout = Layout::new(view);
    let title = Font::new(Size::Title, Weight::Semibold, view.scale() == 2);
    let top = layout.result_y * view.scale();
    (top..top + title.height())
        .flat_map(|y| {
            let start = (y * view.width() + layout.x * view.scale()) as usize;
            &pixels[start..start + (layout.width * view.scale()) as usize]
        })
        .copied()
        .collect()
}

/// `None` when the parts do not fit beside each other in this font.
fn drawn(
    view: Viewport,
    size: Size,
    fraction: &str,
    value: &str,
    [surface, text, muted]: [u32; 3],
) -> Option<Vec<u32>> {
    let double = view.scale() == 2;
    let small = Font::new(Size::Small, Weight::Regular, double);
    let font = Font::new(size, Weight::Semibold, double);
    let title = Font::new(Size::Title, Weight::Semibold, double);
    let parts = match fraction.split_once('/') {
        Some((n, d)) => vec!["= ", n, "/", d, " ~ "],
        None if fraction == "~" => vec!["~ "],
        None => vec![],
    };
    let width = Layout::new(view).width * view.scale();
    let mut x = width.checked_sub(font.measure(value))?;
    let value_x = x as i32;
    let mut pixels = vec![surface; (width * title.height()) as usize];
    let region = GraphicRect::new(0, 0, width, title.height());
    let mut canvas = Canvas::new(region, &mut pixels).unwrap();
    canvas.text(value_x, 0, value, font, text);
    for part in parts.into_iter().rev() {
        x = x.checked_sub(small.measure(part))?;
        canvas.text(
            x as i32,
            (font.em() - small.em()) as i32,
            part,
            small,
            muted,
        );
    }
    Some(pixels)
}

#[test]
fn the_fraction_stands_beside_the_whole_answer_in_every_window_and_theme() {
    let [mut large, mut body, mut hidden, mut exact] = [0; 4];
    for (width, height, scale) in VIEWS {
        let view = Viewport::new(width, height, scale).unwrap();
        for (contrast, light, palette) in [
            (false, false, ORBITAAL_DARK),
            (false, true, ORBITAAL_LIGHT),
            (true, false, ORBITAAL_CONTRAST),
        ] {
            let colors = [palette.surface, palette.text, palette.muted];
            // High contrast still has its own muted shade here, so there only the
            // place of the ink counts.
            let ink = |pixels: Vec<u32>| -> Vec<u32> {
                if contrast {
                    let marked = |pixel| u32::from(pixel != palette.surface);
                    pixels.into_iter().map(marked).collect()
                } else {
                    pixels
                }
            };
            for text in [
                "2/3",
                "-1/7",
                "10000/3",
                "-65432/99999",
                "9999999998/3",
                "-9999999998/7",
                "1234567/7654321",
                "300000000/900000001",
                "-9999999997/9999999998",
                "9999999998/3+3",
                // To the pixel: these just fit at scale 1 and 2, and these miss by one.
                "-99999999/333337",
                "-1111111/3333333337",
                "-99999999/33337",
                "-99999999/7",
                "7/2",
                "1/3*3",
                "-9999999999,999999999",
            ] {
                let mut model = Model::new();
                model.system_theme(contrast, light);
                calculate(&mut model, text);
                let (value, rounded, fraction) = shown(model.answer().unwrap());
                let beside = |size| drawn(view, size, &fraction, &value, colors);
                let alone =
                    |size| drawn(view, size, if rounded { "~" } else { "" }, &value, colors);
                let expected = if fraction.is_empty() {
                    *if rounded { &mut hidden } else { &mut exact } += 1;
                    None
                } else if let Some(pixels) = beside(Size::Title) {
                    large += 1;
                    Some(pixels)
                } else if let Some(pixels) = beside(Size::Body) {
                    body += 1;
                    Some(pixels)
                } else {
                    hidden += 1;
                    None
                };
                let expected = expected
                    .or_else(|| alone(Size::Title))
                    .or_else(|| alone(Size::Body));
                assert!(
                    ink(line(&image(&model, view), view)) == ink(expected.unwrap()),
                    "{text} at {width}x{height}"
                );
                assert_eq!(model.status() == UI.rounded(), rounded, "{text}");
            }
        }
    }
    assert!([large, body, hidden, exact].iter().all(|count| *count >= 6));
}

#[test]
fn selecting_a_rounded_answer_marks_only_the_text_that_copy_takes() {
    for (width, height, scale) in VIEWS {
        let view = Viewport::new(width, height, scale).unwrap();
        let layout = Layout::new(view);
        let mut model = Model::new();
        calculate(&mut model, "2/3");
        let before = image(&model, view);
        model.command(Command::SelectResult);
        assert_eq!(model.clipboard_selection(), "0,666666667");
        let after = image(&model, view);
        let font = Font::new(Size::Title, Weight::Semibold, scale == 2);
        let value_x = (layout.x + layout.width) * scale - font.measure("0,666666667");
        let bounds = layout.result_bounds(scale);
        for y in bounds.y * scale..(bounds.y + bounds.height) * scale {
            let row = (y * width) as usize;
            let fraction = row..row + (value_x - 2 * scale) as usize;
            assert!(before[fraction.clone()] == after[fraction]);
        }
        // Between its border, the mark covers the whole answer.
        let inside = ((bounds.y + 1) * scale * width + value_x) as usize;
        let marked = &after[inside..][..(font.measure("0,666666667") - scale) as usize];
        assert!(marked.iter().all(|p| *p == ORBITAAL_DARK.accent_soft));
    }
}
