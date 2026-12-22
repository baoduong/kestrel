use crate::units;

#[derive(Clone, Debug)]
pub struct Answer {
    pub value: f64,
    pub display: String,
    pub plain: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecimalSeparator {
    Dot,
    Comma,
}

/// Follows the input's decimal separator. Call `DecimalSeparator::evaluate`
/// with the active locale when even an integer-only query must render locally.
#[must_use]
pub fn evaluate(input: &str) -> Option<Answer> {
    if input.contains(',') {
        DecimalSeparator::Comma.evaluate(input)
    } else {
        DecimalSeparator::Dot.evaluate(input)
    }
}

impl DecimalSeparator {
    #[must_use]
    pub fn evaluate(self, input: &str) -> Option<Answer> {
        let normalized;
        let input = match self {
            Self::Comma if input.contains('.') => return None,
            Self::Comma if input.contains(',') => {
                normalized = input.replace(',', ".");
                &normalized
            }
            _ => input,
        }
        .trim();
        let unsigned = input.strip_prefix(['+', '-']).unwrap_or(input).trim_start();
        let mut rest = unsigned;
        let conversion = if let Some(magnitude) = number(&mut rest) {
            if rest.is_empty() && input == unsigned {
                return None;
            }
            let signed = if input.starts_with('-') {
                -magnitude
            } else {
                magnitude
            };
            units::convert(signed, rest)
        } else {
            None
        };
        let (value, target) = if let Some((value, target)) = conversion {
            (value, Some(target))
        } else {
            let mut rest = input;
            let value = expression(&mut rest, 0, 64)?;
            if !rest.is_empty() {
                return None;
            }
            (value, None)
        };

        let mut plain = if value.is_infinite() {
            if value.is_sign_negative() {
                "-Infinity"
            } else {
                "Infinity"
            }
            .to_owned()
        } else if value.is_finite() && value != 0.0 && !(1e-6..1e12).contains(&value.abs()) {
            format!("{value:e}")
        } else {
            readable(value)
        };
        if self == Self::Comma {
            plain = plain.replace('.', ",");
        }
        let display = target.map_or_else(|| plain.clone(), |unit| format!("{plain} {unit}"));
        Some(Answer {
            value,
            display,
            plain,
        })
    }
}

/// Renders a finite value without the representation noise `to_string` shows.
///
/// A binary float cannot hold most decimals exactly, so `0.1 + 0.2` prints as
/// `0.30000000000000004` and a kilometre conversion as `7.456454306848007`.
/// Those trailing digits are an artefact, not measured precision, and a result
/// row is the wrong place to display them. Twelve significant digits is past
/// anything a person reads off a launcher and short of where the artefact
/// starts.
fn readable(value: f64) -> String {
    let mut text = format!("{value:.*}", precision(value));
    if text.contains('.') {
        let keep = text.trim_end_matches('0').trim_end_matches('.').len();
        text.truncate(keep);
    }
    if text == "-0" { "0".to_owned() } else { text }
}

/// Decimal places that leave twelve significant digits.
///
/// Walks the magnitude instead of taking `log10`, which would need a float to
/// integer cast for a value the caller has already constrained to 1e-6..1e12.
fn precision(value: f64) -> usize {
    const AT_UNITY: usize = 11;
    const MAX: usize = 17;

    let mut magnitude = value.abs();
    let mut places = AT_UNITY;

    while magnitude >= 10.0 && places > 0 {
        magnitude /= 10.0;
        places -= 1;
    }
    while magnitude > 0.0 && magnitude < 1.0 && places < MAX {
        magnitude *= 10.0;
        places += 1;
    }
    places
}

fn number(rest: &mut &str) -> Option<f64> {
    let start = *rest;
    let digits = |c: char| c.is_ascii_digit();
    let mut tail = start.trim_start_matches(digits);
    if let Some(fraction) = tail.strip_prefix('.') {
        tail = fraction.trim_start_matches(digits);
        if tail.len() == fraction.len() {
            return None;
        }
    } else if tail.len() == start.len() {
        return None;
    }
    if let Some(exponent) = tail.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        tail = exponent.trim_start_matches(digits);
        if tail.len() == exponent.len() {
            return None;
        }
    }
    let value: f64 = start[..start.len() - tail.len()].parse().ok()?;
    *rest = tail.trim_start();
    value.is_finite().then_some(value)
}

// The depth budget bounds parentheses, unary signs and right-associative powers
// on pasted input. Flat left-associative chains stay in the loop.
fn expression(rest: &mut &str, minimum: u8, depth: u8) -> Option<f64> {
    let next_depth = depth.checked_sub(1)?;
    let mut left = if let Some(unsigned) = rest.strip_prefix(['+', '-']) {
        let negative = rest.starts_with('-');
        *rest = unsigned.trim_start();
        let value = expression(rest, 3, next_depth)?;
        if negative { -value } else { value }
    } else {
        let value = if let Some(inner) = rest.strip_prefix('(') {
            *rest = inner.trim_start();
            let value = expression(rest, 0, next_depth)?;
            *rest = rest.strip_prefix(')')?.trim_start();
            value
        } else {
            number(rest)?
        };
        if let Some(tail) = rest.strip_prefix('%') {
            *rest = tail.trim_start();
            value / 100.0
        } else {
            value
        }
    };
    while let Some(&op) = rest.as_bytes().first() {
        let (precedence, right_minimum) = match op {
            b'+' | b'-' => (1, 2),
            b'*' | b'/' => (2, 3),
            b'^' => (3, 3),
            _ => break,
        };
        if precedence < minimum {
            break;
        }
        *rest = rest[1..].trim_start();
        let right = expression(rest, right_minimum, next_depth)?;
        left = match op {
            b'+' => left + right,
            b'-' => left - right,
            b'*' => left * right,
            b'/' if right != 0.0 => left / right,
            b'^' => left.powf(right),
            _ => return None,
        };
    }
    Some(left)
}
