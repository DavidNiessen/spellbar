//! Scalar numbers: exact integers while they fit, `f64` otherwise.

use crate::Error;

/// A dimensionless number. Integer arithmetic stays exact until it would overflow `i128`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Num {
    Int(i128),
    Float(f64),
}

/// Largest integer that `f64` represents exactly.
const F64_EXACT: f64 = 9_007_199_254_740_992.0;

impl Num {
    pub(crate) fn to_f64(self) -> f64 {
        match self {
            Self::Int(i) => i as f64,
            Self::Float(f) => f,
        }
    }

    /// A float, checked for being finite.
    pub(crate) fn float(f: f64) -> Result<Self, Error> {
        if f.is_finite() {
            Ok(Self::Float(f))
        } else {
            Err(Error::Domain)
        }
    }

    /// The value as an exact integer, if it is one (floats only when exactly representable).
    pub(crate) fn as_int(self) -> Option<i128> {
        match self {
            Self::Int(i) => Some(i),
            Self::Float(f) if f.fract() == 0.0 && f.abs() <= F64_EXACT => Some(f as i128),
            Self::Float(_) => None,
        }
    }

    pub(crate) fn is_zero(self) -> bool {
        match self {
            Self::Int(i) => i == 0,
            Self::Float(f) => f == 0.0,
        }
    }

    pub(crate) fn neg(self) -> Self {
        match self {
            Self::Int(i) => i.checked_neg().map_or(Self::Float(-(i as f64)), Self::Int),
            Self::Float(f) => Self::Float(-f),
        }
    }

    fn int_op(
        self,
        rhs: Self,
        int: fn(i128, i128) -> Option<i128>,
        float: fn(f64, f64) -> f64,
    ) -> Result<Self, Error> {
        if let (Self::Int(a), Self::Int(b)) = (self, rhs)
            && let Some(r) = int(a, b)
        {
            return Ok(Self::Int(r));
        }
        Self::float(float(self.to_f64(), rhs.to_f64()))
    }

    pub(crate) fn add(self, rhs: Self) -> Result<Self, Error> {
        self.int_op(rhs, i128::checked_add, |a, b| a + b)
    }

    pub(crate) fn sub(self, rhs: Self) -> Result<Self, Error> {
        self.int_op(rhs, i128::checked_sub, |a, b| a - b)
    }

    pub(crate) fn mul(self, rhs: Self) -> Result<Self, Error> {
        self.int_op(rhs, i128::checked_mul, |a, b| a * b)
    }

    pub(crate) fn div(self, rhs: Self) -> Result<Self, Error> {
        if rhs.is_zero() {
            return Err(Error::Domain);
        }
        self.int_op(
            rhs,
            |a, b| (a.checked_rem(b)? == 0).then(|| a.checked_div(b)).flatten(),
            |a, b| a / b,
        )
    }

    /// Modulo with the sign of the divisor, as in mathematics (`-7 mod 3 = 2`).
    pub(crate) fn rem(self, rhs: Self) -> Result<Self, Error> {
        if rhs.is_zero() {
            return Err(Error::Domain);
        }
        self.int_op(
            rhs,
            |a, b| {
                let r = a.checked_rem(b)?;
                Some(if r != 0 && (r < 0) != (b < 0) {
                    r + b
                } else {
                    r
                })
            },
            |a, b| a - b * (a / b).floor(),
        )
    }

    pub(crate) fn pow(self, rhs: Self) -> Result<Self, Error> {
        if let (Self::Int(base), Self::Int(exp)) = (self, rhs)
            && let Ok(exp) = u32::try_from(exp)
            && let Some(r) = base.checked_pow(exp)
        {
            return Ok(Self::Int(r));
        }
        let (base, exp) = (self.to_f64(), rhs.to_f64());
        if base == 0.0 && exp < 0.0 {
            return Err(Error::Domain);
        }
        Self::float(base.powf(exp))
    }

    pub(crate) fn factorial(self) -> Result<Self, Error> {
        let n = self.as_int().ok_or(Error::Domain)?;
        if !(0..=170).contains(&n) {
            return Err(Error::Domain);
        }
        let mut acc = Self::Int(1);
        for k in 2..=n {
            acc = acc.mul(Self::Int(k))?;
        }
        Ok(acc)
    }
}

/// Greatest common divisor of two integers.
pub(crate) fn gcd(a: i128, b: i128) -> Option<i128> {
    let (mut a, mut b) = (a.checked_abs()?, b.checked_abs()?);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::Num::{Float, Int};
    use super::*;

    #[test]
    fn integer_arithmetic_is_exact() {
        assert_eq!(Int(2).pow(Int(64)), Ok(Int(18_446_744_073_709_551_616)));
        assert_eq!(Int(10).div(Int(4)), Ok(Float(2.5)));
        assert_eq!(Int(12).div(Int(4)), Ok(Int(3)));
        assert_eq!(Int(-7).rem(Int(3)), Ok(Int(2)));
        assert_eq!(Int(7).rem(Int(-3)), Ok(Int(-2)));
        assert_eq!(Int(20).factorial(), Ok(Int(2_432_902_008_176_640_000)));
        assert!(matches!(Int(40).factorial(), Ok(Float(_))));
        assert_eq!(Int(171).factorial(), Err(Error::Domain));
        assert_eq!(Int(1).div(Int(0)), Err(Error::Domain));
        assert_eq!(Int(i128::MIN).neg(), Float(-(i128::MIN as f64)));
        assert!(matches!(Int(i128::MAX).add(Int(1)), Ok(Float(_))));
        assert_eq!(Int(2).pow(Int(-1)), Ok(Float(0.5)));
        assert_eq!(Int(0).pow(Int(-1)), Err(Error::Domain));
        assert_eq!(Float(-7.5).rem(Float(2.0)), Ok(Float(0.5)));
    }

    #[test]
    fn gcd_works() {
        assert_eq!(gcd(12, 18), Some(6));
        assert_eq!(gcd(-12, 18), Some(6));
        assert_eq!(gcd(0, 5), Some(5));
        assert_eq!(gcd(i128::MIN, 1), None);
    }
}
