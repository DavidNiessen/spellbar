//! Turning evaluated values and conversion targets into [`Answer`]s.

use crate::datetime;
use crate::eval::{Ctx, Lit, Qty, R, Term, Value, finite};
use crate::format::{self, MATH_DIGITS, NumberFormat, UNIT_DIGITS};
use crate::lexer::Radix;
use crate::num::Num;
use crate::parser::{Expr, Query, Target};
use crate::rates::CurrencyCode;
use crate::units::{self, Hint, Interp, TIME};
use crate::{Answer, AnswerKind, Error};

/// Builds the answer for a parsed query. `Ok(None)` means the input is a bare value, not a
/// calculation, and should not produce an answer.
pub(crate) fn build(ctx: &mut Ctx<'_>, q: &Query<'_>, fmt: NumberFormat) -> R<Option<Answer>> {
    let term = ctx.eval(&q.expr)?;
    if let Some(target) = &q.target {
        return convert(ctx, q, term, target, fmt).map(Some);
    }
    if let Expr::Num(n, radix) = &q.expr {
        return Ok(match radix {
            Radix::Hex | Radix::Bin | Radix::Oct => {
                let int = n.as_int().ok_or(Error::Domain)?;
                Some(Answer {
                    display: fmt.num(*n, MATH_DIGITS),
                    raw: fmt.plain().num(*n, MATH_DIGITS),
                    kind: AnswerKind::Base,
                    explanation: Some(format!(
                        "{} = {}",
                        format::radix(int, radix_base(*radix), true),
                        fmt.num(*n, MATH_DIGITS)
                    )),
                })
            }
            Radix::Sci => Some(math(ctx, *n, fmt)),
            Radix::Dec => None,
        });
    }
    if ctx.ops == 0 {
        return Ok(None);
    }
    plain(ctx, term.val, fmt).map(Some)
}

fn radix_base(radix: Radix) -> u32 {
    match radix {
        Radix::Hex => 16,
        Radix::Bin => 2,
        Radix::Oct => 8,
        Radix::Dec | Radix::Sci => 10,
    }
}

fn math(ctx: &Ctx<'_>, n: Num, fmt: NumberFormat) -> Answer {
    Answer {
        display: fmt.num(n, MATH_DIGITS),
        raw: fmt.plain().num(n, MATH_DIGITS),
        kind: if ctx.percent {
            AnswerKind::Percentage
        } else {
            AnswerKind::Math
        },
        explanation: None,
    }
}

/// An answer for a value with no conversion target.
fn plain(ctx: &Ctx<'_>, val: Value, fmt: NumberFormat) -> R<Answer> {
    let clock = ctx.settings.clock_format;
    Ok(match val {
        Value::Num(n) => math(ctx, n, fmt),
        Value::Pct(p) => Answer {
            display: format!("{}%", fmt.float(p, MATH_DIGITS)),
            raw: format!("{}%", fmt.plain().float(p, MATH_DIGITS)),
            kind: AnswerKind::Percentage,
            explanation: None,
        },
        Value::Qty(q) if q.dim == TIME => Answer {
            display: datetime::format_duration(q.si, fmt),
            raw: datetime::format_duration(q.si, fmt.plain()),
            kind: AnswerKind::Duration,
            explanation: None,
        },
        Value::Qty(q) => {
            let hint = display_hint(&q);
            let v = finite(hint.si_to_unit(q.si, ctx.settings.css_root_font_size))?;
            Answer {
                display: with_unit(&fmt.float(v, UNIT_DIGITS), &hint.symbol()),
                raw: fmt.plain().float(v, MATH_DIGITS),
                kind: AnswerKind::Unit,
                explanation: None,
            }
        }
        Value::Money(amount, code) => Answer {
            display: format!("{} {code}", money(amount, code, fmt)),
            raw: money(amount, code, fmt.plain()),
            kind: AnswerKind::Currency,
            explanation: None,
        },
        Value::Date(d) => Answer {
            display: datetime::format_date(d),
            raw: d.to_string(),
            kind: AnswerKind::Date,
            explanation: None,
        },
        Value::Time(t) => Answer {
            display: datetime::format_time(t, clock),
            raw: datetime::format_time(t, clock),
            kind: AnswerKind::Time,
            explanation: None,
        },
        Value::Instant(z) => datetime::instant_answer(&z, clock, None),
    })
}

/// `5 km`, but `90°`.
fn with_unit(value: &str, symbol: &str) -> String {
    if symbol == "°" {
        format!("{value}°")
    } else {
        format!("{value} {symbol}")
    }
}

fn display_hint(q: &Qty) -> Hint {
    if q.hint.is_empty() {
        units::default_hint(q.dim)
    } else {
        q.hint
    }
}

/// Money with the currency's minor digits, or four significant digits below one unit.
fn money(amount: f64, code: CurrencyCode, fmt: NumberFormat) -> String {
    if amount == 0.0 || amount.abs() >= 1.0 {
        fmt.fixed(amount, code.minor_digits())
    } else {
        fmt.float(amount, 4)
    }
}

fn convert(
    ctx: &mut Ctx<'_>,
    q: &Query<'_>,
    term: Term,
    target: &Target<'_>,
    fmt: NumberFormat,
) -> R<Answer> {
    ctx.ops += 1;
    // `km to mi` converts nothing.
    if term.lit == Lit::Unit {
        return Err(Error::Syntax);
    }
    if let Expr::Ident(word) = &target.expr
        && let Some(answer) = special_target(ctx, q, &term, &word.to_lowercase(), fmt)
    {
        return answer;
    }
    ctx.in_target = true;
    let leaves = flatten(&target.expr);
    if leaves.len() > 1 {
        return composite(ctx, &term, &leaves, fmt);
    }
    let goal = ctx.eval(&target.expr)?;
    if goal.lit != Lit::Unit {
        return Err(Error::Syntax);
    }
    let rem = ctx.settings.css_root_font_size;
    match (term.val, goal.val) {
        (Value::Qty(src), Value::Qty(dst)) if src.dim == dst.dim => {
            unit_answer(&src, &dst.hint, rem, fmt)
        }
        // `10 in cm`: a plain number before `in` and a length after it means inches.
        (Value::Num(n), Value::Qty(dst)) if target.keyword.eq_ignore_ascii_case("in") => {
            let (inch, _) = units::lookup("in", Interp::default()).ok_or(Error::Unknown)?;
            let src_hint = Hint::single(inch, 1);
            if inch.def().dim != dst.dim {
                return Err(Error::Dimension);
            }
            let src = Qty {
                si: src_hint.unit_to_si(n.to_f64(), rem),
                dim: dst.dim,
                hint: src_hint,
            };
            unit_answer(&src, &dst.hint, rem, fmt)
        }
        (Value::Money(amount, from), Value::Money(_, to)) => {
            let converted = ctx.convert_money(amount, from, to)?;
            let rate = ctx.convert_money(1.0, from, to)?;
            Ok(Answer {
                display: format!("{} {to}", money(converted, to, fmt)),
                raw: money(converted, to, fmt.plain()),
                kind: AnswerKind::Currency,
                explanation: Some(format!(
                    "{} {from} = {} {to} · 1 {from} = {} {to}",
                    money(amount, from, fmt),
                    money(converted, to, fmt),
                    fmt.float(rate, 6)
                )),
            })
        }
        _ => Err(Error::Dimension),
    }
}

fn unit_answer(src: &Qty, dst: &Hint, rem: f64, fmt: NumberFormat) -> R<Answer> {
    let v = finite(dst.si_to_unit(src.si, rem))?;
    let src_hint = display_hint(src);
    let src_v = src_hint.si_to_unit(src.si, rem);
    let shown = fmt.float(v, UNIT_DIGITS);
    let src_shown = fmt.float(src_v, UNIT_DIGITS);
    // `2h 30m to minutes` has no useful "150 minutes = 150 minutes".
    let explanation = (src_hint != *dst).then(|| {
        format!(
            "{src_shown} {} = {shown} {}",
            src_hint.name(src_shown != "1"),
            dst.name(shown != "1")
        )
    });
    Ok(Answer {
        display: with_unit(&shown, &dst.symbol()),
        raw: fmt.plain().float(v, MATH_DIGITS),
        kind: if src.dim == TIME {
            AnswerKind::Duration
        } else {
            AnswerKind::Unit
        },
        explanation,
    })
}

/// Splits a target such as `ft in` or `hours and minutes` into its units.
fn flatten<'e, 'a>(expr: &'e Expr<'a>) -> Vec<&'e Expr<'a>> {
    match expr {
        Expr::Juxt(a, b) => {
            let mut out = flatten(a);
            out.extend(flatten(b));
            out
        }
        other => vec![other],
    }
}

/// `180 cm to ft in` → `5 ft 10.8661 in`.
fn composite(ctx: &mut Ctx<'_>, term: &Term, leaves: &[&Expr<'_>], fmt: NumberFormat) -> R<Answer> {
    let Value::Qty(src) = term.val else {
        return Err(Error::Dimension);
    };
    let mut hints = Vec::with_capacity(leaves.len());
    for leaf in leaves {
        match ctx.eval(leaf)? {
            Term {
                val: Value::Qty(u),
                lit: Lit::Unit,
            } if u.dim == src.dim && u.hint.affine().is_none() => {
                hints.push(u.hint);
            }
            _ => return Err(Error::Dimension),
        }
    }
    let rem = ctx.settings.css_root_font_size;
    let sign = if src.si < 0.0 { "-" } else { "" };
    let mut remaining = src.si.abs();
    let mut parts = Vec::with_capacity(hints.len());
    let mut raw_parts = Vec::with_capacity(hints.len());
    for (i, hint) in hints.iter().enumerate() {
        let amount = finite(hint.si_to_unit(remaining, rem))?;
        if i + 1 < hints.len() {
            // Absorb rounding error so 6 ft is not 5 ft 12 in.
            let whole = (amount + 1e-9).floor();
            remaining = (remaining - hint.unit_to_si(whole, rem)).max(0.0);
            parts.push(format!(
                "{} {}",
                fmt.num(Num::Int(whole as i128), MATH_DIGITS),
                hint.symbol()
            ));
            raw_parts.push(format!(
                "{} {}",
                fmt.plain().num(Num::Int(whole as i128), MATH_DIGITS),
                hint.symbol()
            ));
        } else {
            parts.push(format!(
                "{} {}",
                fmt.float(amount, UNIT_DIGITS),
                hint.symbol()
            ));
            raw_parts.push(format!(
                "{} {}",
                fmt.plain().float(amount, UNIT_DIGITS),
                hint.symbol()
            ));
        }
    }
    let src_hint = display_hint(&src);
    let src_shown = fmt.float(src_hint.si_to_unit(src.si, rem), UNIT_DIGITS);
    let display = format!("{sign}{}", parts.join(" "));
    Ok(Answer {
        explanation: Some(format!(
            "{src_shown} {} = {display}",
            src_hint.name(src_shown != "1")
        )),
        raw: format!("{sign}{}", raw_parts.join(" ")),
        display,
        kind: if src.dim == TIME {
            AnswerKind::Duration
        } else {
            AnswerKind::Unit
        },
    })
}

/// Targets that are formats rather than units: bases, scientific notation, fractions, Unix
/// time, dates and time zones.
fn special_target(
    ctx: &mut Ctx<'_>,
    q: &Query<'_>,
    term: &Term,
    word: &str,
    fmt: NumberFormat,
) -> Option<R<Answer>> {
    let clock = ctx.settings.clock_format;
    let base = match word {
        "hex" | "hexadecimal" => Some(16),
        "bin" | "binary" => Some(2),
        "oct" | "octal" => Some(8),
        "dec" | "decimal" => Some(10),
        _ => None,
    };
    if let Some(base) = base {
        return Some(base_answer(q, &term.val, base, fmt));
    }
    match (word, &term.val) {
        ("sci" | "scientific" | "exponential", Value::Num(n)) => {
            let v = n.to_f64();
            Some(Ok(Answer {
                display: fmt.scientific(v, MATH_DIGITS),
                raw: fmt.plain().scientific(v, MATH_DIGITS),
                kind: AnswerKind::Math,
                explanation: None,
            }))
        }
        ("frac" | "fraction" | "fractions", Value::Num(n)) => Some(fraction(*n, fmt)),
        (
            "unix" | "timestamp" | "epoch",
            v @ (Value::Instant(_) | Value::Date(_) | Value::Time(_)),
        ) => Some(ctx.instant(v.clone()).map(|z| {
            let secs = z.timestamp().as_second().to_string();
            Answer {
                display: secs.clone(),
                raw: secs,
                kind: AnswerKind::Time,
                explanation: Some(format!(
                    "Unix time of {}",
                    datetime::format_instant(&z, clock)
                )),
            }
        })),
        ("date" | "time" | "datetime", Value::Num(n)) => {
            let z = datetime::from_unix(n.to_f64(), ctx.now().time_zone());
            Some(z.map(|z| {
                datetime::instant_answer(&z, clock, Some(format!("UTC {}", z.timestamp())))
            }))
        }
        (_, v @ (Value::Instant(_) | Value::Time(_) | Value::Date(_))) => {
            let zone = datetime::zone(word, ctx.now().time_zone())?;
            Some(ctx.instant(v.clone()).map(|z| {
                let there = z.with_time_zone(zone.tz.clone());
                datetime::instant_answer(&there, clock, Some(zone.label))
            }))
        }
        _ => None,
    }
}

fn base_answer(q: &Query<'_>, val: &Value, base: u32, fmt: NumberFormat) -> R<Answer> {
    let Value::Num(n) = val else {
        return Err(Error::Dimension);
    };
    let int = n.as_int().ok_or(Error::Domain)?;
    let source = match &q.expr {
        Expr::Num(_, radix @ (Radix::Hex | Radix::Bin | Radix::Oct)) => {
            format::radix(int, radix_base(*radix), true)
        }
        _ => fmt.num(Num::Int(int), MATH_DIGITS),
    };
    let (display, raw) = if base == 10 {
        (
            fmt.num(Num::Int(int), MATH_DIGITS),
            fmt.plain().num(Num::Int(int), MATH_DIGITS),
        )
    } else {
        (
            format::radix(int, base, true),
            format::radix(int, base, false),
        )
    };
    Ok(Answer {
        explanation: Some(format!("{source} = {display}")),
        display,
        raw,
        kind: AnswerKind::Base,
    })
}

/// Best rational approximation with a denominator up to one million.
fn fraction(n: Num, fmt: NumberFormat) -> R<Answer> {
    let x = n.to_f64();
    let (mut h0, mut h1, mut k0, mut k1) = (0i128, 1i128, 1i128, 0i128);
    let mut rest = x.abs();
    let mut found = None;
    for _ in 0..64 {
        let a = rest.floor();
        if a > 1e15 {
            break;
        }
        let a = a as i128;
        let (h2, k2) = (
            a.checked_mul(h1).and_then(|v| v.checked_add(h0)),
            a.checked_mul(k1).and_then(|v| v.checked_add(k0)),
        );
        let (Some(h2), Some(k2)) = (h2, k2) else {
            break;
        };
        if k2 > 1_000_000 {
            break;
        }
        (h0, h1, k0, k1) = (h1, h2, k1, k2);
        if ((h1 as f64 / k1 as f64) - x.abs()).abs() <= 1e-9 * x.abs().max(1e-300) {
            found = Some((h1, k1));
            break;
        }
        let frac = rest - rest.floor();
        if frac < 1e-15 {
            found = Some((h1, k1));
            break;
        }
        rest = 1.0 / frac;
    }
    let (num, den) = found.ok_or(Error::Domain)?;
    let sign = if x < 0.0 { "-" } else { "" };
    let text = if den == 1 {
        format!("{sign}{num}")
    } else {
        format!("{sign}{num}/{den}")
    };
    Ok(Answer {
        display: text.clone(),
        raw: text.clone(),
        kind: AnswerKind::Math,
        explanation: Some(format!("{} = {text}", fmt.num(n, MATH_DIGITS))),
    })
}
