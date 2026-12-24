//! Exact value of an expression that nine decimals must round. `decimal` decides
//! which input is valid. The only error added here is an exact value out of range.
use crate::decimal::{self, Error, Kind, Value, MAX_RAW, SCALE};
use core::iter::Peekable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub value: Value,
    pub rounded: bool,
    /// Numerator and denominator in lowest terms, only beside a rounded value
    /// and only while both keep to the ten digits of the calculator itself.
    pub fraction: Option<(Value, Value)>,
}

pub fn evaluate(input: &str) -> Result<Answer, Error> {
    let decimal = decimal::evaluate(input)?;
    let exact = if decimal.rounded { exact(input) } else { None };
    exact.unwrap_or(Ok(Answer {
        value: decimal.value,
        rounded: decimal.rounded,
        fraction: None,
    }))
}

/// `value` added to, or taken from, what the memory holds: 1/3 three times is 1.
pub fn add(memory: Option<Answer>, value: Answer, minus: bool) -> Result<Answer, Error> {
    let mut text = [0; 128];
    let mut length = 0;
    let mut put = |part: &str| {
        text[length..length + part.len()].copy_from_slice(part.as_bytes());
        length += part.len();
    };
    let mut inexact = false;
    for (operator, answer) in [("", memory), (if minus { "-" } else { "+" }, Some(value))] {
        put(operator);
        put("(");
        if let Some((n, d)) = answer.and_then(|answer| answer.fraction) {
            put(n.format().as_str());
            put("/");
            put(d.format().as_str());
        } else {
            put(answer
                .map_or(Value::default(), |a| a.value)
                .format()
                .as_str());
            inexact |= answer.is_some_and(|answer| answer.rounded);
        }
        put(")");
    }
    let mut sum = evaluate(core::str::from_utf8(&text[..length]).unwrap_or(""))?;
    if inexact {
        (sum.rounded, sum.fraction) = (true, None);
    }
    Ok(sum)
}

/// `None` when an integer does not fit or the exact divisor is zero. The answer
/// of `decimal` then stands.
fn exact(accepted: &str) -> Option<Result<Answer, Error>> {
    let mut bytes = accepted
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t'))
        .peekable();
    let Ratio(n, d) = sum(&mut bytes)?;
    let range = Err(Error {
        kind: Kind::Range,
        position: accepted.len(),
    });
    if !(-MAX_RAW / SCALE..=MAX_RAW / SCALE).contains(&(n / d)) {
        return Some(range);
    }
    let scaled = n.checked_mul(SCALE)?;
    let (mut raw, rest) = (scaled / d, scaled % d);
    let twice = rest.checked_abs()?.checked_mul(2)?;
    // Half to even, as in `decimal`.
    if twice > d || twice == d && raw % 2 != 0 {
        raw = raw.checked_add(scaled.signum())?;
    }
    let Some(value) = Value::from_raw(raw) else {
        return Some(range);
    };
    Some(Ok(Answer {
        value,
        rounded: rest != 0,
        fraction: Value::from_raw(scaled)
            .zip(d.checked_mul(SCALE).and_then(Value::from_raw))
            .filter(|_| rest != 0),
    }))
}

/// Numerator and positive denominator in lowest terms.
struct Ratio(i128, i128);
impl Ratio {
    fn new(n: i128, d: i128) -> Option<Self> {
        if d == 0 {
            return None;
        }
        let (mut gcd, mut rest) = (n, d);
        while rest != 0 {
            (gcd, rest) = (rest, gcd.checked_rem(rest)?);
        }
        // With the sign of the denominator, the gcd makes that one positive.
        if (gcd < 0) != (d < 0) {
            gcd = gcd.checked_neg()?;
        }
        Some(Self(n.checked_div(gcd)?, d.checked_div(gcd)?))
    }
}

fn sum(bytes: &mut Peekable<impl Iterator<Item = u8>>) -> Option<Ratio> {
    let mut left = product(bytes)?;
    while let Some(op) = bytes.next_if(|b| matches!(b, b'+' | b'-')) {
        let right = product(bytes)?;
        let (a, b) = (left.0.checked_mul(right.1)?, right.0.checked_mul(left.1)?);
        let n = if op == b'+' {
            a.checked_add(b)
        } else {
            a.checked_sub(b)
        };
        left = Ratio::new(n?, left.1.checked_mul(right.1)?)?;
    }
    Some(left)
}

fn product(bytes: &mut Peekable<impl Iterator<Item = u8>>) -> Option<Ratio> {
    let mut left = unary(bytes)?;
    while let Some(op) = bytes.next_if(|b| matches!(b, b'*' | b'/')) {
        let Ratio(mut n, mut d) = unary(bytes)?;
        if op == b'/' {
            (n, d) = (d, n);
        }
        left = Ratio::new(left.0.checked_mul(n)?, left.1.checked_mul(d)?)?;
    }
    Some(left)
}

fn unary(bytes: &mut Peekable<impl Iterator<Item = u8>>) -> Option<Ratio> {
    match bytes.next_if(|b| matches!(b, b'+' | b'-' | b'(')) {
        Some(b'(') => {
            let inner = sum(bytes)?;
            bytes.next(); // The bracket that `decimal` has already matched.
            return Some(inner);
        }
        Some(sign) => {
            let Ratio(n, d) = unary(bytes)?;
            return Some(Ratio(if sign == b'-' { n.checked_neg()? } else { n }, d));
        }
        None => {}
    }
    let (mut n, mut d, mut point) = (0i128, 1i128, false);
    while let Some(b) = bytes.next_if(|b| matches!(b, b'0'..=b'9' | b'.' | b',')) {
        if !b.is_ascii_digit() {
            point = true;
            continue;
        }
        n = n.checked_mul(10)?.checked_add(i128::from(b - b'0'))?;
        if point {
            d = d.checked_mul(10)?;
        }
    }
    Ratio::new(n, d)
}
