use nieuw_os_spreadsheet::{
    decimal::{evaluate, Value},
    target::{solve, supported, Proposal, Step::*},
    Address, Cell, MAX_INPUT,
};

fn n(s: &str) -> Value {
    evaluate(s).unwrap().value
}
fn at(column: usize) -> Address {
    Address::new(column, 2).unwrap()
}
fn choices(row: [&str; 3], goal: &str) -> [Option<Proposal>; 2] {
    solve(
        at(2),
        n(goal),
        |a| Cell::Input(row[a.column()]),
        |a| if a == at(0) { Whole } else { Cents },
    )
    .unwrap()
}

#[test]
fn actual_result_after_step_and_relative_order() {
    let [Some(b), Some(a)] = choices(["3", "10", "=a2*$B2"], "37") else {
        panic!()
    };
    assert_eq!(
        (b.cell, b.from, b.to, b.gives.value),
        (at(1), n("10"), n("12.33"), n("36.99"))
    );
    assert_eq!(
        (a.cell, a.from, a.to, a.gives.value),
        (at(0), n("3"), n("4"), n("40"))
    );
    assert_eq!(choices(["3", "10", "=A2*B2"], "35")[1], None);
    assert_eq!(choices(["0", "5", "=A2+B2"], "6")[0].unwrap().cell, at(1));
}

#[test]
fn subtraction_and_division_change_one_input() {
    let diff = choices(["8", "2", "=A2-B2"], "4");
    assert_eq!(diff.map(|p| p.unwrap().to), [n("6"), n("4")]);
    let ratio = choices(["8", "2", "=A2/B2"], "3");
    assert_eq!(ratio.map(|p| p.unwrap().to), [n("6"), n("2.67")]);
    assert!(ratio[1].unwrap().gives.rounded);
    assert_eq!(
        choices(["8", "2", "=A2/B2"], "0").map(|p| p.map(|v| v.to)),
        [Some(n("0")), None]
    );
    assert_eq!(choices(["-2", "3", "=A2*B2"], "-8")[0].unwrap().to, n("4"));
}

#[test]
fn refuse_invalid_inputs_and_non_improvements() {
    for row in [
        ["0", "0", "=A2*B2"],
        ["1", "0", "=A2/B2"],
        ["=B2", "3", "=A2+B2"],
        ["3", "1", "=a2+$A2"],
        ["2", "3", "=A1+B2"],
        ["2", "3", "=C2+B2"],
        ["2", "3", "=A2+B2+0"],
        ["2", "3", "=A2+B2"],
        ["8", "9", "=A2+B2"],
        ["9999999999", "9999999999", "=A2*B2"],
        ["1", &"0".repeat(MAX_INPUT + 1), "=A2+B2"],
    ] {
        assert_eq!(choices(row, "5"), [None; 2], "{row:?}");
    }
    assert!(!supported(at(2), |a| if a == at(2) {
        Cell::Input("=A2+B2")
    } else {
        Cell::Text("2")
    }));
    assert_eq!(
        choices(["1", "2", "=A2-B2"], "9999999999.999999999"),
        [None; 2]
    );
}

#[test]
fn unavailable_without_a_numeric_result() {
    for (a, b, op, expected) in [
        ("1", "0", "=A2/B2", false),
        ("0", "1", "=A2/B2", true),
        ("9999999999", "2", "=A2*B2", false),
        ("9999999999", "1", "=A2*B2", true),
        ("9999999999", "1", "=A2+B2", false),
    ] {
        assert_eq!(
            supported(at(2), |cell| Cell::Input([a, b, op][cell.column()])),
            expected,
            "{a}, {b}, {op}"
        );
    }
}

#[test]
fn nonnegative_limit_applies_after_rounding_the_input() {
    for (column, goal) in [(0, "1.5"), (1, "1.995")] {
        let options = choices(["2", "2", "=A2+B2"], goal);
        let change = options
            .iter()
            .flatten()
            .find(|p| p.cell == at(column))
            .unwrap();
        assert_eq!((change.to, change.gives.value), (n("0"), n("2")));
    }
    assert_eq!(choices(["2", "2", "=A2+B2"], "1.499"), [None; 2]);
    assert!(choices(["2", "2", "=A2+B2"], "1.994")
        .iter()
        .flatten()
        .all(|p| p.cell != at(1)));
    // A negative divisor can also give an inverse of exactly half a step below zero.
    let [Some(change), Some(_)] = choices(["2", "-2", "=A2*B2"], "1") else {
        panic!()
    };
    assert_eq!(
        (change.cell, change.to, change.gives.value),
        (at(0), n("0"), n("0"))
    );
}
