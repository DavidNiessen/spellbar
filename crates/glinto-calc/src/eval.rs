//! Evaluation of parsed expressions into values.

use std::cell::OnceCell;
use std::f64::consts::{E, PI, TAU};

use jiff::civil::{Date, Time, Weekday};
use jiff::{SignedDuration, Span, ZonedDateTime};

use crate::datetime::{self, DateDir};
use crate::num::{self, Num};
use crate::parser::{BinOp, Expr, Rel};
use crate::rates::{self, CurrencyCode};
use crate::units::{self, ANGLE, Dim, Hint, Interp, TIME};
use crate::{AngleUnit, Error, Settings};

/// A computed value.
#[derive(Debug, Clone)]
pub(crate) enum Value {
    Num(Num),
    /// A percentage, stored as written (`20%` is `20.0`).
    Pct(f64),
    Qty(Qty),
    Money(f64, CurrencyCode),
    Date(Date),
    Time(Time),
    Instant(ZonedDateTime),
}

/// A physical quantity, stored in SI base units.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Qty {
    pub(crate) si: f64,
    pub(crate) dim: Dim,
    /// Units to display the quantity in.
    pub(crate) hint: Hint,
}

/// How a value was written, which decides what juxtaposition means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lit {
    /// A number literal, possibly scaled (`10k`).
    Number,
    /// A bare unit or currency word with no number (`km`, `usd`).
    Unit,
    /// A number with a unit (`5 km`), or a sum of such (`3 ft 4 in`).
    Quantity,
    /// A scale word (`k`, `million`).
    Scale,
    /// Anything else: constants, results of operations, dates.
    Other,
}

#[derive(Debug, Clone)]
pub(crate) struct Term {
    pub(crate) val: Value,
    pub(crate) lit: Lit,
}

impl Term {
    fn new(val: Value, lit: Lit) -> Self {
        Self { val, lit }
    }

    fn other(val: Value) -> Self {
        Self::new(val, Lit::Other)
    }
}

/// Evaluation state for one input.
pub(crate) struct Ctx<'s> {
    pub(crate) settings: &'s Settings,
    pub(crate) interp: Interp,
    /// Read ambiguous words such as `pounds` as currencies.
    pub(crate) currency_words: bool,
    /// Which way floating dates (`march 1`, `christmas`, `monday`) resolve.
    pub(crate) dir: DateDir,
    /// Count of operations that make the input a calculation rather than a bare value.
    pub(crate) ops: u32,
    /// Whether a percentage took part.
    pub(crate) percent: bool,
    /// Evaluating a conversion target, where `k` is kelvin rather than thousand.
    pub(crate) in_target: bool,
    now: OnceCell<ZonedDateTime>,
}

pub(crate) type R<T> = Result<T, Error>;

const SCALES: &[(&str, i128)] = &[
    ("k", 1_000),
    ("thousand", 1_000),
    ("thousands", 1_000),
    ("million", 1_000_000),
    ("millions", 1_000_000),
    ("mio", 1_000_000),
    ("mn", 1_000_000),
    ("billion", 1_000_000_000),
    ("billions", 1_000_000_000),
    ("bn", 1_000_000_000),
    ("trillion", 1_000_000_000_000),
    ("trillions", 1_000_000_000_000),
    ("dozen", 12),
    ("dozens", 12),
    ("hundred", 100),
    ("hundreds", 100),
];

/// Whether a multi-word phrase names a unit, currency, date or place, for the parser.
pub(crate) fn is_name(phrase: &str) -> bool {
    units::lookup(phrase, Interp::default()).is_some()
        || rates::lookup(phrase, None, false).is_some()
        || datetime::named_day(phrase).is_some()
}

impl<'s> Ctx<'s> {
    pub(crate) fn new(settings: &'s Settings, interp: Interp, currency_words: bool) -> Self {
        Self {
            settings,
            interp,
            currency_words,
            dir: DateDir::Future,
            ops: 0,
            percent: false,
            in_target: false,
            now: OnceCell::new(),
        }
    }

    pub(crate) fn now(&self) -> &ZonedDateTime {
        self.now.get_or_init(|| self.settings.clock.now())
    }

    pub(crate) fn today(&self) -> Date {
        self.now().date()
    }

    fn rem(&self) -> f64 {
        self.settings.css_root_font_size
    }

    pub(crate) fn eval(&mut self, expr: &Expr<'_>) -> R<Term> {
        match expr {
            Expr::Num(n, _) => Ok(Term::new(Value::Num(*n), Lit::Number)),
            Expr::Ident(name) => self.ident(name),
            Expr::Cur(code) => Ok(Term::new(Value::Money(1.0, *code), Lit::Unit)),
            Expr::Date(d) => Ok(Term::other(Value::Date(*d))),
            Expr::Time(t) => Ok(Term::other(Value::Time(*t))),
            Expr::MonthDay(m, d, y) => {
                let date = match y {
                    Some(y) => Date::new(*y, *m, *d).map_err(|_| Error::Domain)?,
                    None => self.floating(|year| Date::new(year, *m, *d).ok())?,
                };
                Ok(Term::other(Value::Date(date)))
            }
            Expr::Weekday(rel, name) => {
                let day = crate::parser::weekday(name).ok_or(Error::Unknown)?;
                let dir = match rel {
                    Rel::Next => DateDir::Future,
                    Rel::Last => DateDir::Past,
                };
                self.ops += 1;
                Ok(Term::other(Value::Date(self.weekday(day, dir)?)))
            }
            Expr::Group(inner) => Ok(Term::other(self.eval(inner)?.val)),
            Expr::Neg(inner) => {
                let t = self.eval(inner)?;
                let lit = if t.lit == Lit::Number {
                    Lit::Number
                } else {
                    Lit::Other
                };
                Ok(Term::new(self.neg(&t.val)?, lit))
            }
            Expr::Percent(inner) => {
                let t = self.eval(inner)?;
                match t.val {
                    Value::Num(n) => Ok(Term::new(Value::Pct(n.to_f64()), t.lit)),
                    _ => Err(Error::Dimension),
                }
            }
            Expr::Fact(inner) => {
                let t = self.eval(inner)?;
                self.ops += 1;
                match t.val {
                    Value::Num(n) => Ok(Term::other(Value::Num(n.factorial()?))),
                    _ => Err(Error::Dimension),
                }
            }
            Expr::Bin(op, a, b) => {
                let a = self.eval(a)?;
                let b = self.eval(b)?;
                self.binary(*op, a, b)
            }
            Expr::Juxt(a, b) => {
                let a = self.eval(a)?;
                let b = self.eval(b)?;
                self.juxt(a, b)
            }
            Expr::Call(name, args) => {
                let args = args.iter().map(|a| self.eval(a)).collect::<R<Vec<_>>>()?;
                self.ops += 1;
                Ok(Term::other(self.call(name, args)?))
            }
        }
    }

    fn ident(&mut self, name: &str) -> R<Term> {
        // In a target, `k` can only be kelvin: `0 c in k`.
        let name = if self.in_target && name == "k" {
            "K"
        } else {
            name
        };
        let lower = name.to_lowercase();
        let constant = match lower.as_str() {
            "pi" | "π" => Some(PI),
            "e" if name == "e" => Some(E),
            "tau" | "τ" => Some(TAU),
            "phi" | "φ" => Some(1.618_033_988_749_895),
            _ => None,
        };
        if let Some(c) = constant {
            return Ok(Term::other(Value::Num(Num::Float(c))));
        }
        if !self.in_target
            && name != "K"
            && let Some((_, scale)) = SCALES.iter().find(|(w, _)| *w == lower)
        {
            return Ok(Term::new(Value::Num(Num::Int(*scale)), Lit::Scale));
        }
        let rates = self.settings.rates.as_ref();
        if self.currency_words
            && let Some(code) = rates::lookup(name, rates, true)
        {
            return Ok(Term::new(Value::Money(1.0, code), Lit::Unit));
        }
        if let Some((unit, power)) = units::lookup(name, self.interp) {
            let hint = Hint::single(unit, power);
            let qty = Qty {
                si: hint.unit_to_si(1.0, self.rem()),
                dim: unit.def().dim.pow(power).ok_or(Error::Domain)?,
                hint,
            };
            return Ok(Term::new(Value::Qty(qty), Lit::Unit));
        }
        if let Some(code) = rates::lookup(name, rates, false) {
            return Ok(Term::new(Value::Money(1.0, code), Lit::Unit));
        }
        self.date_word(&lower).map(Term::other)
    }

    fn date_word(&mut self, word: &str) -> R<Value> {
        let today = self.today();
        let day = |d: R<Date>| d.map(Value::Date);
        match word {
            "now" => Ok(Value::Instant(self.now().clone())),
            "today" => Ok(Value::Date(today)),
            "tomorrow" => day(today.tomorrow().map_err(|_| Error::Domain)),
            "yesterday" => day(today.yesterday().map_err(|_| Error::Domain)),
            "noon" | "midday" => Ok(Value::Time(Time::constant(12, 0, 0, 0))),
            "midnight" => Ok(Value::Time(Time::midnight())),
            _ => {
                if let Some(wd) = crate::parser::weekday(word) {
                    return day(self.weekday(wd, self.dir));
                }
                if let Some(named) = datetime::named_day(word) {
                    return day(self.floating(|year| named.on(year)));
                }
                Err(Error::Unknown)
            }
        }
    }

    /// A date without a year: the next occurrence (or the last, looking into the past).
    fn floating(&self, on: impl Fn(i16) -> Option<Date>) -> R<Date> {
        let today = self.today();
        let this = on(today.year()).ok_or(Error::Domain)?;
        let other_year = match self.dir {
            DateDir::Future if this < today => today.year().checked_add(1),
            DateDir::Past if this > today => today.year().checked_sub(1),
            _ => return Ok(this),
        };
        other_year.and_then(on).ok_or(Error::Domain)
    }

    fn weekday(&self, wd: Weekday, dir: DateDir) -> R<Date> {
        let today = self.today();
        let r = match dir {
            DateDir::Future => today.nth_weekday(1, wd),
            DateDir::Past => today.nth_weekday(-1, wd),
        };
        r.map_err(|_| Error::Domain)
    }

    fn neg(&self, v: &Value) -> R<Value> {
        Ok(match v {
            Value::Num(n) => Value::Num(n.neg()),
            Value::Pct(p) => Value::Pct(-p),
            Value::Money(a, c) => Value::Money(-a, *c),
            Value::Qty(q) => Value::Qty(self.scale_qty(*q, -1.0)),
            Value::Date(_) | Value::Time(_) | Value::Instant(_) => return Err(Error::Dimension),
        })
    }

    /// Multiplies a quantity by a plain factor (in its own unit for temperatures).
    fn scale_qty(&self, q: Qty, factor: f64) -> Qty {
        let si = match q.hint.affine() {
            Some(_) => q
                .hint
                .unit_to_si(q.hint.si_to_unit(q.si, self.rem()) * factor, self.rem()),
            None => q.si * factor,
        };
        Qty { si, ..q }
    }

    fn juxt(&mut self, a: Term, b: Term) -> R<Term> {
        use Lit::{Number, Other, Quantity, Scale, Unit};
        match (a.lit, b.lit) {
            // `USD 100`: a currency code may come first.
            (Unit, Number) if matches!(a.val, Value::Money(..)) => {
                Ok(Term::new(self.mul(a.val, b.val)?, Quantity))
            }
            (Number, Number | Quantity)
            | (Unit, Number | Quantity | Scale | Other)
            | (Quantity, Number) => Err(Error::Syntax),
            // `3 ft 4 in`, `2h 30m`: sum of quantities of one dimension.
            (Quantity, Quantity) => match (&a.val, &b.val) {
                (Value::Qty(x), Value::Qty(y)) if x.dim == y.dim => {
                    self.ops += 1;
                    let si = x.si + y.si;
                    Ok(Term::new(Value::Qty(Qty { si, ..*y }), Quantity))
                }
                (Value::Money(_, c1), Value::Money(_, c2)) if c1 == c2 => {
                    self.ops += 1;
                    self.add(a.val, b.val, false)
                        .map(|v| Term::new(v, Quantity))
                }
                _ => Err(Error::Dimension),
            },
            (Number, Scale) => Ok(Term::new(self.mul(a.val, b.val)?, Number)),
            (Number | Quantity, Unit) => Ok(Term::new(self.mul(a.val, b.val)?, Quantity)),
            (Unit, Unit) => Ok(Term::new(self.mul(a.val, b.val)?, Unit)),
            (_, Scale | Unit) => Ok(Term::other(self.mul(a.val, b.val)?)),
            (Number | Other | Quantity | Scale, Other) | (Other | Scale, _) => {
                // Dates next to times: `2027-03-01 15:00`, `tomorrow 3pm`.
                if let Some(v) = self.combine_date_time(&a.val, &b.val) {
                    return Ok(Term::other(v?));
                }
                self.ops += 1;
                Ok(Term::other(self.mul(a.val, b.val)?))
            }
        }
    }

    fn combine_date_time(&self, a: &Value, b: &Value) -> Option<R<Value>> {
        let (date, time) = match (a, b) {
            (Value::Date(d), Value::Time(t)) | (Value::Time(t), Value::Date(d)) => (*d, *t),
            _ => return None,
        };
        let tz = self.now().time_zone().clone();
        Some(
            date.to_datetime(time)
                .to_zoned_datetime(tz)
                .map(Value::Instant)
                .map_err(|_| Error::Domain),
        )
    }

    fn binary(&mut self, op: BinOp, a: Term, b: Term) -> R<Term> {
        let counts =
            !matches!(a.lit, Lit::Unit | Lit::Scale) && !matches!(b.lit, Lit::Unit | Lit::Scale);
        if counts {
            self.ops += 1;
        }
        let both_units = a.lit == Lit::Unit && b.lit == Lit::Unit;
        let val = match op {
            BinOp::Add => self.add(a.val, b.val, false)?,
            BinOp::Sub => self.add(a.val, b.val, true)?,
            BinOp::Mul => self.mul(a.val, b.val)?,
            BinOp::Div => self.div(a.val, b.val)?,
            BinOp::Mod => modulo(&a.val, &b.val)?,
            BinOp::Pow => pow(&a.val, &b.val)?,
            BinOp::Of | BinOp::Off => {
                let fraction = match a.val {
                    Value::Pct(p) => {
                        self.percent = true;
                        p / 100.0
                    }
                    Value::Num(n) => n.to_f64(),
                    _ => return Err(Error::Dimension),
                };
                let factor = if op == BinOp::Off {
                    1.0 - fraction
                } else {
                    fraction
                };
                self.mul(Value::Num(Num::float(factor)?), b.val)?
            }
        };
        let lit = match (a.lit, b.lit, op) {
            // `km/h`, `m^2` stay bare units so they can be targets or attach to numbers.
            _ if both_units => Lit::Unit,
            (Lit::Unit, Lit::Number, BinOp::Pow) => Lit::Unit,
            // `60 km/h`
            (Lit::Quantity, Lit::Unit, BinOp::Div | BinOp::Mul) => Lit::Quantity,
            _ => Lit::Other,
        };
        Ok(Term::new(val, lit))
    }

    pub(crate) fn add(&mut self, lhs: Value, rhs: Value, sub: bool) -> R<Value> {
        let sign = if sub { -1.0 } else { 1.0 };
        Ok(match (lhs, rhs) {
            (Value::Num(x), Value::Num(y)) => Value::Num(if sub { x.sub(y)? } else { x.add(y)? }),
            (Value::Pct(x), Value::Pct(y)) => Value::Pct(x + sign * y),
            (x, Value::Pct(p)) => {
                self.percent = true;
                self.mul(x, Value::Num(Num::float(1.0 + sign * p / 100.0)?))?
            }
            (Value::Qty(x), Value::Qty(y)) => {
                if x.dim != y.dim {
                    return Err(Error::Dimension);
                }
                let rem = self.rem();
                let si = match x.hint.affine() {
                    // Temperatures add in the unit of the left side.
                    Some(_) => x.hint.unit_to_si(
                        x.hint.si_to_unit(x.si, rem) + sign * x.hint.si_to_unit(y.si, rem),
                        rem,
                    ),
                    None => x.si + sign * y.si,
                };
                let hint = if x.hint.is_empty() { y.hint } else { x.hint };
                Value::Qty(Qty {
                    si: finite(si)?,
                    hint,
                    ..x
                })
            }
            (Value::Money(x, c1), Value::Money(y, c2)) => {
                let y = self.convert_money(y, c2, c1)?;
                Value::Money(finite(x + sign * y)?, c1)
            }
            (Value::Date(d), Value::Qty(q)) if q.dim == TIME => self.shift_date(d, q, sign)?,
            (Value::Qty(q), Value::Date(d)) if q.dim == TIME && !sub => {
                self.shift_date(d, q, 1.0)?
            }
            (Value::Instant(t), Value::Qty(q)) if q.dim == TIME => {
                Value::Instant(self.shift_instant(&t, q, sign)?)
            }
            (Value::Qty(q), Value::Instant(t)) if q.dim == TIME && !sub => {
                Value::Instant(self.shift_instant(&t, q, 1.0)?)
            }
            (Value::Time(t), Value::Qty(q)) if q.dim == TIME => {
                let d =
                    SignedDuration::try_from_secs_f64(sign * q.si).map_err(|_| Error::Domain)?;
                Value::Time(t.wrapping_add(d))
            }
            (Value::Date(x), Value::Date(y)) if sub => {
                let count = y.until(x).map_err(|_| Error::Domain)?.get_days();
                days(f64::from(count))
            }
            (Value::Time(x), Value::Time(y)) if sub => {
                let d = y.duration_until(x);
                seconds(d.as_secs_f64())
            }
            (
                x @ (Value::Instant(_) | Value::Date(_)),
                y @ (Value::Instant(_) | Value::Date(_)),
            ) if sub => {
                let (x, y) = (self.instant(x)?, self.instant(y)?);
                seconds(y.duration_until(&x).as_secs_f64())
            }
            _ => return Err(Error::Dimension),
        })
    }

    /// A date or instant as an instant (dates at midnight in the local zone).
    pub(crate) fn instant(&self, v: Value) -> R<ZonedDateTime> {
        match v {
            Value::Instant(t) => Ok(t),
            Value::Date(d) => d
                .to_zoned_datetime(self.now().time_zone().clone())
                .map_err(|_| Error::Domain),
            Value::Time(t) => self
                .today()
                .to_datetime(t)
                .to_zoned_datetime(self.now().time_zone().clone())
                .map_err(|_| Error::Domain),
            _ => Err(Error::Dimension),
        }
    }

    /// Adds a duration to a date. Whole months and years move by the calendar, whole days stay
    /// a date, anything else becomes an instant.
    fn shift_date(&self, d: Date, q: Qty, sign: f64) -> R<Value> {
        if let Some(months) = self.calendar_months(q) {
            let months = if sign < 0.0 { -months } else { months };
            let span = Span::new().try_months(months).map_err(|_| Error::Domain)?;
            return d
                .checked_add(span)
                .map(Value::Date)
                .map_err(|_| Error::Domain);
        }
        let days = sign * q.si / 86_400.0;
        if days.fract() == 0.0 && days.abs() < 1e7 {
            let span = Span::new()
                .try_days(days as i64)
                .map_err(|_| Error::Domain)?;
            return d
                .checked_add(span)
                .map(Value::Date)
                .map_err(|_| Error::Domain);
        }
        let t = self.instant(Value::Date(d))?;
        self.shift_instant(&t, q, sign).map(Value::Instant)
    }

    fn shift_instant(&self, t: &ZonedDateTime, q: Qty, sign: f64) -> R<ZonedDateTime> {
        if let Some(months) = self.calendar_months(q) {
            let months = if sign < 0.0 { -months } else { months };
            let span = Span::new().try_months(months).map_err(|_| Error::Domain)?;
            return t.checked_add(span).map_err(|_| Error::Domain);
        }
        let d = SignedDuration::try_from_secs_f64(sign * q.si).map_err(|_| Error::Domain)?;
        t.checked_add(d).map_err(|_| Error::Domain)
    }

    /// Whole calendar months, when a duration was written in months or years.
    fn calendar_months(&self, q: Qty) -> Option<i64> {
        let unit = q.hint.as_single()?;
        let per = unit.calendar_months()?;
        let count = q.hint.si_to_unit(q.si, self.rem());
        (count.fract() == 0.0 && count.abs() < 1e6).then(|| count as i64 * per)
    }

    pub(crate) fn mul(&mut self, lhs: Value, rhs: Value) -> R<Value> {
        Ok(match (lhs, rhs) {
            (Value::Num(x), Value::Num(y)) => Value::Num(x.mul(y)?),
            (Value::Pct(p), other) | (other, Value::Pct(p)) => {
                self.percent = true;
                return self.mul(other, Value::Num(Num::float(p / 100.0)?));
            }
            (Value::Num(n), Value::Qty(q)) | (Value::Qty(q), Value::Num(n)) => {
                Value::Qty(self.scale_qty(q, n.to_f64()))
            }
            (Value::Qty(x), Value::Qty(y)) => qty_product(x, y, 1)?,
            (Value::Num(n), Value::Money(m, c)) | (Value::Money(m, c), Value::Num(n)) => {
                Value::Money(finite(m * n.to_f64())?, c)
            }
            _ => return Err(Error::Dimension),
        })
    }

    fn div(&mut self, lhs: Value, rhs: Value) -> R<Value> {
        Ok(match (lhs, rhs) {
            (Value::Num(x), Value::Num(y)) => Value::Num(x.div(y)?),
            (x, Value::Pct(p)) => {
                self.percent = true;
                return self.div(x, Value::Num(Num::float(p / 100.0)?));
            }
            (Value::Qty(q), Value::Num(n)) => {
                if n.is_zero() {
                    return Err(Error::Domain);
                }
                Value::Qty(self.scale_qty(q, 1.0 / n.to_f64()))
            }
            (Value::Num(n), Value::Qty(q)) => {
                let one = Qty {
                    si: n.to_f64(),
                    dim: Dim::NONE,
                    hint: Hint::default(),
                };
                if q.si == 0.0 {
                    return Err(Error::Domain);
                }
                qty_product(one, q, -1)?
            }
            (Value::Qty(x), Value::Qty(y)) => {
                if y.si == 0.0 {
                    return Err(Error::Domain);
                }
                qty_product(x, y, -1)?
            }
            (Value::Money(m, c), Value::Num(n)) => Value::Money(finite(m / n.to_f64())?, c),
            (Value::Money(x, c1), Value::Money(y, c2)) => {
                let y = self.convert_money(y, c2, c1)?;
                Value::Num(Num::float(x / y)?)
            }
            _ => return Err(Error::Dimension),
        })
    }

    pub(crate) fn convert_money(
        &self,
        amount: f64,
        from: CurrencyCode,
        to: CurrencyCode,
    ) -> R<f64> {
        if from == to {
            return Ok(amount);
        }
        let rates = self.settings.rates.as_ref().ok_or(Error::NoRate)?;
        rates.convert_codes(amount, from, to).ok_or(Error::NoRate)
    }

    fn call(&mut self, name: &str, args: Vec<Term>) -> R<Value> {
        let name = name.to_ascii_lowercase();
        let vals: Vec<Value> = args.into_iter().map(|t| t.val).collect();
        match name.as_str() {
            "sqrt" | "cbrt" => root(&one(&vals)?, if name == "sqrt" { 2 } else { 3 }),
            "abs" => match one(&vals)? {
                Value::Num(n) => Ok(Value::Num(if n.to_f64() < 0.0 { n.neg() } else { n })),
                Value::Qty(q) => Ok(Value::Qty(Qty {
                    si: q.si.abs(),
                    ..q
                })),
                Value::Money(m, c) => Ok(Value::Money(m.abs(), c)),
                _ => Err(Error::Dimension),
            },
            "round" | "floor" | "ceil" | "trunc" => self.round(&name, &vals),
            "sign" | "sgn" => {
                let x = f64_arg(&one(&vals)?)?;
                Ok(Value::Num(Num::Int(if x > 0.0 {
                    1
                } else if x < 0.0 {
                    -1
                } else {
                    0
                })))
            }
            "ln" | "log" | "log2" | "log10" | "lg" | "exp" => logarithm(&name, &vals),
            "sin" | "cos" | "tan" | "sec" | "csc" | "cot" => {
                trigonometric(&name, self.angle_arg(&one(&vals)?)?)
            }
            "asin" | "acos" | "atan" | "arcsin" | "arccos" | "arctan" | "atan2" => {
                let r = match (
                    name.trim_start_matches("arc").trim_start_matches('a'),
                    &vals[..],
                ) {
                    ("tan2", [y, x]) => f64_arg(y)?.atan2(f64_arg(x)?),
                    (f, [x]) => {
                        let x = f64_arg(x)?;
                        match f {
                            "sin" if (-1.0..=1.0).contains(&x) => x.asin(),
                            "cos" if (-1.0..=1.0).contains(&x) => x.acos(),
                            "tan" => x.atan(),
                            _ => return Err(Error::Domain),
                        }
                    }
                    _ => return Err(Error::Syntax),
                };
                Ok(Value::Num(exactish(self.rad_to_setting(r))?))
            }
            "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh" => {
                hyperbolic(&name, f64_arg(&one(&vals)?)?)
            }
            "hypot" => match vals.as_slice() {
                [a, b] => Ok(Value::Num(exactish(f64_arg(a)?.hypot(f64_arg(b)?))?)),
                _ => Err(Error::Syntax),
            },
            "min" | "max" | "sum" | "avg" | "average" | "mean" | "median" => {
                self.aggregate(&name, vals)
            }
            "gcd" | "lcm" => gcd_lcm(name == "gcd", &vals),
            "mod" => match vals.as_slice() {
                [a, b] => modulo(a, b),
                _ => Err(Error::Syntax),
            },
            "fact" | "factorial" => match one(&vals)? {
                Value::Num(n) => Ok(Value::Num(n.factorial()?)),
                _ => Err(Error::Dimension),
            },
            "ncr" | "choose" | "npr" => match vals.as_slice() {
                [n, k] => combinations(int_arg(n)?, int_arg(k)?, name == "npr"),
                _ => Err(Error::Syntax),
            },
            "unix" | "timestamp" | "fromunix" => {
                let n = f64_arg(&one(&vals)?)?;
                datetime::from_unix(n, self.now().time_zone()).map(Value::Instant)
            }
            _ => Err(Error::Unknown),
        }
    }

    fn round(&self, name: &str, vals: &[Value]) -> R<Value> {
        let (x, digits) = match vals {
            [x] => (x, 0),
            [x, d] => {
                let d = int_arg(d)?;
                (
                    x,
                    i32::try_from(d)
                        .ok()
                        .filter(|d| (-15..=15).contains(d))
                        .ok_or(Error::Domain)?,
                )
            }
            _ => return Err(Error::Syntax),
        };
        let op = |v: f64| -> f64 {
            let scale = 10f64.powi(digits);
            let scaled = v * scale;
            let r = match name {
                "floor" => scaled.floor(),
                "ceil" => scaled.ceil(),
                "trunc" => scaled.trunc(),
                _ => scaled.round(),
            };
            r / scale
        };
        Ok(match x {
            Value::Num(Num::Int(i)) if digits >= 0 => Value::Num(Num::Int(*i)),
            Value::Num(n) => Value::Num(exactish(op(n.to_f64()))?),
            Value::Qty(q) => {
                let hint = if q.hint.is_empty() {
                    units::default_hint(q.dim)
                } else {
                    q.hint
                };
                let v = op(hint.si_to_unit(q.si, self.rem()));
                Value::Qty(Qty {
                    si: hint.unit_to_si(v, self.rem()),
                    dim: q.dim,
                    hint,
                })
            }
            Value::Money(m, c) => Value::Money(op(*m), *c),
            _ => return Err(Error::Dimension),
        })
    }

    fn aggregate(&mut self, name: &str, vals: Vec<Value>) -> R<Value> {
        let mut iter = vals.into_iter();
        let first = iter.next().ok_or(Error::Syntax)?;
        let rest: Vec<Value> = iter.collect();
        let count = rest.len() + 1;
        match name {
            "sum" | "avg" | "average" | "mean" => {
                let mut acc = first;
                for v in rest {
                    acc = self.add(acc, v, false)?;
                }
                if name == "sum" {
                    Ok(acc)
                } else {
                    let n = Num::Int(i128::try_from(count).map_err(|_| Error::Domain)?);
                    self.div(acc, Value::Num(n))
                }
            }
            _ => {
                let key = |v: &Value| -> R<f64> {
                    match v {
                        Value::Num(n) => Ok(n.to_f64()),
                        Value::Qty(q) => Ok(q.si),
                        Value::Money(m, _) => Ok(*m),
                        _ => Err(Error::Dimension),
                    }
                };
                let mut all = vec![first];
                all.extend(rest);
                let same_kind = all.windows(2).all(|w| match (&w[0], &w[1]) {
                    (Value::Num(_), Value::Num(_)) => true,
                    (Value::Qty(a), Value::Qty(b)) => a.dim == b.dim,
                    (Value::Money(_, a), Value::Money(_, b)) => a == b,
                    _ => false,
                });
                if !same_kind {
                    return Err(Error::Dimension);
                }
                let mut keyed = all
                    .into_iter()
                    .map(|v| Ok((key(&v)?, v)))
                    .collect::<R<Vec<_>>>()?;
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
                match name {
                    "min" => Ok(keyed.swap_remove(0).1),
                    "max" => keyed.pop().map(|k| k.1).ok_or(Error::Syntax),
                    _ => {
                        let mid = keyed.len() / 2;
                        if keyed.len() % 2 == 1 {
                            Ok(keyed.swap_remove(mid).1)
                        } else {
                            let b = keyed.swap_remove(mid).1;
                            let a = keyed.swap_remove(mid - 1).1;
                            let s = self.add(a, b, false)?;
                            self.div(s, Value::Num(Num::Int(2)))
                        }
                    }
                }
            }
        }
    }

    /// An angle in radians: angle quantities convert, plain numbers use the angle setting.
    fn angle_arg(&self, v: &Value) -> R<f64> {
        match v {
            Value::Qty(q) if q.dim == ANGLE => Ok(q.si),
            Value::Num(n) => Ok(match self.settings.angle_unit {
                AngleUnit::Radians => n.to_f64(),
                AngleUnit::Degrees => n.to_f64().to_radians(),
            }),
            _ => Err(Error::Dimension),
        }
    }

    fn rad_to_setting(&self, r: f64) -> f64 {
        match self.settings.angle_unit {
            AngleUnit::Radians => r,
            AngleUnit::Degrees => r.to_degrees(),
        }
    }
}

fn one(vals: &[Value]) -> R<Value> {
    match vals {
        [v] => Ok(v.clone()),
        _ => Err(Error::Syntax),
    }
}

fn f64_arg(v: &Value) -> R<f64> {
    match v {
        Value::Num(n) => Ok(n.to_f64()),
        Value::Pct(p) => Ok(p / 100.0),
        _ => Err(Error::Dimension),
    }
}

fn int_arg(v: &Value) -> R<i128> {
    match v {
        Value::Num(n) => n.as_int().ok_or(Error::Domain),
        _ => Err(Error::Dimension),
    }
}

fn root(v: &Value, n: u32) -> R<Value> {
    match v {
        Value::Num(x) => root_num(*x, n),
        Value::Qty(q) => {
            let r = i8::try_from(n).unwrap_or(2);
            if q.dim.0.iter().any(|p| p % r != 0) {
                return Err(Error::Dimension);
            }
            let mut dim = q.dim;
            for p in &mut dim.0 {
                *p /= r;
            }
            let si = if n == 2 { q.si.sqrt() } else { q.si.cbrt() };
            Ok(Value::Qty(Qty {
                si: finite(si)?,
                dim,
                hint: Hint::default(),
            }))
        }
        _ => Err(Error::Dimension),
    }
}

fn logarithm(name: &str, vals: &[Value]) -> R<Value> {
    let x = match vals {
        [x] | [x, _] => f64_arg(x)?,
        _ => return Err(Error::Syntax),
    };
    let r = match (name, vals.get(1)) {
        ("exp", None) => x.exp(),
        (_, None) if x <= 0.0 => return Err(Error::Domain),
        ("ln", None) => x.ln(),
        ("log2", None) => x.log2(),
        ("log" | "log10" | "lg", None) => x.log10(),
        ("log", Some(b)) => {
            let b = f64_arg(b)?;
            if x <= 0.0 || b <= 0.0 || b == 1.0 {
                return Err(Error::Domain);
            }
            x.ln() / b.ln()
        }
        _ => return Err(Error::Syntax),
    };
    Ok(Value::Num(exactish(r)?))
}

fn trigonometric(name: &str, x: f64) -> R<Value> {
    let (s, c) = (snap(x.sin(), x), snap(x.cos(), x));
    let r = match name {
        "sin" => s,
        "cos" => c,
        "tan" if c != 0.0 => s / c,
        "sec" if c != 0.0 => 1.0 / c,
        "csc" if s != 0.0 => 1.0 / s,
        "cot" if s != 0.0 => c / s,
        _ => return Err(Error::Domain),
    };
    Ok(Value::Num(exactish(r)?))
}

fn hyperbolic(name: &str, x: f64) -> R<Value> {
    let r = match name {
        "sinh" => x.sinh(),
        "cosh" => x.cosh(),
        "tanh" => x.tanh(),
        "asinh" => x.asinh(),
        "acosh" if x >= 1.0 => x.acosh(),
        "atanh" if x.abs() < 1.0 => x.atanh(),
        _ => return Err(Error::Domain),
    };
    Ok(Value::Num(exactish(r)?))
}

fn gcd_lcm(gcd: bool, vals: &[Value]) -> R<Value> {
    let mut acc: Option<i128> = None;
    for v in vals {
        let n = int_arg(v)?;
        let abs = n.checked_abs().ok_or(Error::Domain)?;
        acc = Some(match acc {
            None => abs,
            Some(a) => {
                let g = num::gcd(a, n).ok_or(Error::Domain)?;
                if gcd {
                    g
                } else if g == 0 {
                    0
                } else {
                    (a / g).checked_mul(abs).ok_or(Error::Domain)?
                }
            }
        });
    }
    acc.map(|a| Value::Num(Num::Int(a))).ok_or(Error::Syntax)
}

/// `n choose k`, or permutations when `ordered`.
fn combinations(n: i128, k: i128, ordered: bool) -> R<Value> {
    if k < 0 || n < 0 || k > n || n > 10_000 {
        return Err(Error::Domain);
    }
    let k = if ordered { k } else { k.min(n - k) };
    let mut acc = Num::Int(1);
    for i in 0..k {
        acc = acc.mul(Num::Int(n - i))?;
        if !ordered {
            acc = acc.div(Num::Int(i + 1))?;
        }
    }
    Ok(Value::Num(acc))
}

fn days(days: f64) -> Value {
    let hint = units::lookup("days", Interp::default())
        .map_or_else(Hint::default, |(u, p)| Hint::single(u, p));
    Value::Qty(Qty {
        si: days * 86_400.0,
        dim: TIME,
        hint,
    })
}

fn seconds(secs: f64) -> Value {
    Value::Qty(Qty {
        si: secs,
        dim: TIME,
        hint: Hint::default(),
    })
}

fn qty_product(x: Qty, y: Qty, sign: i8) -> R<Value> {
    let dim = x
        .dim
        .mul(y.dim.pow(sign).ok_or(Error::Domain)?)
        .ok_or(Error::Domain)?;
    let si = finite(if sign > 0 { x.si * y.si } else { x.si / y.si })?;
    if dim.is_none() {
        return Ok(Value::Num(Num::Float(si)));
    }
    Ok(Value::Qty(Qty {
        si,
        dim,
        hint: x.hint.mul(&y.hint, sign),
    }))
}

fn modulo(lhs: &Value, rhs: &Value) -> R<Value> {
    Ok(match (lhs, rhs) {
        (Value::Num(x), Value::Num(y)) => Value::Num(x.rem(*y)?),
        (Value::Qty(x), Value::Qty(y)) if x.dim == y.dim && y.si != 0.0 => {
            let si = x.si - y.si * (x.si / y.si).floor();
            Value::Qty(Qty { si, ..*x })
        }
        _ => return Err(Error::Dimension),
    })
}

fn pow(lhs: &Value, rhs: &Value) -> R<Value> {
    let Value::Num(exp) = rhs else {
        return Err(Error::Dimension);
    };
    Ok(match lhs {
        Value::Num(base) => Value::Num(base.pow(*exp)?),
        Value::Qty(q) => {
            let n = exp
                .as_int()
                .and_then(|i| i8::try_from(i).ok())
                .filter(|n| (-8..=8).contains(n))
                .ok_or(Error::Domain)?;
            let dim = q.dim.pow(n).ok_or(Error::Domain)?;
            let si = finite(q.si.powi(i32::from(n)))?;
            if dim.is_none() {
                Value::Num(Num::Float(si))
            } else {
                Value::Qty(Qty {
                    si,
                    dim,
                    hint: q.hint.pow(n),
                })
            }
        }
        _ => return Err(Error::Dimension),
    })
}

/// Rejects infinities and NaN.
pub(crate) fn finite(x: f64) -> R<f64> {
    if x.is_finite() {
        Ok(x)
    } else {
        Err(Error::Domain)
    }
}

/// A float result, snapped to an integer when it is one to within rounding error, so that
/// `log10(1000)` is exactly 3.
fn exactish(x: f64) -> R<Num> {
    let x = finite(x)?;
    let r = x.round();
    if r != 0.0 && (x - r).abs() < 1e-12 * r.abs() && r.abs() < 9e15 {
        return Ok(Num::Int(r as i128));
    }
    Ok(Num::Float(x))
}

/// Trigonometric results within rounding error of 0, ±1/2 or ±1 snap to them, so that
/// `sin(pi)` is 0 and `cos(60°)` is 0.5. Tiny arguments are left alone.
fn snap(r: f64, arg: f64) -> f64 {
    if arg.abs() < 1e-6 {
        return r;
    }
    let half = (r * 2.0).round() / 2.0;
    if (r - half).abs() < 1e-14 { half } else { r }
}

fn root_num(n: Num, root: u32) -> R<Value> {
    if let Some(i) = n.as_int() {
        let neg = i < 0;
        if neg && root == 2 {
            return Err(Error::Domain);
        }
        let f = (i as f64).abs();
        let guess = if root == 2 { f.sqrt() } else { f.cbrt() }.round() as i128;
        for g in [guess - 1, guess, guess + 1] {
            if g >= 0 && g.checked_pow(root) == Some(i.abs()) {
                return Ok(Value::Num(Num::Int(if neg { -g } else { g })));
            }
        }
    }
    let x = n.to_f64();
    let r = if root == 2 {
        if x < 0.0 {
            return Err(Error::Domain);
        }
        x.sqrt()
    } else {
        x.cbrt()
    };
    Ok(Value::Num(Num::float(r)?))
}
