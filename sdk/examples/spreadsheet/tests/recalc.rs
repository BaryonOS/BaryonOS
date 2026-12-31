use nieuw_os_calculator::decimal::{Kind, SCALE};
use nieuw_os_spreadsheet::{
    move_references, Address, Calculation, Cell, CellError, Error, Sheet, Shift, Value, MAX_CELLS,
    MAX_INPUT, MAX_READS,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell as Counter;

/// Heap of the present thread: bytes in use, their peak, and allocations that
/// still succeed. The default `realloc` has the old and the new block at once.
struct Heap;
thread_local! {
    static USED: Counter<isize> = const { Counter::new(0) };
    static PEAK: Counter<isize> = const { Counter::new(0) };
    static ALLOWED: Counter<usize> = const { Counter::new(usize::MAX) };
}
#[global_allocator]
static HEAP: Heap = Heap;
// SAFETY: every block comes from and returns to `System` with its own layout.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ALLOWED.get() == 0 {
            return core::ptr::null_mut();
        }
        ALLOWED.set(ALLOWED.get() - 1);
        USED.set(USED.get() + layout.size() as isize);
        PEAK.set(PEAK.get().max(USED.get()));
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        USED.set(USED.get() - layout.size() as isize);
        // SAFETY: the caller keeps the contract of `dealloc`.
        unsafe { System.dealloc(block, layout) }
    }
}

fn address(input: &str) -> Address {
    Address::parse(input).unwrap()
}
fn set(sheet: &mut Sheet, at: &str, source: &str) {
    sheet.set(address(at), source).unwrap();
}
fn raw(sheet: &Sheet, at: &str) -> i128 {
    match sheet.value(address(at)) {
        Ok(Value::Number(number)) => number.value.raw(),
        other => panic!("{at}: {other:?}"),
    }
}

/// `3`, `0,333333333~` when rounded, `"text"`, `empty`, or `A1 Syntax 4`.
fn show(result: Result<Value, Error>) -> String {
    match result {
        Ok(Value::Empty) => "empty".into(),
        Ok(Value::Text(text)) => format!("\"{text}\""),
        Ok(Value::Number(number)) => {
            let mark = if number.rounded { "~" } else { "" };
            format!("{}{mark}", number.value.format().as_str())
        }
        Err(Error::Cell {
            address,
            kind,
            position,
        }) => {
            let kind = match kind {
                CellError::Arithmetic(kind) => format!("{kind:?}"),
                kind => format!("{kind:?}"),
            };
            match position {
                Some(at) => format!("{address} {kind} {at}"),
                None => format!("{address} {kind}"),
            }
        }
        Err(error) => format!("{error:?}"),
    }
}

/// All 4,096 cells, as typed.
struct Grid(Vec<String>);
impl Grid {
    fn new(cells: &[(&str, &str)]) -> Self {
        let mut grid = Self(vec![String::new(); 4096]);
        for (at, input) in cells {
            grid.set(address(at), input);
        }
        grid
    }
    fn index(at: Address) -> usize {
        (at.row() - 1) * 16 + at.column()
    }
    fn at(index: usize) -> Address {
        Address::new(index % 16, index / 16 + 1).unwrap()
    }
    fn set(&mut self, at: Address, input: &str) {
        self.0[Self::index(at)] = input.into();
    }
    fn get(&self, at: Address) -> Cell<'_> {
        Cell::Input(&self.0[Self::index(at)])
    }
    fn calculation<'g>(&'g self) -> Calculation<'g, impl Fn(Address) -> Cell<'g>> {
        Calculation::new(|at| self.get(at)).unwrap()
    }
    fn ask(&self, at: &str) -> String {
        show(self.calculation().value(address(at)))
    }
}

/// One sheet with every kind of cell; the formula stands in P9.
fn check(cases: &[(&str, &str)]) {
    let mut grid = Grid::new(&[
        ("A1", "1"),
        ("A2", ""),
        ("A3", "0"),
        ("A4", "abc"),
        ("A5", "=1/0"),
        ("B1", "2"),
        ("B2", "3,5"),
        ("B3", "1.2.3"),
        ("B4", "'"),
        ("B5", "=A2"),
        ("B6", "=A4"),
        ("C1", "=1/3"),
        ("C2", "=A1+"),
        ("C3", "=Q1"),
        ("C4", "=SUM(1,5)"),
        ("C5", "9999999999"),
        ("C6", "9999999999"),
        ("D1", "-4"),
    ]);
    for (formula, expected) in cases {
        grid.set(address("P9"), formula);
        assert_eq!(grid.ask("P9"), *expected, "{formula}");
    }
}

#[test]
fn dependency_diamond_recalculates_after_edit_and_retains_source() {
    let mut sheet = Sheet::default();
    set(&mut sheet, "A1", "10");
    set(&mut sheet, "A2", "=A1*2");
    set(&mut sheet, "B1", "=A1+3");
    set(&mut sheet, "C1", "=A2+B1");
    assert_eq!(raw(&sheet, "C1"), 33 * SCALE);
    set(&mut sheet, "A1", "20");
    assert_eq!(raw(&sheet, "C1"), 63 * SCALE);
    assert_eq!(sheet.input(address("C1")), Some("=A2+B1"));
    set(&mut sheet, "A1", "");
    assert_eq!(sheet.value(address("A1")), Ok(Value::Empty));
    assert_eq!(raw(&sheet, "C1"), 3 * SCALE);
    set(&mut sheet, "A1", "-2");
    assert_eq!(raw(&sheet, "C1"), -3 * SCALE);
}

#[test]
fn references_are_values_without_changing_precedence() {
    let mut sheet = Sheet::default();
    set(&mut sheet, "A1", "-2");
    set(&mut sheet, "B2", "=3*A1--1");
    assert_eq!(raw(&sheet, "B2"), -5 * SCALE);
    set(&mut sheet, "B2", "=A1*A1+(12,5/2)");
    assert_eq!(raw(&sheet, "B2"), 10 * SCALE + SCALE / 4);
    set(&mut sheet, "B2", "=A1+A1+A1");
    assert_eq!(raw(&sheet, "B2"), -6 * SCALE);
}

#[test]
fn cycle_and_division_errors_are_not_zero_and_repair_recalculates() {
    let mut sheet = Sheet::default();
    set(&mut sheet, "A1", "=B1");
    set(&mut sheet, "B1", "=A1");
    assert_eq!(show(sheet.value(address("A1"))), "A1 Cycle");
    set(&mut sheet, "B1", "2");
    assert_eq!(raw(&sheet, "A1"), 2 * SCALE);
    set(&mut sheet, "B1", "=3/0");
    assert_eq!(show(sheet.value(address("A1"))), "B1 DivideByZero 2");
    set(&mut sheet, "B1", "=P256");
    assert_eq!(raw(&sheet, "A1"), 0);
    set(&mut sheet, "P256", "4");
    assert_eq!(raw(&sheet, "A1"), 4 * SCALE);
}

#[test]
fn rounded_values_remain_visible_through_dependencies() {
    check(&[
        ("=C1", "0,333333333~"),
        ("=C1*3", "0,999999999~"),
        ("=C1+1", "1,333333333~"),
        ("=1+C1", "1,333333333~"),
        ("=1-C1", "0,666666667~"),
        ("=-C1", "-0,333333333~"),
        ("=1/2*3", "1,5"),
        ("=0,0000000001", "0~"),
        ("=SUM(A1:C1)", "3,333333333~"),
        ("=MIN(A1:C1)", "0,333333333~"),
        ("=MAX(A1:C1)", "2~"),
        ("=AVERAGE(A1:B1;3)", "2"),
        ("=AVERAGE(A1:B1;1)", "1,333333333~"),
        ("=IF(1;C1;0)", "0,333333333~"),
        ("=IF(C1>0;1;0)", "1"),
        ("=IFERROR(C1;0)", "0,333333333~"),
        ("=IFERROR(1/0;C1)", "0,333333333~"),
    ]);
}

#[test]
fn canonical_addresses_and_malformed_sources_fail_explicitly() {
    for bad in [
        "",
        "A",
        "1",
        "AA1",
        "a1",
        "$A1",
        "A0",
        "A01",
        "A257",
        "A999",
        "Q1",
        "Z64",
        "1A",
        "A-1",
        "A+1",
        " A1",
        "A1 ",
        "漢1",
        "A漢",
        "A99999999999999999999999",
    ] {
        assert_eq!(Address::parse(bad), Err(Error::InvalidAddress), "{bad}");
    }
    assert_eq!((address("P256").column(), address("P256").row()), (15, 256));
    assert_eq!((address("A1").column(), address("A1").row()), (0, 1));
    assert_eq!(address("B12").to_string(), "B12");
    assert_eq!(Address::new(1, 12), Some(address("B12")));
    for (column, row) in [(16, 1), (0, 0), (0, 257), (usize::MAX, usize::MAX)] {
        assert_eq!(Address::new(column, row), None);
    }
    let mut sheet = Sheet::default();
    for (source, expected) in [
        ("=A0", "B1 InvalidReference 1"),
        ("=AA1", "B1 InvalidReference 1"),
        ("=A999", "B1 InvalidReference 1"),
        ("99999999999", "B1 Range 0"),
        ("=1;2", "B1 Syntax 2"),
        ("=9999999999*2", "B1 Range 11"),
    ] {
        set(&mut sheet, "B1", source);
        assert_eq!(show(sheet.value(address("B1"))), expected);
        assert_eq!(sheet.input(address("B1")), Some(source));
    }
}

#[test]
fn a_cell_is_empty_a_number_literal_text_or_a_formula() {
    for (input, expected) in [
        ("", "empty"),
        ("2026", "2026"),
        ("0012", "12"),
        ("+5", "5"),
        ("-1,5", "-1,5"),
        ("1.5", "1,5"),
        (".5", "0,5"),
        (" 12 ", "12"),
        ("1.234,56", "A1 Syntax 5"),
        ("1.2.3", "A1 Syntax 3"),
        ("  1.2.3", "A1 Syntax 5"),
        ("1,,2", "A1 Syntax 2"),
        ("99999999999", "A1 Range 0"),
        ("-99999999999", "A1 Range 1"),
        ("'", "\"\""),
        ("'=A1", "\"=A1\""),
        ("'12 ", "\"12 \""),
        ("text", "\"text\""),
        ("  two words ", "\"  two words \""),
        ("1+2", "\"1+2\""),
        ("1 2", "\"1 2\""),
        ("--1", "\"--1\""),
        ("-", "\"-\""),
        (".", "\".\""),
        (" ", "\" \""),
        ("12 €", "\"12 €\""),
        ("١٢", "\"١٢\""),
        ("=1+1", "2"),
        (" =1+1", "2"),
    ] {
        assert_eq!(Grid::new(&[("A1", input)]).ask("A1"), expected, "{input}");
    }
    for text in ["2026", "0012", "=A1", "'x", "1.2.3", " ", "漢"] {
        let mut calculation = Calculation::new(|_| Cell::Text(text)).unwrap();
        assert_eq!(calculation.value(address("A1")), Ok(Value::Text(text)));
    }
    let mut calculation = Calculation::new(|_| Cell::Text("")).unwrap();
    assert_eq!(calculation.value(address("A1")), Ok(Value::Empty));
}

#[test]
fn references_and_names_ignore_case_and_dollars_and_stay_inside_the_sheet() {
    check(&[
        ("=a1+$b$1+B$1+$b1", "7"),
        ("=sum(a1:$b$1)", "3"),
        ("=Som(A1;B1)", "3"),
        ("=gemiddelde(A1;B1)", "1,5"),
        ("=ALS(1;2;3)", "2"),
        ("=als.fout(1/0;2)", "2"),
        ("=SUM (A1)", "1"),
        ("=P256", "0"),
        ("=Q1", "P9 InvalidReference 1"),
        ("=1+A257", "P9 InvalidReference 3"),
        ("=A01", "P9 InvalidReference 1"),
        ("=A99999999999999999999999", "P9 InvalidReference 1"),
        ("=SUM(A1:A257)", "P9 InvalidReference 8"),
        ("=SUM(Q1:A1)", "P9 InvalidReference 5"),
        ("=foo", "P9 UnknownName 1"),
        ("=A", "P9 UnknownName 1"),
        ("=$", "P9 UnknownName 1"),
        ("=A$$1", "P9 UnknownName 1"),
        ("=A1$", "P9 UnknownName 1"),
        ("=SUM", "P9 UnknownName 1"),
        ("=1+COUNT(A1)", "P9 UnknownName 3"),
        ("=SUMME(A1)", "P9 UnknownName 1"),
        ("=größe", "P9 UnknownName 1"),
        ("=SUM(naïef)", "P9 UnknownName 5"),
    ]);
}

#[test]
fn spelling_mistakes_carry_the_byte_position_as_typed() {
    check(&[
        ("=", "P9 Empty 1"),
        ("  =  ", "P9 Empty 5"),
        ("=1+", "P9 Syntax 3"),
        ("  = 1 + ", "P9 Syntax 8"),
        ("  =1/0", "P9 DivideByZero 4"),
        ("=1/0+foo", "P9 UnknownName 5"),
        ("=A5+1/0", "A5 DivideByZero 2"),
        ("\u{a0}=1 +\u{a0}2\u{a0}", "3"),
        ("=\"é\"+1", "P9 Text 5"),
        ("=\"é\" 1", "P9 Syntax 6"),
        ("=\"open", "P9 Syntax 1"),
        ("=€", "P9 Syntax 1"),
        ("=(1", "P9 Syntax 3"),
        ("=1)", "P9 Syntax 2"),
        ("=1 2", "P9 Syntax 3"),
        ("=1.2.3", "P9 Syntax 4"),
        ("=.", "P9 Syntax 1"),
        ("=*2", "P9 Syntax 1"),
        ("==1", "P9 Syntax 1"),
        ("=A1=1", "P9 Syntax 3"),
        ("=A1:B2", "P9 Syntax 3"),
        ("=SUM(A1:B2+1)", "P9 Syntax 10"),
        ("=SUM(A1:5)", "P9 Syntax 8"),
        ("=SUM(A1:)", "P9 Syntax 8"),
        ("=SUM((A1:B2))", "P9 Syntax 8"),
        ("=IF(A1:B2;1;2)", "P9 Syntax 6"),
        ("=IFERROR(A1:B2;1)", "P9 Syntax 11"),
        ("=SUM()", "P9 Syntax 5"),
        ("=SUM(A1;)", "P9 Syntax 8"),
        ("=SUM(;A1)", "P9 Syntax 5"),
        ("=SUM(A1", "P9 Syntax 7"),
        ("=IF(1;2)", "P9 Syntax 7"),
        ("=IF(1;2;3;4)", "P9 Syntax 9"),
        ("=IF((A1=1);2;3)", "P9 Syntax 7"),
        ("=IF(1=1=1;2;3)", "P9 Syntax 7"),
        ("=IFERROR(1)", "P9 Syntax 10"),
        ("=IFERROR(1;2;3)", "P9 Syntax 12"),
    ]);
}

#[test]
fn a_comma_is_a_decimal_sign_or_a_separator_but_never_a_guess() {
    check(&[
        ("=12,5/2", "6,25"),
        ("=(1,5)", "1,5"),
        ("=1,5*SUM(A1)", "1,5"),
        ("=SUM(A1)*1,5", "1,5"),
        ("=SUM(1,5)", "P9 AmbiguousComma 6"),
        ("=SUM((1,5))", "P9 AmbiguousComma 7"),
        ("=SUM(1.5,2,5)", "P9 AmbiguousComma 10"),
        ("=1,5+SUM(1,5)", "P9 AmbiguousComma 10"),
        ("=IF(1,5,2)", "P9 AmbiguousComma 5"),
        ("=SUM(1.5,2)", "3,5"),
        ("=SUM(A1,5)", "6"),
        ("=SUM(1,A1)", "2"),
        ("=SUM(1, 5)", "6"),
        ("=SUM(1 ,5)", "6"),
        ("=SUM(1,.5)", "1,5"),
        ("=SUM(1,-5)", "-4"),
        ("=SUM(,5)", "P9 Syntax 5"),
        ("=SUM(1;5)", "6"),
        ("=SUM(1,5;2)", "3,5"),
        ("=SUM(,5;2)", "2,5"),
        ("=SUM(A1,5;2)", "P9 Syntax 7"),
        ("=SUM(1;2)+SUM(1,5)", "4,5"),
        ("=IF(\";\"=\"\",A1,B1)", "2"),
        ("=IF(\"1,5\"=\"1,5\";1;2)", "1"),
        ("=IFERROR(\"a;b\",5)", "\"a;b\""),
        ("=IF(\";\"=\"\",1,5)", "P9 AmbiguousComma 12"),
    ]);
}

#[test]
fn arithmetic_counts_empty_as_zero_and_refuses_text() {
    check(&[
        ("=A2+1", "1"),
        ("=1-A2", "1"),
        ("=A2*5", "0"),
        ("=1/A2", "P9 DivideByZero 2"),
        ("=1/A3", "P9 DivideByZero 2"),
        ("=A2", "0"),
        ("=-A2", "0"),
        ("=B5", "0"),
        ("=(A2)", "0"),
        ("=IF(1;A2;5)", "0"),
        ("=IFERROR(A2;5)", "0"),
        ("=A4", "\"abc\""),
        ("=\"\"", "\"\""),
        ("=\"漢 é\"", "\"漢 é\""),
        ("=A4+1", "P9 Text 3"),
        ("=1*A4", "P9 Text 2"),
        ("=-A4", "P9 Text 1"),
        ("=+A4", "P9 Text 1"),
        ("=1+B4", "P9 Text 2"),
        ("=B6+1", "P9 Text 3"),
        ("=A5+1", "A5 DivideByZero 2"),
        ("=1+B3", "B3 Syntax 3"),
        ("=C5+C6", "P9 Range 3"),
        ("=-C5-C6", "P9 Range 4"),
        ("=C5*C6", "P9 Range 3"),
        ("=99999999999", "P9 Range 1"),
        ("=1-2*3/4", "-0,5"),
        ("=8/4/2", "1"),
        ("=2--3*-(1+1)", "-4"),
        ("=-9999999999,999999999*9999999999,999999999", "P9 Range 22"),
        ("=-9999999999,999999999/-9999999999,999999999", "1"),
    ]);
}

#[test]
fn functions_keep_empty_zero_text_and_error_apart() {
    // A1:A4 holds 1, nothing, 0 and text; A5 an error.
    check(&[
        ("=SUM(A1:A4)", "1"),
        ("=MIN(A1:A4)", "0"),
        ("=MAX(A1:A4)", "1"),
        ("=AVERAGE(A1:A4)", "0,5"),
        ("=SUM(A1:A5)", "A5 DivideByZero 2"),
        ("=MIN(A1:A5)", "A5 DivideByZero 2"),
        ("=MAX(A1:A5)", "A5 DivideByZero 2"),
        ("=AVERAGE(A1:A5)", "A5 DivideByZero 2"),
        ("=SUM(B3:A5)", "B3 Syntax 3"),
        // Not a single number.
        ("=SUM(A2;A4)", "0"),
        ("=SUM(N1:O9)", "0"),
        ("=MIN(A2;A4)", "P9 NoNumbers 1"),
        ("=1+MAX(N1:O9)", "P9 NoNumbers 3"),
        ("=AVERAGE(A2)", "P9 NoNumbers 1"),
        // Only below or above zero, so no start value shows through.
        ("=MAX(D1;-9)", "-4"),
        ("=MIN(B1;9)", "2"),
        // One reference skips like a range, an expression does not.
        ("=AVERAGE(B1;A2;A4;B6)", "2"),
        ("=AVERAGE(B1;(A2))", "1"),
        ("=AVERAGE(B1;B5)", "1"),
        ("=SUM(\"5\")", "P9 Text 5"),
        ("=SUM(1;(A4))", "P9 Text 7"),
        ("=MIN(1;IF(1;A4;0))", "P9 Text 7"),
        ("=SUM(A5;\"x\")", "A5 DivideByZero 2"),
        ("=SUM(A1:B2;10;B1*2)", "20,5"),
        // Corners in any order.
        ("=SUM(B2:A1)", "6,5"),
        ("=SUM(A2:B1)", "6,5"),
        ("=SUM(B1:A2)", "6,5"),
        ("=SUM(A1:A1)", "1"),
        ("=SUM(MAX(A1:B2);MIN(A1:B2))", "4,5"),
        // The sum is bounded once, at the end.
        ("=SUM(C5;C6;-9999999999)", "9999999999"),
        ("=SUM(C5;C6)", "P9 Range 1"),
        ("=AVERAGE(C5;C6)", "P9 Range 1"),
    ]);
}

#[test]
fn if_compares_and_calculates_only_the_chosen_branch() {
    check(&[
        ("=IF(2;3;4)", "3"),
        ("=IF(-1;3;4)", "3"),
        ("=IF(0;3;4)", "4"),
        ("=IF(A2;3;4)", "4"),
        ("=IF(A4;3;4)", "P9 Text 4"),
        ("=IF( \"\";3;4)", "P9 Text 5"),
        ("=IF(A5;3;4)", "A5 DivideByZero 2"),
        ("=IF(1=1;3;4)", "3"),
        ("=IF(1<>1;3;4)", "4"),
        ("=IF(1<1;3;4)", "4"),
        ("=IF(1<2;3;4)", "3"),
        ("=IF(1<=1;3;4)", "3"),
        ("=IF(2<=1;3;4)", "4"),
        ("=IF(1>1;3;4)", "4"),
        ("=IF(2>1;3;4)", "3"),
        ("=IF(1>=1;3;4)", "3"),
        ("=IF(1>=2;3;4)", "4"),
        ("=IF(A1+1 = B1;3;4)", "3"),
        ("=IF(A2=0;3;4)", "3"),
        ("=IF(A2=\"\";3;4)", "3"),
        ("=IF(\"\"<>A2;3;4)", "4"),
        ("=IF(A2=A4;3;4)", "4"),
        ("=IF(A2=N1;3;4)", "3"),
        ("=IF(A2<1;3;4)", "3"),
        ("=IF(A3=\"\";3;4)", "4"),
        ("=IF(A4=0;3;4)", "4"),
        ("=IF(1<>A4;3;4)", "3"),
        ("=IF(A4=\"abc\";3;4)", "3"),
        ("=IF(A4=\"ABC\";3;4)", "4"),
        ("=IF(A4=\"abc \";3;4)", "4"),
        ("=IF(A4<>\"abc\";3;4)", "4"),
        ("=IF(A4<1;3;4)", "P9 Text 6"),
        ("=IF(A4>=\"abc\";3;4)", "P9 Text 6"),
        ("=IF(A2<\"\";3;4)", "P9 Text 6"),
        ("=IF(A5=1/0;3;4)", "A5 DivideByZero 2"),
        ("=IF(1=1/0;3;4)", "P9 DivideByZero 7"),
        ("=IF(1;\"yes\";1/0)", "\"yes\""),
        ("=IF(0;A5;\"no\")", "\"no\""),
        ("=IF(1;P9;2)", "P9 Cycle"),
        ("=IF(0;P9;2)", "2"),
        ("=IF(1/0;1;P9)", "P9 DivideByZero 5"),
        ("=IF(1;2;99999999999)", "2"),
        // The branch that is not chosen must be well formed.
        ("=IF(1;2;1+)", "P9 Syntax 10"),
        ("=IF(0;foo;2)", "P9 UnknownName 6"),
        ("=IF(1;2;SUM(A1:Q9))", "P9 InvalidReference 15"),
        ("=IF(1;2;Q1)", "P9 InvalidReference 8"),
        ("=IF(1;2;1.2.3)", "P9 Syntax 11"),
        ("=IF(1;2;IFERROR(1))", "P9 Syntax 17"),
        ("=IF(1,2,SUM(1,5))", "P9 AmbiguousComma 5"),
        ("=IF(A1,A1,SUM(1,5))", "P9 AmbiguousComma 15"),
        ("=IF(A5;foo;2)", "P9 UnknownName 7"),
        ("=IF(0;IF(1;P9;P9);IF(1;5;P9))", "5"),
    ]);
}

#[test]
fn iferror_catches_results_but_not_the_spelling_of_its_own_formula() {
    check(&[
        ("=IFERROR(1;P9)", "1"),
        ("=IFERROR(1/0;2)", "2"),
        ("=IFERROR(C5*C5;2)", "2"),
        ("=IFERROR(99999999999;2)", "2"),
        ("=IFERROR(A4+1;2)", "2"),
        ("=IFERROR(MIN(A2);2)", "2"),
        ("=IFERROR(SUM(A1:A5);2)", "2"),
        ("=IFERROR(IF(A4<1;1;1);2)", "2"),
        // Any error of a referenced cell, also a spelling mistake there.
        ("=IFERROR(B3;2)", "2"),
        ("=IFERROR(C2;2)", "2"),
        ("=IFERROR(C3;2)", "2"),
        ("=IFERROR(C4;2)", "2"),
        ("=IFERROR(A5;A5)", "A5 DivideByZero 2"),
        ("=IFERROR(1/0;1/0)", "P9 DivideByZero 14"),
        ("=IFERROR(1/0;\"none\")", "\"none\""),
        ("=IFERROR(IFERROR(1/0;1/0);3)+1", "4"),
        ("=IFERROR(1/0+;2)", "P9 Syntax 13"),
        ("=IFERROR(foo;2)", "P9 UnknownName 9"),
        ("=IFERROR(Q1;2)", "P9 InvalidReference 9"),
        ("=IFERROR(SUM(1,5),2)", "P9 AmbiguousComma 14"),
        ("=IFERROR(1;2+)", "P9 Syntax 13"),
        ("=IFERROR(1/0;2)+IFERROR(1/0;", "P9 Syntax 28"),
    ]);
}

#[test]
fn nesting_has_an_exact_limit_that_errors_do_not_shift() {
    let deep = |open: &str, middle: &str, close: &str, depth: usize| {
        format!("={}{middle}{}", open.repeat(depth), close.repeat(depth))
    };
    check(&[
        (&deep("(", "7", ")", 32), "7"),
        (&deep("(", "7", ")", 33), "P9 Nesting 33"),
        (&deep("-", "7", "", 32), "7"),
        (&deep("-", "7", "", 33), "P9 Nesting 33"),
        (&deep("SUM(", "7", ")", 32), "7"),
        (&deep("SUM(", "7", ")", 33), "P9 Nesting 132"),
        (
            &format!("=IF(1;2;{})", &deep("(", "7", ")", 32)[1..]),
            "P9 Nesting 39",
        ),
        // Side by side does not nest, also after a caught error.
        (&format!("=0{}", "+SUM(1)".repeat(33)), "33"),
        (&format!("=0{}", "+(1)".repeat(33)), "33"),
        (&format!("=1{}", "*-1".repeat(33)), "-1"),
        (&format!("=0{}", "+IFERROR((1/0);1)".repeat(14)), "14"),
        (
            &format!("=IFERROR((1/0);{})", &deep("(", "7", ")", 31)[1..]),
            "7",
        ),
    ]);
}

#[test]
fn nested_iferror_reads_each_reference_once() {
    // IFERROR in IFERROR, 24 deep; a repeated first argument would need 2^24 reads.
    let formula = format!("={}A2/0{}", "IFERROR(".repeat(24), ";A2/0)".repeat(24));
    let reads = Counter::new(0);
    let mut calculation = Calculation::new(|at| {
        reads.set(reads.get() + 1);
        Cell::Input(if at == address("A1") { &formula } else { "" })
    })
    .unwrap();
    assert!(formula.len() > MAX_INPUT);
    assert!(calculation.value(address("A1")).is_err());
    assert_eq!(reads.get(), 2 + 25);
}

#[test]
fn skipped_parts_read_no_cell() {
    for formula in [
        "=IF(1;2;A2+SUM(A3:P256)+IFERROR(A4;A5)+IF(A6;A7;A8))",
        "=IFERROR(2;A2+SUM(A3:P256)+IFERROR(A4;A5)+IF(A6;A7;A8))",
    ] {
        let mut calculation = Calculation::new(|at| {
            assert_eq!(at, address("A1"));
            Cell::Input(formula)
        })
        .unwrap();
        assert_eq!(show(calculation.value(address("A1"))), "2");
    }
}

/// Every cell is asked first once, on a fresh `Calculation`, and then all cells.
fn check_in_every_order(cells: &[(&str, &str)], expected: &[&str]) {
    let grid = Grid::new(cells);
    for (first, _) in cells {
        let mut calculation = grid.calculation();
        calculation.value(address(first)).ok();
        for ((at, input), expected) in cells.iter().zip(expected) {
            let result = show(calculation.value(address(at)));
            assert_eq!(result, *expected, "{at} {input}, {first} first");
        }
    }
}

#[test]
fn every_cell_on_a_cycle_has_its_own_cycle_error_in_every_order() {
    check_in_every_order(&[("A1", "=A1")], &["A1 Cycle"]);
    check_in_every_order(
        &[
            ("A1", "=IFERROR(A1;0)"),
            ("B1", "=IFERROR(A1;7)"),
            ("C1", "=A1+1"),
        ],
        &["A1 Cycle", "7", "A1 Cycle"],
    );
    check_in_every_order(
        &[
            ("A1", "=IFERROR(B1;0)"),
            ("B1", "=A1+1"),
            ("C1", "=IFERROR(B1;7)"),
            ("D1", "=IF(C1=7;B1;0)"),
        ],
        &["A1 Cycle", "B1 Cycle", "7", "B1 Cycle"],
    );
    check_in_every_order(
        &[
            ("A1", "=B1"),
            ("B1", "=IFERROR(C1;0)"),
            ("C1", "=SUM(A1:A2)"),
            ("A2", "=IFERROR(C1;1)"),
        ],
        &["A1 Cycle", "B1 Cycle", "C1 Cycle", "A2 Cycle"],
    );
}

#[test]
fn cycles_that_share_a_cell_are_all_found_in_every_order() {
    for shared in [
        "=B1+C1",
        "=C1+B1",
        "=SUM(B1:C1)",
        "=IFERROR(B1;C1)",
        "=IFERROR(B1;0)+IFERROR(C1;0)",
    ] {
        for back in ["=A1", "=IFERROR(A1;0)"] {
            check_in_every_order(
                &[("A1", shared), ("B1", back), ("C1", back), ("D1", "=C1")],
                &["A1 Cycle", "B1 Cycle", "C1 Cycle", "C1 Cycle"],
            );
        }
    }
    // A cell between two cycles is on neither, and may catch the one it reads.
    check_in_every_order(
        &[
            ("A1", "=B1"),
            ("B1", "=IFERROR(A1;0)+C1"),
            ("C1", "=IFERROR(D1;3)"),
            ("D1", "=E1"),
            ("E1", "=D1"),
            ("F1", "=C1+IFERROR(D1;4)"),
        ],
        &["A1 Cycle", "B1 Cycle", "3", "D1 Cycle", "E1 Cycle", "7"],
    );
    // A formula with a spelling mistake reads no cell, so it is on no cycle.
    for mistake in ["=B1+foo", "=foo+B1"] {
        let error = format!("A1 UnknownName {}", mistake.find('f').unwrap());
        check_in_every_order(
            &[("A1", mistake), ("B1", "=A1"), ("C1", "=IFERROR(B1;0)")],
            &[&error, &error, "0"],
        );
    }
    // A branch that is not chosen makes no cycle.
    check_in_every_order(
        &[("A1", "=IF(B1=0;1;C1)"), ("B1", ""), ("C1", "=A1+1")],
        &["1", "empty", "2"],
    );
}

/// Each cell is the one before it plus 1; the first cell is `first`.
fn chain(first: &str) -> Grid {
    let mut grid = Grid::new(&[("A1", first)]);
    for index in 1..4096 {
        grid.set(Grid::at(index), &format!("={}+1", Grid::at(index - 1)));
    }
    grid
}

#[test]
fn a_chain_and_a_cycle_of_all_cells_use_no_call_depth_and_bounded_memory() {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let grid = chain("=1");
            let before = USED.get();
            PEAK.set(before);
            let mut calculation = grid.calculation();
            assert_eq!(show(calculation.value(address("P256"))), "4096");
            assert_eq!(USED.get() - before, 184 * 1024);
            assert!(PEAK.get() - before <= 248 * 1024);
            for index in 0..4096 {
                let result = show(calculation.value(Grid::at(index)));
                assert_eq!(result, (index + 1).to_string());
            }
            let grid = chain("=IFERROR(P256;0)");
            let mut calculation = grid.calculation();
            calculation.value(address("H99")).ok();
            for index in 0..4096 {
                let at = Grid::at(index);
                assert_eq!(show(calculation.value(at)), format!("{at} Cycle"));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_stored_result_has_32_bytes() {
    assert_eq!(size_of::<Result<Value, Error>>(), 32);
}

#[test]
fn a_running_balance_and_running_totals_fill_the_sheet() {
    let mut grid = Grid::new(&[("C1", "=A1-B1")]);
    for row in 1..=256 {
        grid.set(Address::new(0, row).unwrap(), "10,25");
        grid.set(Address::new(1, row).unwrap(), "0,25");
        if row > 1 {
            let balance = format!("=C{}+A{row}-B{row}", row - 1);
            grid.set(Address::new(2, row).unwrap(), &balance);
        }
    }
    assert_eq!(grid.ask("C256"), "2560");

    for running in [true, false] {
        let mut grid = Grid::new(&[]);
        let last = |row| if running { row } else { 256 };
        for row in 1..=256 {
            grid.set(Address::new(0, row).unwrap(), "1");
            for column in 1..16 {
                let total = format!("=SUM($A$1:A{})", last(row));
                grid.set(Address::new(column, row).unwrap(), &total);
            }
        }
        let mut calculation = grid.calculation();
        for index in 0..4096 {
            let sum = last(index / 16 + 1);
            let expected = if index % 16 == 0 { 1 } else { sum };
            let result = show(calculation.value(Grid::at(index)));
            assert_eq!(result, expected.to_string());
        }
    }
}

#[test]
fn a_sum_over_cells_without_a_result_reads_each_input_a_few_times() {
    for (every, limit) in [(1, 2 * 4080 + 4), (2, 5 * 2040 + 4)] {
        let mut grid = Grid::new(&[("A256", "=SUM(A1:P255)")]);
        for index in 0..4080 {
            let input = if index % every == 0 { "=1" } else { "1" };
            grid.set(Grid::at(index), input);
        }
        let reads = Counter::new(0);
        let mut calculation = Calculation::new(|at| {
            reads.set(reads.get() + 1);
            grid.get(at)
        })
        .unwrap();
        assert_eq!(show(calculation.value(address("A256"))), "4080");
        assert!(reads.get() <= limit, "{} reads", reads.get());
    }
}

#[test]
fn too_much_work_is_an_error_that_nothing_catches() {
    // Rows 1 to 250 are empty; each formula below reads them 20 times.
    let ranges = ["A1:P250"; 20].join(";");
    for link in ["0", "next"] {
        let mut grid = Grid::new(&[("A1", "5"), ("B1", "=2+2"), ("C1", "=IFERROR(P256;1)")]);
        for index in 4000..4095 {
            let next = match link {
                "0" => "0".to_string(),
                _ => Grid::at(index + 1).to_string(),
            };
            grid.set(
                Grid::at(index),
                &format!("=IFERROR(SUM({ranges})*0+{next};0)"),
            );
        }
        grid.0[4095] = "=IFERROR(A1+0;0)".into();
        // The formulas themselves must not be inside the ranges.
        for index in 0..3 {
            let moved = std::mem::take(&mut grid.0[index]);
            grid.0[4000 + index] = moved;
        }
        let reads = Counter::new(0);
        let mut calculation = Calculation::new(|at| {
            reads.set(reads.get() + 1);
            grid.get(at)
        })
        .unwrap();
        let mut stopped = 0;
        for index in 4003..4095 {
            let at = Grid::at(index);
            let result = show(calculation.value(at));
            if result == format!("{at} TooMuchWork") {
                stopped += 1;
            } else {
                assert_eq!((result.as_str(), stopped), ("0", 0), "{at}");
            }
        }
        assert!(stopped > 0);
        assert!(reads.get() <= MAX_READS + 4 * 96, "{} reads", reads.get());
        // Finished results, other cells and formulas without references remain.
        assert_eq!(show(calculation.value(Grid::at(4000))), "5");
        assert_eq!(show(calculation.value(Grid::at(4001))), "4");
        let late = show(calculation.value(Grid::at(4002)));
        assert_eq!(late, format!("{} TooMuchWork", Grid::at(4002)));
        assert_eq!(show(calculation.value(address("A1"))), "empty");
    }
}

#[test]
fn visiting_the_rest_of_a_range_counts_as_work_and_stops_at_the_limit() {
    // A11:A200 each wait for the cell below: 457,520 reads to calculate, 456,624
    // to visit what they wait for, and 189 that found the cell without a result.
    let mut waiting = Grid::new(&[]);
    for row in 11..=200 {
        let formula = format!("=SUM(A{}:P256)", row + 1);
        waiting.set(Address::new(0, row).unwrap(), &formula);
    }
    // Then 11,808 reads each: 11 formulas fit, and 50 without the visits.
    let heavy = format!("=SUM({})", ["A11:P256"; 3].join(";"));
    for index in 0..160 {
        waiting.set(Grid::at(index), &heavy);
    }
    let mut calculation = waiting.calculation();
    assert_eq!(show(calculation.value(address("A11"))), "0");
    let finished = (0..160).take_while(|index| calculation.value(Grid::at(*index)).is_ok());
    assert_eq!(finished.count(), 11);

    // The limit passes at the end of a chain of 87 formulas that still wait.
    let mut chain = Grid::new(&[("A98", "=SUM(A1:P10)")]);
    let heavy = format!("=SUM({})", ["A99:P256"; 25].join(";"));
    for index in 0..160 {
        chain.set(Grid::at(index), &heavy);
    }
    for row in 11..98 {
        let formula = format!("=SUM(A{}:P256)", row + 1);
        chain.set(Address::new(0, row).unwrap(), &formula);
    }
    let reads = Counter::new(0);
    let mut calculation = Calculation::new(|at| {
        reads.set(reads.get() + 1);
        chain.get(at)
    })
    .unwrap();
    assert_eq!(show(calculation.value(address("A11"))), "A11 TooMuchWork");
    assert!(reads.get() <= MAX_READS + 4096, "{} reads", reads.get());
}

#[test]
fn lack_of_memory_is_reported_uncaught_and_leaves_no_false_cycle() {
    let mut grid = Grid::new(&[("P256", "=IFERROR(SUM(A1:A40);0)")]);
    for row in 1..40 {
        let next = format!("=IFERROR(A{};0)+1", row + 1);
        grid.set(Address::new(0, row).unwrap(), &next);
    }
    let mut refused = 0;
    loop {
        ALLOWED.set(refused);
        let calculation = Calculation::new(|at| grid.get(at));
        let Ok(mut calculation) = calculation else {
            ALLOWED.set(usize::MAX);
            refused += 1;
            continue;
        };
        let result = calculation.value(address("P256"));
        ALLOWED.set(usize::MAX);
        assert_eq!(show(calculation.value(address("P256"))), "780");
        if result.is_ok() {
            break;
        }
        assert_eq!(result, Err(Error::OutOfMemory));
        refused += 1;
    }
    assert!(refused > 5);
}

#[test]
fn lack_of_memory_keeps_earlier_results_and_gives_the_work_back() {
    let mut grid = Grid::new(&[]);
    for index in 0..4095 {
        let input = if index % 16 == 0 {
            "1"
        } else {
            "=SUM($A$1:A256)"
        };
        grid.set(Grid::at(index), input);
    }
    grid.set(address("P256"), "=SUM(A1:P255)");
    let mut calculation = grid.calculation();
    for index in 0..1000 {
        assert!(calculation.value(Grid::at(index)).is_ok());
    }
    // The results no longer fit after 2,048 cells, halfway through this sum.
    ALLOWED.set(1);
    let refused = calculation.value(address("P256"));
    ALLOWED.set(usize::MAX);
    assert_eq!(refused, Err(Error::OutOfMemory));
    // One calculation has work for this sheet once, but not one and a half times.
    assert_eq!(show(calculation.value(address("P256"))), "979455");
    for index in 0..4095 {
        let expected = if index % 16 == 0 { "1" } else { "256" };
        assert_eq!(show(calculation.value(Grid::at(index))), expected);
    }
}

#[test]
fn failed_admissions_are_transactional_and_clearing_releases_capacity() {
    let mut sheet = Sheet::default();
    for row in 1..=MAX_CELLS {
        set(&mut sheet, &format!("A{row}"), "1");
    }
    assert_eq!(sheet.set(address("B1"), "2"), Err(Error::CellLimit));
    for bad in [
        "1".repeat(257),
        "é".repeat(129),
        "\0".into(),
        "\n".into(),
        "a\u{85}".into(),
    ] {
        assert_eq!(sheet.set(address("A1"), &bad), Err(Error::InputLimit));
        assert_eq!(sheet.input(address("A1")), Some("1"));
    }
    set(&mut sheet, "A1", "漢");
    assert_eq!(sheet.value(address("A1")), Ok(Value::Text("漢")));
    set(&mut sheet, "A1", "2");
    assert_eq!(raw(&sheet, "A1"), 2 * SCALE);
    set(&mut sheet, "A2", "");
    set(&mut sheet, "B1", "3");
    assert_eq!(raw(&sheet, "B1"), 3 * SCALE);
}

#[test]
fn repeated_dependency_dag_is_memoized_without_reinterpreting_results_as_formulas() {
    let mut sheet = Sheet::default();
    set(&mut sheet, "A1", "1");
    for row in 2..=30 {
        set(
            &mut sheet,
            &format!("A{row}"),
            &format!("=A{}+A{}", row - 1, row - 1),
        );
    }
    assert_eq!(raw(&sheet, "A30"), (1i128 << 29) * SCALE);
    set(&mut sheet, "A1", "2");
    assert_eq!(raw(&sheet, "A30"), (1i128 << 30) * SCALE);
    set(&mut sheet, "B1", &"0".repeat(256));
    assert_eq!(raw(&sheet, "B1"), 0);
    assert_eq!(sheet.input(address("B1")).unwrap().len(), 256);
    // A formula that would be too long with its values filled in.
    set(&mut sheet, "B1", "-99999999.123456789");
    set(&mut sheet, "C1", &format!("={}", ["B1"; 20].join("+")));
    assert_eq!(raw(&sheet, "C1"), -20 * 99_999_999_123_456_789);
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as usize % limit
    }
    fn pick<'t>(&mut self, from: &[&'t str]) -> &'t str {
        from[self.below(from.len())]
    }
    /// A well-formed expression.
    fn expression(&mut self, depth: usize) -> String {
        let cell = self.pick(&POOL);
        if depth == 0 {
            return self
                .pick(&[cell, cell, cell, "0", "1", "2,5", "\"\"", "\"é\""])
                .into();
        }
        let [a, b, c, d] = [0; 4].map(|_| self.expression(depth - 1));
        let compare = self.pick(&["=", "<>", "<", "<=", ">", ">="]);
        match self.below(8) {
            0 => format!("{a}+{b}"),
            1 => format!("({a}-{b})*{c}"),
            2 => format!("{a}/{b}"),
            3 => format!("SUM({cell}:C2;{a})"),
            4 => format!("MAX({a};{cell})"),
            5 => format!("IF({a}{compare}{b};{c};{d})"),
            6 => format!("IFERROR({a};{b})"),
            _ => a,
        }
    }
    fn input(&mut self) -> String {
        match self.below(8) {
            0 => (0..self.below(9))
                .filter_map(|_| char::from_u32(self.below(0x3000) as u32))
                .collect(),
            1 | 2 => {
                let length = self.below(9);
                let soup = (0..length).map(|_| self.pick(&TOKENS));
                format!("={}", soup.collect::<String>())
            }
            depth => format!("={}", self.expression(depth % 3)),
        }
    }
}
const POOL: [&str; 6] = ["A1", "B1", "C1", "A2", "B2", "C2"];
const TOKENS: [&str; 40] = [
    "A1",
    "b1",
    "$C$1",
    "A2",
    "B2",
    "C2",
    "Q1",
    "A0",
    ":",
    ";",
    ";",
    ",",
    ",",
    "(",
    "(",
    ")",
    ")",
    "+",
    "-",
    "*",
    "/",
    "=",
    "<",
    ">",
    "<>",
    "\"",
    "\"é;\"",
    "é",
    "漢",
    "$",
    ".",
    "1",
    "25",
    "0",
    " ",
    "SUM(",
    "MIN(",
    "IF(",
    "IFERROR(",
    "ALS.FOUT(",
];

#[test]
fn random_sheets_never_panic_and_give_one_answer_in_every_order() {
    let mut random = Random(0x5EED_2026);
    let (mut numbers, mut cycles, mut errors) = (0, 0, 0);
    for _ in 0..20_000 {
        let inputs = POOL.map(|at| (at, random.input()));
        let cells = inputs.each_ref().map(|(at, input)| (*at, input.as_str()));
        let get = |at: Address| {
            let found = cells.iter().find(|(name, _)| address(name) == at);
            Cell::Input(found.map_or("", |(_, input)| input))
        };
        let answers = |first: usize| {
            let mut calculation = Calculation::new(get).unwrap();
            let mut answers = [Ok(Value::Empty); 6];
            for _ in 0..2 {
                for step in 0..6 {
                    let index = (first + step * 5) % 6;
                    answers[index] = calculation.value(address(POOL[index]));
                }
            }
            answers
        };
        let expected = answers(0);
        for first in 0..6 {
            let mut alone = Calculation::new(get).unwrap();
            let answer = alone.value(address(POOL[first]));
            assert_eq!(answer, expected[first], "{first} {inputs:?}");
            assert_eq!(answers(first), expected, "{first} {inputs:?}");
        }
        for (index, answer) in expected.iter().enumerate() {
            match answer {
                Ok(Value::Number(_)) => numbers += 1,
                Err(Error::Cell {
                    address: at,
                    kind: CellError::Cycle,
                    ..
                }) if *at == address(POOL[index]) => cycles += 1,
                Err(_) => errors += 1,
                Ok(_) => {}
            }
        }
    }
    // The generator reaches what it is for.
    assert!(numbers > 10_000 && cycles > 10_000 && errors > 10_000);
}

#[test]
fn messages_name_the_cell_and_the_position() {
    let error = Error::Cell {
        address: address("B12"),
        kind: CellError::Arithmetic(Kind::DivideByZero),
        position: Some(4),
    };
    let expected = if cfg!(feature = "locale-nl") {
        ["Cel B12: ", " (positie 4)"]
    } else {
        ["Cell B12: ", " (position 4)"]
    };
    let message = error.to_string();
    assert!(message.starts_with(expected[0]) && message.ends_with(expected[1]));
    let error = Error::Cell {
        address: address("A1"),
        kind: CellError::Cycle,
        position: None,
    };
    assert!(!error.to_string().contains('('));
}

/// Each formula, and what it becomes; the same text if nothing changes.
fn check_moves(shift: Shift, cases: &[(&str, &str)]) {
    let mut out = String::new();
    for (formula, expected) in cases {
        let changed = move_references(formula, shift, &mut out).unwrap();
        assert_eq!(changed, formula != expected, "{formula} {shift:?}");
        let moved = if changed { out.as_str() } else { formula };
        assert_eq!(moved, *expected, "{formula} {shift:?}");
    }
}

#[test]
fn an_insert_moves_references_and_grows_ranges() {
    // A new row 4 and a new column C.
    check_moves(
        Shift::InsertRow(3),
        &[
            ("=A3+A4+B9", "=A3+A5+B10"),
            (
                " = $a$4 *2,50+ sum( b$99 ;A4 )",
                " = $a$5 *2,50+ sum( b$100 ;A5 )",
            ),
            // Growing, moving, and ending just before the new row.
            ("=SUM(A1:A9;A4:A5;A1:A3)", "=SUM(A1:A10;A5:A6;A1:A3)"),
            // Corners in any order, and spaces.
            ("=SUM(B9 : $A2)", "=SUM(B10 : $A2)"),
            ("=SUM(A2:A4)", "=SUM(A2:A5)"),
            // The last row leaves the sheet. It is empty, so a range just ends there.
            (
                "=A255+A256+SUM(A9:B256;B256:A256)",
                "=A256+#REF!+SUM(A10:B256;#REF!)",
            ),
        ],
    );
    check_moves(
        Shift::InsertColumn(2),
        &[
            ("=B4+C4+$c$4+o1", "=B4+D4+$d$4+p1"),
            ("=SUM(A1:C1;C9:D9;A1:B1)", "=SUM(A1:D1;D9:E9;A1:B1)"),
            (
                "=P1+SUM(d1:$A2)+SUM(A1:P1)",
                "=#REF!+SUM(e1:$A2)+SUM(A1:P1)",
            ),
        ],
    );
}

#[test]
fn a_delete_moves_references_shrinks_ranges_and_marks_what_is_gone() {
    // Row 4 and column C go.
    check_moves(
        Shift::DeleteRow(3),
        &[
            ("=A3+A4+$B$5+b10", "=A3+#REF!+$B$4+b9"),
            // The middle, the first and the last row of a range, and all of it.
            (
                "=SUM(A1:A9;A4:A9;A1:A4;A4 : B$4)",
                "=SUM(A1:A8;A4:A8;A1:A3;#REF!)",
            ),
            ("=SUM(B9:A4;B4:A1;A1:A3)", "=SUM(B8:A4;B3:A1;A1:A3)"),
            ("=SUM(A2:A256)", "=SUM(A2:A255)"),
        ],
    );
    check_moves(
        Shift::DeleteColumn(2),
        &[
            ("=B1+C1+d1+$P$1", "=B1+#REF!+c1+$O$1"),
            (
                "=SUM(A1:C1;C1:E1;E1:C1;C1:C9)",
                "=SUM(A1:B1;C1:D1;D1:C1;#REF!)",
            ),
        ],
    );
}

#[test]
fn the_exponent_of_a_number_is_no_reference() {
    for (shift, moved) in [
        (Shift::InsertRow(4), "E6"),
        (Shift::DeleteRow(3), "E4"),
        (Shift::DeleteRow(4), "#REF!"),
        (Shift::InsertColumn(4), "F5"),
        (Shift::DeleteColumn(3), "D5"),
        (Shift::DeleteColumn(4), "#REF!"),
    ] {
        let numbers = "=1E5+1.5E5+1,5e5+1.E5+12E5+.5E5";
        check_moves(shift, &[(numbers, numbers)]);
        // Here it is a cell: on its own, after a separator, or after a mistake.
        for formula in ["=2*E5", "=SUM(1;E5)", "=SUM(1,E5)", "=1E5+E5", "=2 E5"] {
            let at = formula.rfind("E5").unwrap();
            let expected = format!("{}{moved}{}", &formula[..at], &formula[at + 2..]);
            check_moves(shift, &[(formula, &expected)]);
        }
    }
    check_moves(Shift::InsertRow(0), &[("=2A1", "=2A2"), ("=2E$5", "=2E$6")]);
}

#[test]
fn only_references_change_also_in_a_formula_with_a_mistake() {
    check_moves(
        Shift::InsertRow(0),
        &[
            // Text, names, numbers and references outside the sheet.
            (
                "=IF(A1=\"B2 \";\"é\";\"A1\")",
                "=IF(A2=\"B2 \";\"é\";\"A1\")",
            ),
            ("=MAX1(1)+Q1+AA1+A0+A01+A257+B2.5+B2_+A:A+1:1+é1", ""),
            ("=B2x+1,5+x", ""),
            ("=1+", ""),
            ("=#REF!", ""),
            // Mistakes: the references still belong to the same cells.
            ("=A1+", "=A2+"),
            ("=2A1 B2) é C3", "=2A2 B3) é C4"),
            ("=A1:B2", "=A2:B3"),
            ("=SUM(A1:Q9;A1:)", "=SUM(A2:Q9;A2:)"),
            // After a quote that is not closed, everything is text.
            ("=A1+\"A1+B2", "=A2+\"A1+B2"),
            ("=A1+'A1+B2", "=A2+'A2+B3"),
            // Other sheets, from another program.
            ("=H1!A1+Sheet2!$A$1:B2+A1", "=H1!A1+Sheet2!$A$1:B2+A2"),
            ("='H1 2026'!B2*B2", "='H1 2026'!B2*B3"),
        ]
        .map(|(formula, moved)| (formula, if moved.is_empty() { formula } else { moved })),
    );
}

#[test]
fn a_reference_to_a_cell_that_is_gone_is_an_error_that_nothing_hides() {
    check(&[
        ("=#REF!", "P9 Gone 1"),
        ("=1+SUM(#REF!)", "P9 Gone 7"),
        ("=SUM(1;#REF!)", "P9 Gone 7"),
        ("=IFERROR(#REF!;2)", "P9 Gone 9"),
        ("=IF(1;2;#REF!)", "P9 Gone 8"),
        ("=\"#REF!\"", "\"#REF!\""),
        ("=#REF", "P9 Syntax 1"),
    ]);
}

#[test]
fn a_moved_formula_keeps_the_limit_of_a_cell_and_needs_memory_once() {
    let mut out = String::new();
    let long = |length: usize| format!("={}A9", " ".repeat(length - 3));
    let row = Shift::InsertRow(0);
    assert_eq!(move_references(&long(255), row, &mut out), Ok(true));
    assert_eq!(out.len(), 256);
    assert_eq!(
        move_references(&long(256), row, &mut out),
        Err(Error::InputLimit)
    );
    // Not a byte more, so nothing to refuse.
    assert_eq!(
        move_references(&long(256), Shift::DeleteRow(0), &mut out),
        Ok(true)
    );
    // The most growth: each `A1` becomes `#REF!`.
    let mut out = String::new();
    let dense = format!("={}", "A1+".repeat(40));
    ALLOWED.set(0);
    let refused = move_references(&dense, Shift::DeleteRow(0), &mut out);
    ALLOWED.set(1);
    let first = move_references(&dense, Shift::DeleteRow(0), &mut out);
    let again = move_references(&dense, Shift::DeleteRow(0), &mut out);
    ALLOWED.set(usize::MAX);
    assert_eq!(refused, Err(Error::OutOfMemory));
    assert_eq!((first, again), (Ok(true), Ok(true)));
    assert_eq!(out, format!("={}", "#REF!+".repeat(40)));
}

#[test]
fn a_typed_gap_offers_only_a_consistent_same_row_pattern() {
    use nieuw_os_spreadsheet::formula_gap;
    let at = address("C10");
    let values = ["= $A8 * b8", "=$A9*b9", "-1.25", "=$A11*b11", ""];
    let mut out = String::new();
    let detect = |rows: [&str; 5], out: &mut String| {
        let read = |cell: Address| {
            assert_eq!(cell.column(), at.column());
            Cell::Input(rows[cell.row() - 8])
        };
        formula_gap(at, read, out)
    };
    assert_eq!(detect(values, &mut out), Ok(true));
    assert_eq!(out, "=$A10*b10");
    let mut calculation = Calculation::new(|cell| match cell.column() {
        0 => Cell::Input("7"),
        1 => Cell::Input("3"),
        _ => Cell::Input(&out),
    })
    .unwrap();
    assert_eq!(
        calculation.value(at),
        Ok(Value::Number(
            nieuw_os_spreadsheet::typed_number("21").unwrap().unwrap()
        ))
    );
    drop(calculation);
    // A changed source, type or neighbor invalidates the displayed proposal.
    for (index, replacement) in [
        (2, ""),
        (2, "'42"),
        (2, "=42"),
        (2, "abc"),
        (2, "1.2.3"),
        (0, ""),
        (1, ""),
        (3, ""),
        (4, "=$A12+b12"),
        (3, "=b11*$A11"),
        (1, "=$A9*b8"),
        (1, "=$A$9*b9"),
        (1, "=$A9*C9"),
        (1, "=Other!A9*b9"),
        (1, "=SUM(A9:B9)"),
        (1, "=A9*b9+1"),
    ] {
        let mut rows = values;
        rows[index] = replacement;
        out.push_str("stale");
        assert_eq!(detect(rows, &mut out), Ok(false), "{rows:?}");
        assert!(out.is_empty());
    }
    assert_eq!(formula_gap(at, |_| Cell::Text("123"), &mut out), Ok(false));
    let long = format!("={}A8*b8", " ".repeat(MAX_INPUT));
    let mut rows = values;
    rows[0] = &long;
    assert_eq!(detect(rows, &mut out), Ok(false));
}

#[test]
fn gap_detection_respects_sheet_edges_and_reuses_space() {
    use nieuw_os_spreadsheet::formula_gap;
    let mut out = String::new();
    let read = |at: Address| {
        Cell::Input(match at.row() {
            253 => "=$A253+$B253",
            254 => "=$A254+$B254",
            255 => "0",
            256 => "=$A256+$B256",
            _ => "",
        })
    };
    let at = address("P255");
    ALLOWED.set(0);
    let refused = formula_gap(at, read, &mut out);
    ALLOWED.set(1);
    let first = formula_gap(at, read, &mut out);
    ALLOWED.set(0);
    let again = formula_gap(at, read, &mut out);
    ALLOWED.set(usize::MAX);
    assert_eq!(refused, Err(Error::OutOfMemory));
    assert_eq!((first, again), (Ok(true), Ok(true)));
    assert_eq!(out, "=$A255+$B255");
    for edge in ["P1", "P256"] {
        assert_eq!(
            formula_gap(address(edge), |_| Cell::Input("2"), &mut out),
            Ok(false)
        );
        assert!(out.is_empty());
    }
}
