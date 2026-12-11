//! Number formatting: significant digits, digit grouping, scientific notation.

use crate::num::Num;

/// Significant digits for plain math answers.
pub(crate) const MATH_DIGITS: usize = 12;
/// Significant digits for unit conversions in `display`.
pub(crate) const UNIT_DIGITS: usize = 6;

/// Integers with more digits than this are shown in scientific notation.
const MAX_INT_DIGITS: usize = 21;
/// Floats at or above `10^MAX_FIXED_EXP` use scientific notation.
const MAX_FIXED_EXP: i32 = 15;
/// Floats below `10^MIN_FIXED_EXP` use scientific notation.
const MIN_FIXED_EXP: i32 = -6;

/// Separators used when writing numbers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NumberFormat {
    pub(crate) decimal: char,
    pub(crate) group: Option<char>,
}

impl NumberFormat {
    /// The same format without grouping, for raw values.
    pub(crate) fn plain(self) -> Self {
        Self {
            group: None,
            ..self
        }
    }

    /// Formats a number with at most `digits` significant digits (integers stay exact).
    pub(crate) fn num(self, n: Num, digits: usize) -> String {
        match n {
            Num::Int(i) => {
                let s = i.unsigned_abs().to_string();
                if s.len() > MAX_INT_DIGITS {
                    return self.float(i as f64, digits);
                }
                let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
                if i < 0 {
                    out.push('-');
                }
                self.push_grouped(&mut out, &s);
                out
            }
            Num::Float(f) => self.float(f, digits),
        }
    }

    /// Formats a float with at most `digits` significant digits, trimming trailing zeros.
    pub(crate) fn float(self, value: f64, digits: usize) -> String {
        self.float_with(value, digits, false)
    }

    /// Formats in scientific notation: `1.2345e5`.
    pub(crate) fn scientific(self, value: f64, digits: usize) -> String {
        self.float_with(value, digits, true)
    }

    fn float_with(self, value: f64, digits: usize, force_sci: bool) -> String {
        if !value.is_finite() {
            return if value.is_nan() {
                "NaN".into()
            } else if value > 0.0 {
                "∞".into()
            } else {
                "-∞".into()
            };
        }
        if value == 0.0 {
            return "0".into();
        }
        let digits = digits.clamp(1, 17);
        // `{:e}` rounds correctly; take its digits and exponent apart.
        let sci = format!("{:.*e}", digits - 1, value.abs());
        let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        let mut sig: String = mantissa.chars().filter(char::is_ascii_digit).collect();
        while sig.len() > 1 && sig.ends_with('0') {
            sig.pop();
        }
        let mut out = String::with_capacity(24);
        if value < 0.0 {
            out.push('-');
        }
        if force_sci || !(MIN_FIXED_EXP..MAX_FIXED_EXP).contains(&exp) {
            let (first, rest) = sig.split_at(1);
            out.push_str(first);
            if !rest.is_empty() {
                out.push(self.decimal);
                out.push_str(rest);
            }
            out.push('e');
            out.push_str(&exp.to_string());
            return out;
        }
        if exp < 0 {
            out.push('0');
            out.push(self.decimal);
            for _ in 0..(-exp - 1) {
                out.push('0');
            }
            out.push_str(&sig);
            return out;
        }
        let int_len = usize::try_from(exp).unwrap_or(0) + 1;
        if sig.len() <= int_len {
            let mut int = sig.clone();
            int.extend(std::iter::repeat_n('0', int_len - sig.len()));
            self.push_grouped(&mut out, &int);
        } else {
            let (int, frac) = sig.split_at(int_len);
            self.push_grouped(&mut out, int);
            out.push(self.decimal);
            out.push_str(frac);
        }
        out
    }

    /// Formats with exactly `decimals` digits after the separator (for money).
    pub(crate) fn fixed(self, value: f64, decimals: usize) -> String {
        if !value.is_finite() || value.abs() >= 1e15 {
            return self.float(value, MATH_DIGITS);
        }
        // Round half away from zero (`format!` rounds half to even).
        let scale = 10f64.powi(i32::try_from(decimals).unwrap_or(0));
        let s = format!("{:.*}", decimals, (value.abs() * scale).round() / scale);
        let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
        let mut out = String::with_capacity(s.len() + 6);
        if value < 0.0 && s.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            out.push('-');
        }
        self.push_grouped(&mut out, int);
        if !frac.is_empty() {
            out.push(self.decimal);
            out.push_str(frac);
        }
        out
    }

    fn push_grouped(self, out: &mut String, digits: &str) {
        let Some(sep) = self.group else {
            out.push_str(digits);
            return;
        };
        let len = digits.len();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (len - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
    }
}

/// Writes an integer in base 2, 8 or 16 with its prefix. Binary digits are grouped in fours
/// when `group` is set.
pub(crate) fn radix(value: i128, base: u32, group: bool) -> String {
    let (prefix, digits) = match base {
        2 => ("0b", format!("{:b}", value.unsigned_abs())),
        8 => ("0o", format!("{:o}", value.unsigned_abs())),
        _ => ("0x", format!("{:X}", value.unsigned_abs())),
    };
    let mut out = String::with_capacity(digits.len() + digits.len() / 4 + 3);
    if value < 0 {
        out.push('-');
    }
    out.push_str(prefix);
    if group && base == 2 && digits.len() > 4 {
        let len = digits.len();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (len - i).is_multiple_of(4) {
                out.push(' ');
            }
            out.push(c);
        }
    } else {
        out.push_str(&digits);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: NumberFormat = NumberFormat {
        decimal: '.',
        group: Some(','),
    };
    const DE: NumberFormat = NumberFormat {
        decimal: ',',
        group: Some('.'),
    };

    #[test]
    fn floats() {
        let cases: &[(f64, &str)] = &[
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.333333333333"),
            (2.0 / 3.0, "0.666666666667"),
            (1234.5, "1,234.5"),
            (1_234_567.891, "1,234,567.891"),
            (-0.5, "-0.5"),
            (100.0, "100"),
            (1e14, "100,000,000,000,000"),
            (1e15, "1e15"),
            (1.5e20, "1.5e20"),
            (0.000_001, "0.000001"),
            (0.000_000_1, "1e-7"),
            (-2.5e-9, "-2.5e-9"),
            (std::f64::consts::PI, "3.14159265359"),
            (0.0, "0"),
            (-0.0, "0"),
            (999_999_999_999.9, "1,000,000,000,000"),
        ];
        for (value, want) in cases {
            assert_eq!(EN.float(*value, MATH_DIGITS), *want, "{value}");
        }
        assert_eq!(EN.float(f64::INFINITY, 12), "∞");
        assert_eq!(EN.float(f64::NAN, 12), "NaN");
    }

    #[test]
    fn unit_digits() {
        assert_eq!(EN.float(3.106_855_961_19, UNIT_DIGITS), "3.10686");
        assert_eq!(EN.float(1_610.612_736, UNIT_DIGITS), "1,610.61");
    }

    #[test]
    fn integers() {
        assert_eq!(EN.num(Num::Int(1_234_567), 12), "1,234,567");
        assert_eq!(EN.num(Num::Int(-1000), 12), "-1,000");
        assert_eq!(EN.num(Num::Int(999), 12), "999");
        assert_eq!(EN.plain().num(Num::Int(1_234_567), 12), "1234567");
        assert_eq!(
            EN.num(Num::Int(i128::MAX), 12),
            "1.70141183460e38".replace("0e", "e")
        );
        assert_eq!(DE.num(Num::Int(1_234_567), 12), "1.234.567");
    }

    #[test]
    fn decimal_comma() {
        assert_eq!(DE.float(1234.5, 12), "1.234,5");
        assert_eq!(DE.plain().float(1234.5, 12), "1234,5");
        assert_eq!(DE.float(1.5e20, 12), "1,5e20");
    }

    #[test]
    fn fixed_decimals() {
        assert_eq!(EN.fixed(1234.5, 2), "1,234.50");
        assert_eq!(EN.fixed(-0.001, 2), "0.00");
        assert_eq!(EN.fixed(-3.256, 2), "-3.26");
        assert_eq!(EN.fixed(1234.5, 0), "1,235");
        assert_eq!(DE.fixed(1234.5, 2), "1.234,50");
    }

    #[test]
    fn radixes() {
        assert_eq!(radix(255, 16, true), "0xFF");
        assert_eq!(radix(-255, 16, true), "-0xFF");
        assert_eq!(radix(255, 2, true), "0b1111 1111");
        assert_eq!(radix(255, 2, false), "0b11111111");
        assert_eq!(radix(5, 2, true), "0b101");
        assert_eq!(radix(8, 8, true), "0o10");
    }
}
