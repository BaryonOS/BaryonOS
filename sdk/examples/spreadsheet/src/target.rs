//! Non-mutating goal seeking for two independent typed inputs in one row.
use super::{
    decimal::{Evaluation, Value, SCALE},
    row_pattern, typed_number, Address, Calculation, Cell, Error, MAX_INPUT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Whole,
    Cents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub cell: Address,
    pub from: Value,
    pub to: Value,
    /// Recalculated after rounding the input. May differ from the goal.
    pub gives: Evaluation,
}

impl Proposal {
    fn distance(self) -> u128 {
        self.from.raw().abs_diff(self.to.raw())
    }

    fn base(self) -> u128 {
        match self.from.raw() {
            0 => SCALE as u128,
            n => n.unsigned_abs(),
        }
    }
}

// Solve for one operand as a ratio in raw units. Round once, to the
// requested step, with ties towards the larger non-negative value.
fn inverse(op: char, right: bool, want: i128, other: i128, step: Step) -> Option<Value> {
    let (n, d) = match (op, right) {
        ('+', _) => (want.checked_sub(other)?, 1),
        ('-', false) => (want.checked_add(other)?, 1),
        ('-', true) => (other.checked_sub(want)?, 1),
        ('*', _) => (want.checked_mul(SCALE)?, other),
        ('/', false) => (want.checked_mul(other)?, SCALE),
        ('/', true) => (other.checked_mul(SCALE)?, want),
        _ => return None,
    };
    if d == 0 {
        return None;
    }
    let unit = match step {
        Step::Whole => SCALE,
        Step::Cents => SCALE / 100,
    };
    let divisor = d.checked_abs()?.checked_mul(unit)?;
    let magnitude = n.checked_abs()?;
    // The limit applies to the proposed input. A tie at half a step below
    // zero rounds to zero, which still has to improve the actual result.
    let count = if (n < 0) == (d < 0) {
        magnitude.checked_add(divisor / 2)? / divisor
    } else if magnitude <= divisor / 2 {
        0
    } else {
        return None;
    };
    Value::from_raw(count.checked_mul(unit)?)
}

fn evaluate<'a>(
    at: Address,
    input: impl Fn(Address) -> Cell<'a>,
) -> Result<Option<Evaluation>, Error> {
    match Calculation::new(input)?.value(at) {
        Ok(super::Value::Number(n)) => Ok(Some(n)),
        Ok(_) | Err(Error::Cell { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

type Input<'a> = (Address, &'a str, Value);
struct Row<'a> {
    formula: &'a str,
    op: char,
    left: Input<'a>,
    right: Input<'a>,
}

fn row<'a>(at: Address, input: impl Fn(Address) -> Cell<'a>) -> Option<Row<'a>> {
    let read = |cell| match input(cell) {
        Cell::Input(text) if text.len() <= MAX_INPUT => Some(text),
        _ => None,
    };
    let formula = read(at)?;
    let (a, op, b) = row_pattern(formula, at)?;
    let source = |column: &str| {
        let name = column.strip_prefix('$').unwrap_or(column);
        let index = name
            .as_bytes()
            .first()?
            .to_ascii_uppercase()
            .checked_sub(b'A')?;
        let cell = Address::new(usize::from(index), at.row())?;
        let text = read(cell)?;
        let number = typed_number(text)?.ok()?;
        Some((cell, text, number.value))
    };
    let (left, right) = (source(a)?, source(b)?);
    if left.0 == right.0 {
        return None;
    }

    Some(Row {
        formula,
        op,
        left,
        right,
    })
}

impl<'a> Row<'a> {
    fn input(&self, at: Address, cell: Address) -> Cell<'a> {
        if cell == at {
            Cell::Input(self.formula)
        } else if cell == self.left.0 {
            Cell::Input(self.left.1)
        } else if cell == self.right.0 {
            Cell::Input(self.right.1)
        } else {
            Cell::Text("")
        }
    }
}

/// Check the selected formula as well as both typed inputs. A formula
/// without a current numeric result cannot be improved. Cache this per
/// selection and edit when drawing the same menu in multiple batches.
pub fn supported<'a>(at: Address, input: impl Fn(Address) -> Cell<'a>) -> bool {
    row(at, input).is_some_and(|r| matches!(evaluate(at, |cell| r.input(at, cell)), Ok(Some(_))))
}

/// Return at most one improvement per input column, smallest relative
/// change first. Zero has a reference magnitude of one. Unsupported rows
/// and unreachable goals without improvements yield no proposals.
/// Recheck against the current sheet before applying an explicit choice.
pub fn solve<'a>(
    at: Address,
    want: Value,
    input: impl Fn(Address) -> Cell<'a>,
    step: impl Fn(Address) -> Step,
) -> Result<[Option<Proposal>; 2], Error> {
    let mut out = [None; 2];
    let Some(r) = row(at, input) else {
        return Ok(out);
    };
    let Row {
        left, right, op, ..
    } = r;
    let snapshot = |cell| r.input(at, cell);
    let Some(before) = evaluate(at, snapshot)? else {
        return Ok(out);
    };
    let goal = want.raw();
    for (is_right, (cell, _, from), other) in [(false, left, right.2), (true, right, left.2)] {
        let Some(to) = inverse(op, is_right, goal, other.raw(), step(cell)) else {
            continue;
        };
        if to == from {
            continue;
        }
        let formatted = to.format();
        let Some(gives) = evaluate(at, |c| {
            if c == cell {
                Cell::Input(formatted.as_str())
            } else {
                snapshot(c)
            }
        })?
        else {
            continue;
        };
        if goal.abs_diff(gives.value.raw()) < goal.abs_diff(before.value.raw()) {
            out[usize::from(out[0].is_some())] = Some(Proposal {
                cell,
                from,
                to,
                gives,
            });
        }
    }
    if let [Some(a), Some(b)] = out {
        // Each product is at most 2 * MAX_RAW² (< u128::MAX).
        if b.distance() * a.base() < a.distance() * b.base() {
            out.swap(0, 1)
        }
    }
    Ok(out)
}
