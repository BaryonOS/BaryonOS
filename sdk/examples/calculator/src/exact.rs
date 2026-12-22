//! Exact value of an expression that nine decimals must round. `decimal` alone
//! decides which input is valid, and reports every error.
use crate::decimal::{self, Error, Value, SCALE};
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
    Ok(exact.unwrap_or(Answer {
        value: decimal.value,
        rounded: decimal.rounded,
        fraction: None,
    }))
}

/// `None` when an integer does not fit, the exact divisor is zero or the exact
/// value is out of range. The answer of `decimal` then stands.
fn exact(accepted: &str) -> Option<Answer> {
    let mut bytes = accepted
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\t'))
        .peekable();
    let Ratio(n, d) = sum(&mut bytes)?;
    let scaled = n.checked_mul(SCALE)?;
    let (mut raw, rest) = (scaled / d, scaled % d);
    let twice = rest.checked_abs()?.checked_mul(2)?;
    // Half to even, as in `decimal`.
    if twice > d || twice == d && raw % 2 != 0 {
        raw = raw.checked_add(scaled.signum())?;
    }
    Some(Answer {
        value: Value::from_raw(raw)?,
        rounded: rest != 0,
        fraction: Value::from_raw(scaled)
            .zip(d.checked_mul(SCALE).and_then(Value::from_raw))
            .filter(|_| rest != 0),
    })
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
