//! Hand-written lexer.

use jiff::civil::{Date, Time};

use crate::num::Num;
use crate::rates::{self, CurrencyCode};
use crate::{Error, MAX_TOKENS};

/// How a number literal was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Radix {
    Dec,
    /// Decimal with an exponent, such as `1e9`.
    Sci,
    Hex,
    Bin,
    Oct,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Tok<'a> {
    Num(Num, Radix),
    Ident(&'a str),
    /// One of `+ - * / ^ % ! ( ) , ; ' "` and `→` for `->`/`=>`.
    Op(char),
    /// A superscript power such as `²`.
    Sup(i8),
    Cur(CurrencyCode),
    Date(Date),
    Time(Time),
}

pub(crate) struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    depth: i32,
    comma_decimal: bool,
    last_was_num: bool,
}

impl<'a> Lexer<'a> {
    /// Splits `src` into tokens. `comma_decimal` selects `,` as the decimal separator.
    pub(crate) fn tokenize(src: &'a str, comma_decimal: bool) -> Result<Vec<Tok<'a>>, Error> {
        let mut lexer = Lexer {
            src,
            pos: 0,
            depth: 0,
            comma_decimal,
            last_was_num: false,
        };
        let mut out = Vec::with_capacity(16);
        while let Some(token) = lexer.next_token()? {
            if out.len() >= MAX_TOKENS {
                return Err(Error::TooComplex);
            }
            lexer.last_was_num = matches!(token, Tok::Num(..));
            out.push(token);
        }
        Ok(out)
    }

    fn rest(&self) -> &'a str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.rest().chars().nth(n)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn next_token(&mut self) -> Result<Option<Tok<'a>>, Error> {
        // `3x4` means 3 * 4.
        if self.last_was_num
            && self.peek() == Some('x')
            && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())
        {
            self.bump();
            return Ok(Some(Tok::Op('*')));
        }
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
        let start = self.pos;
        let Some(c) = self.peek() else {
            return Ok(None);
        };
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            return self.number().map(Some);
        }
        if is_ident_start(c) {
            return Ok(Some(self.ident()));
        }
        self.bump();
        let tok = match c {
            '+' | '/' | '^' | '%' | '!' | ',' | ';' | '\'' | '"' => Tok::Op(c),
            '(' | '[' | '{' => {
                self.depth += 1;
                Tok::Op('(')
            }
            ')' | ']' | '}' => {
                self.depth -= 1;
                Tok::Op(')')
            }
            '*' => {
                if self.peek() == Some('*') {
                    self.bump();
                    Tok::Op('^')
                } else {
                    Tok::Op('*')
                }
            }
            '×' | '·' | '⋅' | '∙' => Tok::Op('*'),
            '÷' | '∕' => Tok::Op('/'),
            '−' | '–' => Tok::Op('-'),
            '-' | '=' => {
                if self.peek() == Some('>') {
                    self.bump();
                    Tok::Op('→')
                } else if c == '-' {
                    Tok::Op('-')
                } else if self.rest().trim().is_empty() {
                    // A trailing `=` as in `2+2=`.
                    return Ok(None);
                } else {
                    return Err(Error::Syntax);
                }
            }
            '→' => Tok::Op('→'),
            '²' => Tok::Sup(2),
            '³' => Tok::Sup(3),
            '√' => Tok::Ident("sqrt"),
            '∛' => Tok::Ident("cbrt"),
            '′' => Tok::Op('\''),
            '″' => Tok::Op('"'),
            _ => {
                let sym = self.src.get(start..self.pos).unwrap_or("");
                Tok::Cur(rates::symbol(sym).ok_or(Error::Syntax)?)
            }
        };
        Ok(Some(tok))
    }

    fn ident(&mut self) -> Tok<'a> {
        let start = self.pos;
        let first = self.bump();
        if matches!(first, Some('°' | 'º')) && !self.peek().is_some_and(char::is_alphabetic) {
            return Tok::Ident(self.src.get(start..self.pos).unwrap_or(""));
        }
        loop {
            match self.peek() {
                Some(c) if c.is_alphabetic() || c.is_ascii_digit() || c == '_' => {
                    self.bump();
                }
                // Apostrophes inside words: `new year's`.
                Some('\'' | '’')
                    if self.peek_at(1).is_some_and(char::is_alphabetic)
                        && self
                            .src
                            .get(start..self.pos)
                            .is_some_and(|w| w.chars().last().is_some_and(char::is_alphabetic)) =>
                {
                    self.bump();
                }
                _ => break,
            }
        }
        let word = self.src.get(start..self.pos).unwrap_or("");
        // `US$`, `R$`
        if self.peek() == Some('$') {
            let with_dollar = self.src.get(start..self.pos + 1).unwrap_or("");
            if let Some(code) = rates::symbol(with_dollar) {
                self.bump();
                return Tok::Cur(code);
            }
        }
        Tok::Ident(word)
    }

    fn digits(&mut self, radix: u32) -> &'a str {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_digit(radix) || (c == '_' && radix != 10))
        {
            self.bump();
        }
        self.src.get(start..self.pos).unwrap_or("")
    }

    /// Whether the next characters are exactly `n` ASCII digits (not followed by another).
    fn digits_ahead(&self, skip: usize, n: usize) -> bool {
        let rest = self.rest().as_bytes();
        rest.len() >= skip + n
            && rest[skip..skip + n].iter().all(u8::is_ascii_digit)
            && !rest.get(skip + n).is_some_and(u8::is_ascii_digit)
    }

    fn number(&mut self) -> Result<Tok<'a>, Error> {
        let start = self.pos;
        let rest = self.rest().as_bytes();
        if rest.first() == Some(&b'0')
            && let Some(radix) = match rest.get(1) {
                Some(b'x' | b'X') => Some((16, Radix::Hex)),
                Some(b'b' | b'B') => Some((2, Radix::Bin)),
                Some(b'o' | b'O') => Some((8, Radix::Oct)),
                _ => None,
            }
            && rest
                .get(2)
                .is_some_and(|c| char::from(*c).is_digit(radix.0))
        {
            self.pos += 2;
            let digits: String = self.digits(radix.0).chars().filter(|&c| c != '_').collect();
            if self.peek().is_some_and(char::is_alphanumeric) {
                return Err(Error::Syntax);
            }
            let value = i128::from_str_radix(&digits, radix.0).map_err(|_| Error::Domain)?;
            return Ok(Tok::Num(Num::Int(value), radix.1));
        }

        if let Some(tok) = self.date_or_time()? {
            return Ok(tok);
        }

        // Plain decimal, with optional grouping, fraction and exponent.
        let (group, decimal) = if self.comma_decimal {
            ('.', ',')
        } else {
            (',', '.')
        };
        let mut text = String::with_capacity(16);
        loop {
            let run = self.digits(10);
            text.push_str(run);
            // Grouping separator: only outside parentheses (where `,` separates arguments),
            // only after at most three digits per group, and only before exactly three digits.
            if self.peek() == Some(group)
                && self.depth <= 0
                && (1..=3).contains(&run.len())
                && self.digits_ahead(1, 3)
            {
                self.bump();
                continue;
            }
            break;
        }
        let mut is_float = false;
        let comma_decimal = self.comma_decimal;
        if self
            .peek()
            .is_some_and(|c| c == decimal || (comma_decimal && c == '.'))
            && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())
        {
            self.bump();
            text.push('.');
            text.push_str(self.digits(10));
            is_float = true;
        }
        let mut radix = Radix::Dec;
        if matches!(self.peek(), Some('e' | 'E')) {
            let sign = matches!(self.peek_at(1), Some('+' | '-'));
            let digit_at = if sign { 2 } else { 1 };
            if self.peek_at(digit_at).is_some_and(|d| d.is_ascii_digit()) {
                self.bump();
                text.push('e');
                if sign {
                    text.extend(self.bump());
                }
                text.push_str(self.digits(10));
                is_float = true;
                radix = Radix::Sci;
            }
        }
        if text.is_empty() || text == "." {
            return Err(Error::Syntax);
        }
        if !is_float {
            if let Some(time) = self.am_pm(&text) {
                return Ok(Tok::Time(time));
            }
            if let Ok(i) = text.parse::<i128>() {
                return Ok(Tok::Num(Num::Int(i), radix));
            }
        }
        let value: f64 = text.parse().map_err(|_| Error::Syntax)?;
        if !value.is_finite() || self.pos == start {
            return Err(Error::Domain);
        }
        Ok(Tok::Num(Num::Float(value), radix))
    }

    /// ISO dates (`2027-03-01`) and clock times (`15:30`, `3:30pm`).
    fn date_or_time(&mut self) -> Result<Option<Tok<'a>>, Error> {
        let b = self.rest().as_bytes();
        let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
        let num = |from: usize, to: usize| -> i16 {
            b[from..to]
                .iter()
                .fold(0i16, |acc, d| acc * 10 + i16::from(d - b'0'))
        };
        if (0..4).all(digit)
            && b.get(4) == Some(&b'-')
            && digit(5)
            && digit(6)
            && b.get(7) == Some(&b'-')
            && digit(8)
            && digit(9)
            && !digit(10)
        {
            let date = Date::new(
                num(0, 4),
                i8::try_from(num(5, 7)).unwrap_or(0),
                i8::try_from(num(8, 10)).unwrap_or(0),
            )
            .map_err(|_| Error::Domain)?;
            self.pos += 10;
            return Ok(Some(Tok::Date(date)));
        }
        let hour_len = if digit(0) && digit(1) { 2 } else { 1 };
        if digit(0)
            && b.get(hour_len) == Some(&b':')
            && digit(hour_len + 1)
            && digit(hour_len + 2)
            && !digit(hour_len + 3)
        {
            let hour = num(0, hour_len);
            let minute = num(hour_len + 1, hour_len + 3);
            let mut len = hour_len + 3;
            let mut second = 0;
            if b.get(len) == Some(&b':') && digit(len + 1) && digit(len + 2) && !digit(len + 3) {
                second = num(len + 1, len + 3);
                len += 3;
            }
            self.pos += len;
            let mut hour = i8::try_from(hour).map_err(|_| Error::Domain)?;
            if let Some(pm) = self.meridiem() {
                if !(1..=12).contains(&hour) {
                    return Err(Error::Domain);
                }
                hour = hour % 12 + if pm { 12 } else { 0 };
            }
            let time = Time::new(
                hour,
                i8::try_from(minute).unwrap_or(-1),
                i8::try_from(second).unwrap_or(-1),
                0,
            )
            .map_err(|_| Error::Domain)?;
            return Ok(Some(Tok::Time(time)));
        }
        Ok(None)
    }

    /// `3pm`, `11 am`.
    fn am_pm(&mut self, digits: &str) -> Option<Time> {
        let hour: i8 = digits.parse().ok()?;
        if !(1..=12).contains(&hour) {
            return None;
        }
        let pm = self.meridiem()?;
        Time::new(hour % 12 + if pm { 12 } else { 0 }, 0, 0, 0).ok()
    }

    /// Consumes `am`/`pm` (optionally after one space, optionally dotted) and returns whether
    /// it was `pm`.
    fn meridiem(&mut self) -> Option<bool> {
        let rest = self.rest();
        let (skip, rest) = match rest.strip_prefix(' ') {
            Some(r) => (1, r),
            None => (0, rest),
        };
        let lower: String = rest
            .chars()
            .take(4)
            .collect::<String>()
            .to_ascii_lowercase();
        for (form, pm) in [("a.m.", false), ("p.m.", true), ("am", false), ("pm", true)] {
            if lower.starts_with(form) {
                let after = rest.get(form.len()..).unwrap_or("");
                if after.chars().next().is_some_and(char::is_alphanumeric) {
                    return None;
                }
                self.pos += skip + form.len();
                return Some(pm);
            }
        }
        None
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '_' | '°' | 'º' | '℃' | '℉')
}

#[cfg(test)]
mod tests {
    use super::Tok::{Cur, Ident, Op, Sup};
    use super::*;

    fn lex(s: &str) -> Vec<Tok<'_>> {
        Lexer::tokenize(s, false).unwrap_or_else(|e| panic!("{s}: {e:?}"))
    }

    fn int(i: i128) -> Tok<'static> {
        Tok::Num(Num::Int(i), Radix::Dec)
    }

    fn float(f: f64) -> Tok<'static> {
        Tok::Num(Num::Float(f), Radix::Dec)
    }

    #[test]
    fn numbers() {
        assert_eq!(lex("42"), [int(42)]);
        assert_eq!(lex("1,234,567"), [int(1_234_567)]);
        assert_eq!(lex("1,234.5"), [float(1234.5)]);
        assert_eq!(lex(".5"), [float(0.5)]);
        assert_eq!(lex("1e3"), [Tok::Num(Num::Float(1000.0), Radix::Sci)]);
        assert_eq!(lex("2.5E-3"), [Tok::Num(Num::Float(0.0025), Radix::Sci)]);
        assert_eq!(lex("0xff"), [Tok::Num(Num::Int(255), Radix::Hex)]);
        assert_eq!(lex("0b1010"), [Tok::Num(Num::Int(10), Radix::Bin)]);
        assert_eq!(lex("0o17"), [Tok::Num(Num::Int(15), Radix::Oct)]);
        assert_eq!(lex("0xFF_FF"), [Tok::Num(Num::Int(65535), Radix::Hex)]);
        assert_eq!(lex("2em"), [int(2), Ident("em")]);
        assert_eq!(lex("2e"), [int(2), Ident("e")]);
    }

    #[test]
    fn commas_inside_parentheses_separate_arguments() {
        assert_eq!(
            lex("max(1,200)"),
            [Ident("max"), Op('('), int(1), Op(','), int(200), Op(')')]
        );
        assert_eq!(lex("1,23"), [int(1), Op(','), int(23)]);
    }

    #[test]
    fn decimal_comma() {
        let lex = |s| Lexer::tokenize(s, true).unwrap_or_default();
        assert_eq!(lex("1,5"), [float(1.5)]);
        assert_eq!(lex("1.234,5"), [float(1234.5)]);
        assert_eq!(lex("1.5"), [float(1.5)]);
        assert_eq!(
            lex("max(1,5; 2)"),
            [Ident("max"), Op('('), float(1.5), Op(';'), int(2), Op(')')]
        );
    }

    #[test]
    fn operators() {
        assert_eq!(lex("2**3"), [int(2), Op('^'), int(3)]);
        assert_eq!(lex("3x4"), [int(3), Op('*'), int(4)]);
        assert_eq!(lex("3 x 4"), [int(3), Ident("x"), int(4)]);
        assert_eq!(lex("6÷2×3"), [int(6), Op('/'), int(2), Op('*'), int(3)]);
        assert_eq!(lex("5−3"), [int(5), Op('-'), int(3)]);
        assert_eq!(lex("√16"), [Ident("sqrt"), int(16)]);
        assert_eq!(lex("m²"), [Ident("m"), Sup(2)]);
        assert_eq!(lex("2+2="), [int(2), Op('+'), int(2)]);
        assert_eq!(lex("a -> b"), [Ident("a"), Op('→'), Ident("b")]);
        assert!(Lexer::tokenize("2 = 3", false).is_err());
    }

    #[test]
    fn idents_and_symbols() {
        assert_eq!(lex("30°"), [int(30), Ident("°")]);
        assert_eq!(lex("100°C"), [int(100), Ident("°C")]);
        assert_eq!(
            lex("€50"),
            [Cur(CurrencyCode::new("EUR").expect("code")), int(50)]
        );
        assert_eq!(
            lex("R$5"),
            [Cur(CurrencyCode::new("BRL").expect("code")), int(5)]
        );
        assert_eq!(lex("new year's"), [Ident("new"), Ident("year's")]);
        assert_eq!(lex("5'10\""), [int(5), Op('\''), int(10), Op('"')]);
        assert!(Lexer::tokenize("2 @ 3", false).is_err());
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(lex("2027-03-01"), [Tok::Date(Date::constant(2027, 3, 1))]);
        assert_eq!(lex("15:30"), [Tok::Time(Time::constant(15, 30, 0, 0))]);
        assert_eq!(lex("3pm"), [Tok::Time(Time::constant(15, 0, 0, 0))]);
        assert_eq!(lex("12 am"), [Tok::Time(Time::constant(0, 0, 0, 0))]);
        assert_eq!(lex("3:30 p.m."), [Tok::Time(Time::constant(15, 30, 0, 0))]);
        assert_eq!(lex("3 pmx"), [int(3), Ident("pmx")]);
        assert!(Lexer::tokenize("25:00", false).is_err());
        assert!(Lexer::tokenize("2027-13-01", false).is_err());
    }
}
