//! Pratt parser producing a small expression tree.
//!
//! Binding powers, loosest first:
//!
//! | power | operators |
//! | --- | --- |
//! | 10 | `+ -` (and `plus`, `minus`) |
//! | 20 | `* / mod of off per` (and `times`, `x`, `divided by`), `%` as modulo |
//! | 30 | implicit multiplication before a number or `(`: `3(4+5)`, `3 ft 4 in` |
//! | 32 | a word after a value: units, constants and scale words (`5 km`, `2pi`, `10k`) |
//! | 35 | unary minus |
//! | 40 | `^ **` (right associative) |
//! | 45 | superscripts, `squared`, `cubed` |
//! | 50 | postfix `!` and `%` |
//!
//! The split between 30 and 32 lets `3 ft 4 in` group as `(3 ft)(4 in)`.

use std::borrow::Cow;

use jiff::civil::{Date, Time, Weekday};

use crate::lexer::{Radix, Tok};
use crate::num::Num;
use crate::rates::CurrencyCode;
use crate::{Error, MAX_DEPTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    /// `20% of 150`, `half of 80`
    Of,
    /// `15% off 80`
    Off,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr<'a> {
    Num(Num, Radix),
    /// A word or several words naming one thing ("fl oz", "new year's eve").
    Ident(Cow<'a, str>),
    /// A currency symbol, which acts like a unit.
    Cur(CurrencyCode),
    Date(Date),
    Time(Time),
    /// A month and day, optionally with a year: `march 1`, `1 mar 2027`.
    MonthDay(i8, i8, Option<i16>),
    /// `next monday`, `last friday`.
    Weekday(Rel, Cow<'a, str>),
    Group(Box<Expr<'a>>),
    Neg(Box<Expr<'a>>),
    Bin(BinOp, Box<Expr<'a>>, Box<Expr<'a>>),
    /// Two values written next to each other: units (`5 km`), implicit multiplication
    /// (`2pi`) or a sum of quantities (`3 ft 4 in`).
    Juxt(Box<Expr<'a>>, Box<Expr<'a>>),
    Percent(Box<Expr<'a>>),
    Fact(Box<Expr<'a>>),
    Call(&'a str, Vec<Expr<'a>>),
}

/// Direction for a relative weekday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rel {
    Next,
    Last,
}

/// A parsed input: an expression and an optional conversion target.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Query<'a> {
    pub(crate) expr: Expr<'a>,
    pub(crate) target: Option<Target<'a>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Target<'a> {
    /// The word that introduced the target: `to`, `in`, `as`, `into` or `→`.
    pub(crate) keyword: &'a str,
    pub(crate) expr: Expr<'a>,
}

/// Functions that can be called with parentheses.
pub(crate) const FUNCTIONS: &[&str] = &[
    "sqrt",
    "cbrt",
    "abs",
    "round",
    "floor",
    "ceil",
    "trunc",
    "ln",
    "log",
    "log2",
    "log10",
    "lg",
    "exp",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "arcsin",
    "arccos",
    "arctan",
    "atan2",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "sec",
    "csc",
    "cot",
    "min",
    "max",
    "sum",
    "avg",
    "average",
    "mean",
    "median",
    "gcd",
    "lcm",
    "mod",
    "fact",
    "factorial",
    "ncr",
    "choose",
    "npr",
    "sign",
    "sgn",
    "hypot",
    "unix",
    "timestamp",
    "fromunix",
];

/// Functions that can also be called without parentheses: `sqrt 16`, `sin 30°`.
const PREFIX_FUNCTIONS: &[&str] = &[
    "sqrt",
    "cbrt",
    "abs",
    "ln",
    "log",
    "log2",
    "log10",
    "lg",
    "exp",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "arcsin",
    "arccos",
    "arctan",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "csc",
    "cot",
    "floor",
    "ceil",
    "round",
    "trunc",
    "fact",
    "factorial",
    "sign",
    "sgn",
    "unix",
    "timestamp",
    "fromunix",
];

/// Words that are operators or keywords, never values.
const KEYWORDS: &[&str] = &[
    "to",
    "in",
    "as",
    "into",
    "of",
    "off",
    "per",
    "plus",
    "minus",
    "less",
    "times",
    "x",
    "over",
    "divided",
    "multiplied",
    "by",
    "mod",
    "modulo",
    "and",
    "squared",
    "cubed",
    "percent",
    "pct",
];

const MONTHS: &[(&str, i8)] = &[
    ("january", 1),
    ("jan", 1),
    ("february", 2),
    ("feb", 2),
    ("march", 3),
    ("mar", 3),
    ("april", 4),
    ("apr", 4),
    ("may", 5),
    ("june", 6),
    ("jun", 6),
    ("july", 7),
    ("jul", 7),
    ("august", 8),
    ("aug", 8),
    ("september", 9),
    ("sep", 9),
    ("sept", 9),
    ("october", 10),
    ("oct", 10),
    ("november", 11),
    ("nov", 11),
    ("december", 12),
    ("dec", 12),
];

pub(crate) fn month(word: &str) -> Option<i8> {
    let lower = word.to_ascii_lowercase();
    MONTHS.iter().find(|(m, _)| *m == lower).map(|(_, n)| *n)
}

fn is_keyword(word: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word))
}

fn lower_eq(word: &str, other: &str) -> bool {
    word.eq_ignore_ascii_case(other)
}

/// Parses tokens into a [`Query`]. `is_name` reports whether a multi-word phrase names
/// something (a unit, currency or date) so it can be read as one identifier.
pub(crate) fn parse<'a>(
    tokens: &[Tok<'a>],
    is_name: &dyn Fn(&str) -> bool,
) -> Result<Query<'a>, Error> {
    let mut p = Parser {
        tokens,
        pos: 0,
        depth: 0,
        target_mode: false,
        is_name,
    };
    if tokens.is_empty() {
        return Err(Error::Syntax);
    }
    let expr = p.expr(0)?;
    let target = match p.peek() {
        None => None,
        Some(Tok::Ident(k)) if ["to", "in", "as", "into"].iter().any(|w| lower_eq(k, w)) => {
            p.pos += 1;
            Some(p.target(k)?)
        }
        Some(Tok::Op('→')) => {
            p.pos += 1;
            Some(p.target("→")?)
        }
        Some(_) => return Err(Error::Syntax),
    };
    if p.peek().is_some() {
        return Err(Error::Syntax);
    }
    Ok(Query { expr, target })
}

struct Parser<'t, 'a> {
    tokens: &'t [Tok<'a>],
    pos: usize,
    depth: usize,
    /// In a conversion target, `in` is always inches and `and` joins units.
    target_mode: bool,
    is_name: &'t dyn Fn(&str) -> bool,
}

/// What an infix token does.
#[derive(Debug, Clone, Copy)]
enum Infix {
    Bin(BinOp, u8),
    /// Implicit multiplication or unit attachment, with its binding power.
    Juxt(u8),
    /// Implicit juxtaposition consuming a keyword first (`and`).
    JuxtWord,
    Percent,
    Fact,
    Power(i8),
    /// `'` and `"` after a number: feet and inches.
    FeetInches(&'static str),
    /// `to the power of`
    ToThePowerOf(usize),
    /// `in` read as inches after a value.
    Inch,
}

impl<'a> Parser<'_, 'a> {
    fn peek(&self) -> Option<Tok<'a>> {
        self.tokens.get(self.pos).copied()
    }

    fn peek_at(&self, n: usize) -> Option<Tok<'a>> {
        self.tokens.get(self.pos + n).copied()
    }

    fn next(&mut self) -> Option<Tok<'a>> {
        let t = self.peek();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn ident_at(&self, n: usize) -> Option<&'a str> {
        match self.peek_at(n) {
            Some(Tok::Ident(w)) => Some(w),
            _ => None,
        }
    }

    fn target(&mut self, keyword: &'a str) -> Result<Target<'a>, Error> {
        self.target_mode = true;
        let expr = self.expr(0)?;
        Ok(Target { keyword, expr })
    }

    fn can_start_operand(&self, tok: Option<Tok<'a>>) -> bool {
        match tok {
            Some(Tok::Num(..) | Tok::Date(_) | Tok::Time(_) | Tok::Cur(_) | Tok::Op('(')) => true,
            Some(Tok::Ident(w)) => !is_keyword(w) || (self.target_mode && lower_eq(w, "in")),
            _ => false,
        }
    }

    fn expr(&mut self, min_bp: u8) -> Result<Expr<'a>, Error> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::TooComplex);
        }
        let mut lhs = self.nud()?;
        while let Some(tok) = self.peek() {
            let Some(infix) = self.infix(tok) else {
                break;
            };
            let lbp = match infix {
                Infix::Bin(_, bp) | Infix::Juxt(bp) => bp,
                Infix::JuxtWord => 30,
                Infix::Percent | Infix::Fact => 50,
                Infix::Power(_) => 45,
                Infix::FeetInches(_) | Infix::Inch => 32,
                Infix::ToThePowerOf(_) => 40,
            };
            if lbp <= min_bp {
                break;
            }
            lhs = match infix {
                Infix::Bin(op, bp) => {
                    self.pos += 1;
                    // `divided by`, `multiplied by`
                    if self.ident_at(0).is_some_and(|w| lower_eq(w, "by")) {
                        self.pos += 1;
                    }
                    let rhs = self.expr(if op == BinOp::Pow { bp - 1 } else { bp })?;
                    self.fraction_with_unit(op, lhs, rhs)
                }
                Infix::Juxt(bp) => {
                    let rhs = self.expr(bp)?;
                    Expr::Juxt(Box::new(lhs), Box::new(rhs))
                }
                Infix::JuxtWord => {
                    self.pos += 1;
                    let rhs = self.expr(30)?;
                    Expr::Juxt(Box::new(lhs), Box::new(rhs))
                }
                Infix::Percent => {
                    self.pos += 1;
                    Expr::Percent(Box::new(lhs))
                }
                Infix::Fact => {
                    self.pos += 1;
                    Expr::Fact(Box::new(lhs))
                }
                Infix::Power(n) => {
                    self.pos += 1;
                    Expr::Bin(
                        BinOp::Pow,
                        Box::new(lhs),
                        Box::new(Expr::Num(Num::Int(n.into()), Radix::Dec)),
                    )
                }
                Infix::FeetInches(unit) => {
                    self.pos += 1;
                    Expr::Juxt(Box::new(lhs), Box::new(Expr::Ident(Cow::Borrowed(unit))))
                }
                Infix::Inch => {
                    self.pos += 1;
                    Expr::Juxt(Box::new(lhs), Box::new(Expr::Ident(Cow::Borrowed("in"))))
                }
                Infix::ToThePowerOf(words) => {
                    self.pos += words;
                    let rhs = self.expr(39)?;
                    Expr::Bin(BinOp::Pow, Box::new(lhs), Box::new(rhs))
                }
            };
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn infix(&self, tok: Tok<'a>) -> Option<Infix> {
        use BinOp::{Add, Div, Mod, Mul, Sub};
        Some(match tok {
            Tok::Op('+') => Infix::Bin(Add, 10),
            Tok::Op('-') => Infix::Bin(Sub, 10),
            Tok::Op('*') => Infix::Bin(Mul, 20),
            Tok::Op('/') => Infix::Bin(Div, 20),
            Tok::Op('^') => Infix::Bin(BinOp::Pow, 40),
            Tok::Op('!') => Infix::Fact,
            Tok::Op('%') => {
                if self.can_start_operand(self.peek_at(1)) {
                    Infix::Bin(Mod, 20)
                } else {
                    Infix::Percent
                }
            }
            Tok::Op('\'') => Infix::FeetInches("ft"),
            Tok::Op('"') => Infix::FeetInches("in"),
            Tok::Sup(n) => Infix::Power(n),
            Tok::Num(..) | Tok::Date(_) | Tok::Time(_) | Tok::Op('(') => Infix::Juxt(30),
            Tok::Cur(_) => Infix::Juxt(32),
            Tok::Ident(w) => return self.infix_word(w),
            Tok::Op(_) => return None,
        })
    }

    fn infix_word(&self, w: &str) -> Option<Infix> {
        use BinOp::{Add, Div, Mod, Mul, Of, Off, Sub};
        let lower = w.to_ascii_lowercase();
        Some(match lower.as_str() {
            "plus" => Infix::Bin(Add, 10),
            "minus" | "less" => Infix::Bin(Sub, 10),
            "times" | "x" | "multiplied" => Infix::Bin(Mul, 20),
            "over" | "divided" | "per" => Infix::Bin(Div, 20),
            "mod" | "modulo" => Infix::Bin(Mod, 20),
            "of" => Infix::Bin(Of, 20),
            "off" => Infix::Bin(Off, 20),
            "percent" | "pct" => Infix::Percent,
            "squared" => Infix::Power(2),
            "cubed" => Infix::Power(3),
            "and" if self.can_start_operand(self.peek_at(1)) => Infix::JuxtWord,
            "in" if self.target_mode => Infix::Juxt(32),
            "in" if self.in_is_unit() => Infix::Inch,
            "to" => {
                let w1 = self.ident_at(1).map(str::to_ascii_lowercase);
                let w2 = self.ident_at(2).map(str::to_ascii_lowercase);
                let w3 = self.ident_at(3).map(str::to_ascii_lowercase);
                match (w1.as_deref(), w2.as_deref(), w3.as_deref()) {
                    (Some("the"), Some("power"), Some("of")) => Infix::ToThePowerOf(4),
                    (Some("the"), Some("power"), _) | (Some("power"), Some("of"), _) => {
                        Infix::ToThePowerOf(3)
                    }
                    _ => return None,
                }
            }
            _ if is_keyword(w) => return None,
            _ => Infix::Juxt(32),
        })
    }

    /// After a value, `in` is inches when what follows cannot be a conversion target:
    /// `3 ft 4 in to cm`, `10 in + 2 cm`, `12 in`.
    fn in_is_unit(&self) -> bool {
        match self.peek_at(1) {
            None
            | Some(Tok::Num(..) | Tok::Op('+' | '-' | '*' | '/' | '^' | ')' | '→') | Tok::Sup(_)) => {
                true
            }
            Some(Tok::Ident(w)) => ["to", "in", "as", "into", "and"]
                .iter()
                .any(|k| lower_eq(w, k)),
            _ => false,
        }
    }

    fn nud(&mut self) -> Result<Expr<'a>, Error> {
        let tok = self.next().ok_or(Error::Syntax)?;
        Ok(match tok {
            Tok::Num(n, radix) => {
                // `1 march`, `1 mar 2027`
                if let Some(m) = self.ident_at(0).and_then(month)
                    && let Some(day) = n.as_int().and_then(|d| i8::try_from(d).ok())
                {
                    self.pos += 1;
                    let year = self.year();
                    return Ok(Expr::MonthDay(m, day, year));
                }
                Expr::Num(n, radix)
            }
            Tok::Date(d) => Expr::Date(d),
            Tok::Time(t) => Expr::Time(t),
            Tok::Op('(') => {
                let inner = self.expr(0)?;
                match self.next() {
                    Some(Tok::Op(')')) | None => {}
                    Some(_) => return Err(Error::Syntax),
                }
                Expr::Group(Box::new(inner))
            }
            Tok::Op('-') => Expr::Neg(Box::new(self.expr(35)?)),
            Tok::Op('+') => self.expr(35)?,
            Tok::Cur(code) => {
                if matches!(self.peek(), Some(Tok::Num(..) | Tok::Op('('))) {
                    let amount = self.expr(32)?;
                    Expr::Juxt(Box::new(amount), Box::new(Expr::Cur(code)))
                } else {
                    Expr::Cur(code)
                }
            }
            Tok::Ident(w) => self.word(w)?,
            Tok::Op(_) | Tok::Sup(_) => return Err(Error::Syntax),
        })
    }

    /// An optional year after a month and day: `march 1 2027`, `mar 1, 2027`.
    fn year(&mut self) -> Option<i16> {
        let skip = usize::from(self.peek() == Some(Tok::Op(',')));
        if let Some(Tok::Num(Num::Int(y), Radix::Dec)) = self.peek_at(skip)
            && (1000..=9999).contains(&y)
        {
            self.pos += skip + 1;
            return i16::try_from(y).ok();
        }
        None
    }

    fn word(&mut self, w: &'a str) -> Result<Expr<'a>, Error> {
        let lower = w.to_ascii_lowercase();
        let next = self.peek();
        let next_word = self.ident_at(0).map(str::to_ascii_lowercase);

        if FUNCTIONS.contains(&lower.as_str()) && next == Some(Tok::Op('(')) {
            self.pos += 1;
            let args = self.args()?;
            return Ok(Expr::Call(w, args));
        }
        if PREFIX_FUNCTIONS.contains(&lower.as_str())
            && (self.can_start_operand(next) || next == Some(Tok::Op('-')))
        {
            let arg = self.expr(29)?;
            return Ok(Expr::Call(w, vec![arg]));
        }
        match (lower.as_str(), next_word.as_deref()) {
            ("half" | "quarter" | "third", Some("of")) | ("double" | "twice" | "triple", _) => {
                let factor = match lower.as_str() {
                    "half" => Expr::Bin(BinOp::Div, Box::new(int(1)), Box::new(int(2))),
                    "quarter" => Expr::Bin(BinOp::Div, Box::new(int(1)), Box::new(int(4))),
                    "third" => Expr::Bin(BinOp::Div, Box::new(int(1)), Box::new(int(3))),
                    "triple" => int(3),
                    _ => int(2),
                };
                if next_word.as_deref() == Some("of") {
                    self.pos += 1;
                }
                let rhs = self.expr(20)?;
                return Ok(Expr::Bin(BinOp::Of, Box::new(factor), Box::new(rhs)));
            }
            ("square" | "cube", Some("root")) => {
                self.pos += 1;
                if self.ident_at(0).is_some_and(|w| lower_eq(w, "of")) {
                    self.pos += 1;
                }
                let arg = self.expr(29)?;
                let f = if lower == "square" { "sqrt" } else { "cbrt" };
                return Ok(Expr::Call(f, vec![arg]));
            }
            ("square" | "sq" | "cubic" | "cu", Some(_)) => {
                let power = if matches!(lower.as_str(), "square" | "sq") {
                    2
                } else {
                    3
                };
                let unit = self.expr(32)?;
                return Ok(Expr::Bin(BinOp::Pow, Box::new(unit), Box::new(int(power))));
            }
            ("next" | "last" | "this" | "coming", Some(day)) if weekday_name(day) => {
                self.pos += 1;
                let rel = if lower == "last" {
                    Rel::Last
                } else {
                    Rel::Next
                };
                return Ok(Expr::Weekday(rel, Cow::Owned(day.to_string())));
            }
            _ => {}
        }
        if let Some(m) = month(w)
            && let Some(Tok::Num(Num::Int(day), Radix::Dec)) = next
            && (1..=31).contains(&day)
        {
            self.pos += 1;
            // `march 1st`
            if self
                .ident_at(0)
                .is_some_and(|s| ["st", "nd", "rd", "th"].iter().any(|x| lower_eq(s, x)))
            {
                self.pos += 1;
            }
            let year = self.year();
            return Ok(Expr::MonthDay(m, i8::try_from(day).unwrap_or(1), year));
        }
        // Multi-word names, longest first: "new year's eve", "fl oz".
        for extra in (1..=2).rev() {
            let words: Option<Vec<&str>> = (0..extra).map(|i| self.ident_at(i)).collect();
            if let Some(words) = words {
                let mut name = w.to_string();
                for word in &words {
                    name.push(' ');
                    name.push_str(word);
                }
                if (self.is_name)(&name) {
                    self.pos += extra;
                    return Ok(Expr::Ident(Cow::Owned(name)));
                }
            }
        }
        if is_keyword(w) && !(self.target_mode && lower == "in") {
            return Err(Error::Syntax);
        }
        Ok(Expr::Ident(Cow::Borrowed(w)))
    }

    /// Builds a binary operation, reading `1/2 km` and `3/4 cup` as fractions of a unit
    /// rather than one over a quantity. `1/2pi` stays `1/(2π)`.
    fn fraction_with_unit(&self, op: BinOp, lhs: Expr<'a>, rhs: Expr<'a>) -> Expr<'a> {
        match (op, lhs, rhs) {
            (BinOp::Div, lhs @ Expr::Num(..), Expr::Juxt(num, unit))
                if matches!(*num, Expr::Num(..))
                    && matches!(&*unit, Expr::Ident(w) if (self.is_name)(w)) =>
            {
                let fraction = Expr::Bin(BinOp::Div, Box::new(lhs), num);
                Expr::Juxt(Box::new(Expr::Group(Box::new(fraction))), unit)
            }
            (op, lhs, rhs) => Expr::Bin(op, Box::new(lhs), Box::new(rhs)),
        }
    }

    fn args(&mut self) -> Result<Vec<Expr<'a>>, Error> {
        let mut args = Vec::new();
        if matches!(self.peek(), Some(Tok::Op(')'))) {
            self.pos += 1;
            return Ok(args);
        }
        loop {
            if args.len() >= 64 {
                return Err(Error::TooComplex);
            }
            args.push(self.expr(0)?);
            match self.next() {
                Some(Tok::Op(',' | ';')) => {}
                Some(Tok::Op(')')) | None => return Ok(args),
                Some(_) => return Err(Error::Syntax),
            }
        }
    }
}

fn int(i: i128) -> Expr<'static> {
    Expr::Num(Num::Int(i), Radix::Dec)
}

fn weekday_name(word: &str) -> bool {
    weekday(word).is_some()
}

const WEEKDAYS: &[(&str, Weekday)] = &[
    ("monday", Weekday::Monday),
    ("mon", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("tue", Weekday::Tuesday),
    ("tues", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("wed", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("thu", Weekday::Thursday),
    ("thur", Weekday::Thursday),
    ("thurs", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("fri", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sat", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
    ("sun", Weekday::Sunday),
];

/// Parses a weekday name or abbreviation.
pub(crate) fn weekday(word: &str) -> Option<Weekday> {
    let lower = word.to_ascii_lowercase();
    WEEKDAYS.iter().find(|(w, _)| *w == lower).map(|(_, d)| *d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;

    /// Renders the tree compactly for assertions.
    fn show(e: &Expr<'_>) -> String {
        match e {
            Expr::Num(n, _) => match n {
                Num::Int(i) => i.to_string(),
                Num::Float(f) => f.to_string(),
            },
            Expr::Ident(w) => w.to_string(),
            Expr::Cur(c) => c.to_string(),
            Expr::Date(d) => d.to_string(),
            Expr::Time(t) => t.to_string(),
            Expr::MonthDay(m, d, y) => format!("{m}/{d}/{y:?}"),
            Expr::Weekday(r, d) => format!("{r:?} {d}"),
            Expr::Group(e) => format!("({})", show(e)),
            Expr::Neg(e) => format!("-{}", show(e)),
            Expr::Bin(op, a, b) => format!("[{} {op:?} {}]", show(a), show(b)),
            Expr::Juxt(a, b) => format!("<{} {}>", show(a), show(b)),
            Expr::Percent(e) => format!("{}%", show(e)),
            Expr::Fact(e) => format!("{}!", show(e)),
            Expr::Call(f, args) => {
                format!(
                    "{f}({})",
                    args.iter().map(show).collect::<Vec<_>>().join(", ")
                )
            }
        }
    }

    fn parse_str(s: &str) -> String {
        let tokens = Lexer::tokenize(s, false).unwrap_or_else(|e| panic!("{s}: {e:?}"));
        let names = |n: &str| matches!(n, "fl oz" | "new year's eve" | "new year's" | "km");
        let q = parse(&tokens, &names).unwrap_or_else(|e| panic!("{s}: {e:?}"));
        match q.target {
            Some(t) => format!("{} {} {}", show(&q.expr), t.keyword, show(&t.expr)),
            None => show(&q.expr),
        }
    }

    #[test]
    fn precedence() {
        let cases = [
            ("1 + 2 * 3", "[1 Add [2 Mul 3]]"),
            ("2 ^ 3 ^ 2", "[2 Pow [3 Pow 2]]"),
            ("-2^2", "-[2 Pow 2]"),
            ("2^-1", "[2 Pow -1]"),
            ("10 - 4 - 3", "[[10 Sub 4] Sub 3]"),
            ("2pi", "<2 pi>"),
            ("3(4+5)", "<3 ([4 Add 5])>"),
            ("1/2pi", "[1 Div <2 pi>]"),
            ("1/2 km", "<([1 Div 2]) km>"),
            ("5!", "5!"),
            ("3! + 1", "[3! Add 1]"),
            ("10 % 3", "[10 Mod 3]"),
            ("20% of 150", "[20% Of 150]"),
            ("150 + 10%", "[150 Add 10%]"),
            ("15% off 80", "[15% Off 80]"),
            ("5 plus 3", "[5 Add 3]"),
            ("10 times 4", "[10 Mul 4]"),
            ("10 divided by 4", "[10 Div 4]"),
            ("half of 80", "[[1 Div 2] Of 80]"),
            ("2 to the power of 10", "[2 Pow 10]"),
            ("sqrt 16 + 9", "[sqrt(16) Add 9]"),
            ("sqrt(16)", "sqrt(16)"),
            ("max(1, 2, 3)", "max(1, 2, 3)"),
            ("round(2.567, 2)", "round(2.567, 2)"),
            ("sqrt(16", "sqrt(16)"),
            ("5²", "[5 Pow 2]"),
            ("3 squared", "[3 Pow 2]"),
        ];
        for (input, want) in cases {
            assert_eq!(parse_str(input), want, "{input}");
        }
    }

    #[test]
    fn units_and_targets() {
        let cases = [
            ("5 km to mi", "<5 km> to mi"),
            ("5km in miles", "<5 km> in miles"),
            ("3 ft 4 in to cm", "<<3 ft> <4 in>> to cm"),
            ("60 mph in km/h", "<60 mph> in [km Div h]"),
            ("60 km/h", "[<60 km> Div h]"),
            ("5 m²", "<5 [m Pow 2]>"),
            ("10 in", "<10 in>"),
            ("255 in hex", "255 in hex"),
            ("180 cm to ft in", "<180 cm> to <ft in>"),
            ("10k jpy in usd", "<<10 k> jpy> in usd"),
            ("€50 in dollars", "<50 EUR> in dollars"),
            ("2 fl oz to ml", "<2 fl oz> to ml"),
            ("5'10\"", "<<5 ft> <10 in>>"),
            ("2h 30m + 45m", "[<<2 h> <30 m>> Add <45 m>]"),
            ("10 square feet", "<10 [feet Pow 2]>"),
            ("0xff to dec", "255 to dec"),
            ("1 march 2027", "3/1/Some(2027)"),
            ("march 1", "3/1/None"),
            ("next friday", "Next friday"),
            ("3 feet and 4 inches", "<<3 feet> <4 inches>>"),
            ("5 km -> m", "<5 km> → m"),
        ];
        for (input, want) in cases {
            assert_eq!(parse_str(input), want, "{input}");
        }
    }

    #[test]
    fn errors() {
        for input in [
            "", "+", "*", "2 +", "(", "1 to", "2 )", "to 5", "c++", "5 to to",
        ] {
            let tokens = Lexer::tokenize(input, false).unwrap_or_default();
            assert!(parse(&tokens, &|_| false).is_err(), "{input}");
        }
    }

    #[test]
    fn deep_nesting_is_rejected() {
        let input = "(".repeat(100) + "1";
        let tokens = Lexer::tokenize(&input, false).unwrap_or_default();
        assert!(parse(&tokens, &|_| false).is_err());
    }
}
