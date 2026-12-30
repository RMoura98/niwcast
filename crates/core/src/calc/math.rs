//! Ported from Tinycast: CalculatorEngine/Expressions/CalcMath.swift.

use super::token::Op;

const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

pub fn function(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "sqrt" => f64::sqrt,
        "log" => f64::log10,
        "ln" => f64::ln,
        "sin" => f64::sin,
        "cos" => f64::cos,
        "tan" => f64::tan,
        "abs" => f64::abs,
        "floor" => f64::floor,
        "ceil" => f64::ceil,
        "round" => f64::round,
        "cot" => |x| 1.0 / x.tan(),
        "sec" => |x| 1.0 / x.cos(),
        "csc" => |x| 1.0 / x.sin(),
        "asin" | "arcsin" => f64::asin,
        "acos" | "arccos" => f64::acos,
        "atan" | "arctan" => f64::atan,
        "sinh" => f64::sinh,
        "cosh" => f64::cosh,
        "tanh" => f64::tanh,
        "asinh" => f64::asinh,
        "acosh" => f64::acosh,
        "atanh" => f64::atanh,
        "cbrt" => f64::cbrt,
        "exp" => f64::exp,
        "log2" => f64::log2,
        "sign" => |x| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 },
        "trunc" => f64::trunc,
        _ => return None,
    })
}

pub fn constant(name: &str) -> Option<f64> {
    use std::f64::consts::{E, PI, TAU};
    Some(match name {
        "pi" | "π" => PI,
        "e" => E,
        "tau" | "τ" => TAU,
        "phi" => (1.0 + 5f64.sqrt()) / 2.0,
        "half" => 0.5,
        _ => return None,
    })
}

pub fn takes_many(name: &str) -> bool {
    keeps_unit(name) || matches!(name, "log" | "gcd" | "lcm" | "atan2" | "pow" | "root" | "fmod" | "count")
}

/// Functions whose answer is in the unit of what went in.
pub fn keeps_unit(name: &str) -> bool {
    matches!(
        name,
        "hypot" | "round" | "min" | "max" | "sum" | "avg" | "mean" | "average" | "median" | "stddev" | "stdev"
    )
}

pub fn is_function(name: &str) -> bool {
    function(name).is_some() || takes_many(name)
}

/// 170! is the last value a double can hold.
pub fn factorial(value: f64) -> Option<f64> {
    if !(0.0..=170.0).contains(&value) || value.fract() != 0.0 {
        return None;
    }
    Some((2..=value as u32).map(f64::from).product())
}

pub fn evaluate(name: &str, values: &[f64]) -> Option<f64> {
    let first = *values.first()?;
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let count = values.len() as f64;
    let mean = || values.iter().map(|v| v / count).sum::<f64>();
    let result = match name {
        "min" => values.iter().copied().fold(first, f64::min),
        "max" => values.iter().copied().fold(first, f64::max),
        "sum" => values.iter().sum(),
        "avg" | "mean" | "average" => mean(),
        "median" => {
            let mut sorted = values.to_vec();
            sorted.sort_by(f64::total_cmp);
            let middle = sorted.len() / 2;
            if sorted.len() % 2 == 1 { sorted[middle] } else { (sorted[middle - 1] + sorted[middle]) / 2.0 }
        }
        "count" => count,
        // The sample deviation, as spreadsheets' STDEV.
        "stddev" | "stdev" if values.len() >= 2 => {
            let mean = mean();
            (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (count - 1.0)).sqrt()
        }
        "stddev" | "stdev" => return None,
        "hypot" => values.iter().copied().fold(0.0, f64::hypot),
        "gcd" | "lcm" => {
            let mut total: i64 = if name == "gcd" { 0 } else { 1 };
            for value in values {
                let value = exact_integer(*value)?.abs();
                let (mut a, mut b) = (total, value);
                while b != 0 {
                    (a, b) = (b, a % b);
                }
                total = match (name, a) {
                    ("gcd", _) => a,
                    (_, 0) => 0,
                    _ => (total / a).checked_mul(value)?,
                };
            }
            (total as f64 <= MAX_EXACT - 1.0).then_some(total as f64)?
        }
        _ => match (values, function(name)) {
            ([only], Some(function)) => function(*only),
            ([_, second], _) => two(name, first, *second)?,
            _ => return None,
        },
    };
    result.is_finite().then_some(result)
}

fn two(name: &str, first: f64, second: f64) -> Option<f64> {
    Some(match name {
        "round" => {
            if second.fract() != 0.0 || second.abs() > 308.0 {
                return None;
            }
            let factor = 10f64.powf(second);
            let scaled = first * factor;
            if scaled.is_finite() { scaled.round() / factor } else { first }
        }
        "log" if first > 0.0 && second > 0.0 && second != 1.0 => first.ln() / second.ln(),
        "atan2" => first.atan2(second),
        "pow" => first.powf(second),
        "root" if second == 0.0 => return None,
        "root" if first < 0.0 && second % 2.0 != 0.0 && second.fract() == 0.0 => -(-first).powf(1.0 / second),
        "root" => first.powf(1.0 / second),
        "fmod" => first % second,
        _ => return None,
    })
}

fn exact_integer(value: f64) -> Option<i64> {
    (value.abs() < MAX_EXACT && value.fract() == 0.0).then_some(value as i64)
}

pub fn bitwise(op: Op, left: f64, right: f64) -> Option<f64> {
    let (left, right) = (exact_integer(left)?, exact_integer(right)?);
    let shift = u32::try_from(right).ok().filter(|s| *s < 64);
    let result = match op {
        Op::BitAnd => left & right,
        Op::BitOr => left | right,
        Op::BitXor => left ^ right,
        Op::BitNot => !left,
        Op::ShiftLeft => {
            let shifted = left << shift?;
            if shifted >> shift? != left {
                return None;
            }
            shifted
        }
        Op::ShiftRight => left >> shift?,
        _ => return None,
    };
    exact_integer(result as f64).map(|r| r as f64)
}
