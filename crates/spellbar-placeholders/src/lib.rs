//! Dynamic placeholders for Spellbar's snippets, quicklinks and AI commands (feature SNIP-2).
//!
//! A [`Template`] is text with placeholders such as `{clipboard}` or
//! `{date format="yyyy-MM-dd" offset=+1d}`. [`Template::parse`] never fails: problems become
//! [`Diagnostic`]s for editors, and malformed placeholders render exactly as written.
//! [`Template::render`] fills the placeholders in through a [`Context`] the app provides
//! (clock, clipboard, selection, snippets, calculator, randomness) and the [`Arguments`] the
//! user typed. The engine itself does no I/O and reads no global state.
//!
//! ```
//! use spellbar_placeholders::{Arguments, Context, Template, jiff::ZonedDateTime};
//!
//! struct App;
//!
//! impl Context for App {
//!     fn now(&self) -> ZonedDateTime {
//!         "2026-12-11T09:30:00+01:00[Europe/Berlin]".parse().expect("a valid time")
//!     }
//!     fn clipboard(&self, offset: usize) -> Option<String> {
//!         (offset == 0).then(|| "  order 1234 ".to_owned())
//!     }
//!     fn selection(&self) -> Option<String> { None }
//!     fn snippet(&self, name: &str) -> Option<String> {
//!         (name == "sig").then(|| "Best,\n{argument name=sender}".to_owned())
//!     }
//!     fn calculate(&self, expression: &str) -> Option<String> {
//!         (expression == "6 * 7").then(|| "42".to_owned())
//!     }
//!     fn random_u64(&self) -> u64 { 4 }
//! }
//!
//! let template = Template::parse(
//!     "Hi {argument name=to},\nre {clipboard | trim} from {date format=iso}: {cursor}\n\n\
//!      {snippet name=sig}",
//! );
//! assert!(template.diagnostics().is_empty());
//! let arguments = Arguments::new().with("to", "Ada").with("sender", "Grace");
//! let rendered = template.render(&App, &arguments)?;
//! assert_eq!(rendered.text, "Hi Ada,\nre order 1234 from 2026-12-11: \n\nBest,\nGrace");
//! assert_eq!(rendered.cursor, Some(39)); // characters before the caret
//!
//! // Quicklinks percent-encode every value.
//! let link = Template::parse("https://example.com/search?q={argument}&n={calculator expression=\"6 * 7\"}");
//! let url = link.render_url(&App, &Arguments::new().with(1, "rust & jiff"))?;
//! assert_eq!(url.text, "https://example.com/search?q=rust%20%26%20jiff&n=42");
//!
//! // Code is left alone.
//! let code = "if (x) { return {a: 1}; }";
//! assert_eq!(Template::parse(code).render(&App, &Arguments::new())?.text, code);
//! # Ok::<(), spellbar_placeholders::RenderError>(())
//! ```
//!
//! # Syntax
//!
//! A placeholder is a known name in braces, optionally followed by options and then by
//! modifiers: `{name}`, `{name key=value key2="quoted value"}`,
//! `{name key=value | modifier | modifier}`.
//!
//! - The name follows `{` directly and is followed by `}`, a space, a tab or `|`. Names are
//!   lower case. Anything else in braces stays as it is, so code (`{ date }`, `{date: 1}`,
//!   `function() { return 1; }`), JSON and unknown names are never touched.
//! - Option values are bare (no spaces, `|`, `{`, `}` or `"`) or in double quotes, where `\"` is a
//!   quote and `\\` a backslash; other backslashes are kept as they are.
//! - A placeholder ends on its line: a line break before the closing `}` makes it malformed.
//! - A malformed known placeholder (unknown option, bad value, unknown modifier, missing `}`)
//!   is reported in [`Template::diagnostics`] and renders verbatim.
//! - `\{` in front of a known placeholder writes it literally: `\{date}` renders `{date}`.
//!   Backslashes before such a brace pair up, so `\\{date}` renders a backslash and the date,
//!   and `C:\Users\\{argument}` puts the argument after `C:\Users\`. Backslashes anywhere else
//!   are plain text. [`escape`] makes any text render unchanged.
//!
//! | Placeholder | Options | Inserts |
//! |---|---|---|
//! | `{clipboard}` | `offset=N` | Clipboard text; `offset=1` is the entry before the current one |
//! | `{selection}` | | Text selected in the frontmost app |
//! | `{date}` | `format`, `offset` | The date; default `MMM d, y` (`Dec 11, 2026`) |
//! | `{time}` | `format`, `offset` | The time; default `h:mm a` (`9:30 AM`) |
//! | `{datetime}` | `format`, `offset` | Both; default `MMM d, y, h:mm a` |
//! | `{day}` | `format`, `offset` | The weekday; default `EEEE` (`Friday`) |
//! | `{uuid}` | | A random version 4 UUID, lower case |
//! | `{random}` | `min`, `max` or `from="a,b,c"` | A whole number from `min` (default 1) to `max` (default 100), inclusive, or one of the comma-separated `from` entries |
//! | `{cursor}` | | Nothing; marks where the caret goes ([`Rendered::cursor`]) |
//! | `{argument}` | `name`, `default`, `options="a,b"` | A value the user is asked for ([`Template::arguments`]) |
//! | `{snippet}` | `name` (required) | Another snippet's text, itself expanded |
//! | `{calculator}` | `expression` (required) | The calculator's result for `expression` |
//!
//! ## Dates and times
//!
//! `format` is a named style or a pattern. Styles, in English for now:
//!
//! | Style | `{date}` | `{time}` | `{datetime}` | `{day}` |
//! |---|---|---|---|---|
//! | `short` | `12/11/26` | `9:30 AM` | `12/11/26, 9:30 AM` | `Fri` |
//! | `medium` | `Dec 11, 2026` | `9:30:00 AM` | `Dec 11, 2026, 9:30:00 AM` | `Fri` |
//! | `long` | `December 11, 2026` | `9:30:00 AM CET` | `December 11, 2026, 9:30:00 AM CET` | `Friday` |
//! | `full` | `Friday, December 11, 2026` | `9:30:00 AM GMT+01:00` | both `full` forms | `Friday` |
//! | `iso` | `2026-12-11` | `09:30:00` | `2026-12-11T09:30:00+01:00` | `5` (Monday is 1) |
//!
//! Patterns use Unicode date field symbols; other ASCII letters are rejected, so write
//! literal words in single quotes (`'at'`), and `''` for a single quote:
//!
//! | Symbol | Meaning | Example |
//! |---|---|---|
//! | `y`, `yyy`, `yyyy` / `yy` | Year, padded / last two digits | `2026`, `0044` / `26` |
//! | `M`, `MM` / `MMM`, `MMMM`, `MMMMM` | Month number / name | `3`, `03` / `Mar`, `March`, `M` |
//! | `d`, `dd` / `D` to `DDD` | Day of month / day of year | `5`, `05` / `64`, `064` |
//! | `E` to `EEE`, `EEEE`, `EEEEE` / `e` | Weekday name / ISO number | `Thu`, `Thursday`, `T` / `4` |
//! | `H`, `HH` / `h`, `hh` / `a` | Hour 0-23 / hour 1-12 / AM or PM | `9`, `09` / `9` / `AM` |
//! | `m`, `mm` / `s`, `ss` / `S` to `SSSSSSSSS` | Minute / second / fraction of a second | `07` / `03` / `012` |
//! | `Z` / `ZZZZ` / `ZZZZZ` | UTC offset | `+0100` / `GMT+01:00` / `+01:00` or `Z` |
//! | `x`, `xx`, `xxx` (`X`... writes `Z` for UTC) | UTC offset | `+01`, `+0100`, `+01:00` |
//! | `z` / `VV` | Time zone abbreviation / name | `CET` / `Europe/Berlin` |
//!
//! `offset` shifts the time before formatting: `+3d`, `-2w`, `+1M`, `+1y 2h`, `-30m`. Units
//! are `y`, `M` (month), `w`, `d`, `h`, `m` (minute) and `s`, or words such as `days`. A sign
//! holds for the following terms until the next one (`-1d 2h` is 26 hours back). The shift is
//! calendar-aware: months first, clamped to the end of shorter months (January 31 `+1M` is
//! the last day of February), then days, which keep the wall-clock time across daylight
//! saving changes (`+1d` is the same time tomorrow, `+24h` may not be), then exact hours,
//! minutes and seconds.
//!
//! ## Arguments
//!
//! Every `{argument name="x"}` with the same name is one question; the first one sets its
//! `default` and `options` (later ones that differ get a warning). Each `{argument}` without
//! a name is its own question, numbered 1, 2, ... in order of appearance
//! ([`ArgumentId::Positional`]). Without a value and without a default, rendering fails with
//! [`RenderError::MissingArgument`]; with `options`, the value must be one of them.
//!
//! ## Snippets and calculations
//!
//! `{snippet name="sig"}` inserts the snippet's text from [`Context::snippet`], with its own
//! placeholders filled in from the same context and arguments. Loops, nesting deeper than 16
//! levels and more than 1000 inserted snippets are errors. Without modifiers, a snippet's
//! `{cursor}` counts as if its text were written in place; with modifiers it is ignored.
//! [`Template::resolve_snippets`] inlines snippets ahead of time, so that
//! [`Template::arguments`] and [`Template::needs`] include theirs.
//!
//! `{calculator expression="..."}` passes the expression to [`Context::calculate`]. The
//! expression is itself a template, so it can use other placeholders, for example
//! `{calculator expression="{argument name=amount} usd in eur"}` (a quote inside it is
//! written `\"`). `{cursor}` is not allowed there.
//!
//! ## Modifiers
//!
//! Modifiers apply left to right to the placeholder's value:
//!
//! | Modifier | Effect |
//! |---|---|
//! | `uppercase`, `lowercase` | Changes the case of every letter |
//! | `capitalize` | Upper-cases the first letter of each word, leaves the rest alone |
//! | `trim` | Removes whitespace at both ends |
//! | `percent-encode` | Encodes everything but `A-Z a-z 0-9 - . _ ~` as `%XX` |
//! | `json-stringify` | Escapes for use inside a JSON string literal (without the quotes) |
//! | `raw` | Nothing; turns off the automatic encoding of [`Template::render_url`] |
//!
//! ## URLs
//!
//! [`Template::render_url`] renders a quicklink: every top-level placeholder's value is
//! percent-encoded after its modifiers, unless they include `percent-encode` (no double
//! encoding) or `raw` (for inserting a whole URL, as in `{clipboard | raw}`). Text written
//! in the template itself is never encoded.

#![warn(missing_docs)]

mod argument;
mod context;
mod date;
mod diagnostic;
mod modifier;
mod parse;
mod render;

use std::collections::HashSet;

pub use jiff;

pub use argument::{ArgumentId, ArgumentSpec, Arguments};
pub use context::Context;
pub use diagnostic::{Diagnostic, Severity};
pub use render::{RenderError, Rendered};

use parse::{Kind, Segment};
use render::{Renderer, Resolver};

/// Escapes `text` so that a template made from it renders exactly `text`, for example when
/// the user saves copied text as a snippet. Only braces that start a known placeholder get a
/// backslash (and backslashes right before them are doubled), so code stays readable.
///
/// ```
/// use spellbar_placeholders::{Template, escape};
///
/// assert_eq!(escape(r"{date} \{uuid} { date }"), r"\{date} \\\{uuid} { date }");
/// assert!(Template::parse(&escape("{clipboard | trim}")).is_static());
/// ```
pub fn escape(text: &str) -> String {
    parse::escape(text)
}

/// A parsed template, ready to render any number of times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    segments: Vec<Segment>,
    diagnostics: Vec<Diagnostic>,
}

/// What rendering a template will ask its [`Context`] and the user for, so callers can skip
/// work that isn't needed, from [`Template::needs`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent answers, one per kind of input"
)]
pub struct Needs {
    /// The largest clipboard offset used (`Some(0)`: only the current clipboard), `None` when
    /// the clipboard isn't used.
    pub clipboard: Option<usize>,
    /// Whether `{selection}` is used.
    pub selection: bool,
    /// Whether a date or time placeholder is used.
    pub clock: bool,
    /// Whether `{random}` or `{uuid}` is used.
    pub random: bool,
    /// Whether there are arguments to ask for.
    pub arguments: bool,
    /// Whether there is a `{cursor}`.
    pub cursor: bool,
    /// Whether other snippets are inserted. Their own needs are only known after
    /// [`Template::resolve_snippets`].
    pub snippets: bool,
    /// Whether the calculator is used.
    pub calculator: bool,
}

impl Template {
    /// Parses `source`. Never fails: problems are collected in [`Template::diagnostics`].
    pub fn parse(source: &str) -> Self {
        let (segments, diagnostics) = parse::parse(source);
        Self {
            segments,
            diagnostics,
        }
    }

    /// Problems in the source, sorted by position.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Whether any diagnostic is an [`Severity::Error`], meaning some placeholder will render
    /// verbatim.
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }

    /// The questions to ask before rendering, in order of first appearance.
    pub fn arguments(&self) -> Vec<ArgumentSpec> {
        let mut specs = Vec::new();
        let mut named = HashSet::new();
        let mut positional = 0;
        parse::walk(&self.segments, &mut |placeholder| {
            let Kind::Argument(decl) = &placeholder.kind else {
                return;
            };
            let id = match &decl.name {
                Some(name) if named.insert(name) => ArgumentId::Named(name.clone()),
                Some(_) => return,
                None => {
                    positional += 1;
                    ArgumentId::Positional(positional)
                }
            };
            specs.push(ArgumentSpec {
                id,
                default: decl.default.clone(),
                options: decl.options.clone(),
            });
        });
        specs
    }

    /// What rendering will need.
    pub fn needs(&self) -> Needs {
        let mut needs = Needs::default();
        parse::walk(&self.segments, &mut |placeholder| match &placeholder.kind {
            Kind::Clipboard { offset } => {
                needs.clipboard = Some(needs.clipboard.map_or(*offset, |max| max.max(*offset)));
            }
            Kind::Selection => needs.selection = true,
            Kind::Date { .. } => needs.clock = true,
            Kind::Uuid | Kind::Random(_) => needs.random = true,
            Kind::Argument(_) => needs.arguments = true,
            Kind::Cursor => needs.cursor = true,
            Kind::Snippet { .. } => needs.snippets = true,
            Kind::Calculator { .. } => needs.calculator = true,
            Kind::Inlined(_) => {}
        });
        needs
    }

    /// The template for display, with each placeholder shortened to what it stands for:
    /// `https://crates.io/search?q={argument name="Crate"}` reads
    /// `https://crates.io/search?q={Crate}`, `{clipboard | trim}` reads `{Clipboard}`, and
    /// `{cursor}` is left out. Malformed placeholders stay as written.
    ///
    /// ```
    /// use spellbar_placeholders::Template;
    ///
    /// let template = Template::parse("{date format=iso}: {argument} for {argument name=To}{cursor}");
    /// assert_eq!(template.summary(), "{Date}: {Argument 1} for {To}");
    /// ```
    pub fn summary(&self) -> String {
        let mut positions = std::collections::HashMap::new();
        let mut positional = 0;
        parse::walk(&self.segments, &mut |placeholder| {
            if let Kind::Argument(decl) = &placeholder.kind
                && decl.name.is_none()
            {
                positional += 1;
                positions.insert(placeholder.range.start, positional);
            }
        });
        let mut summary = String::new();
        for segment in &self.segments {
            match segment {
                Segment::Text(text) => summary.push_str(text),
                Segment::Placeholder(placeholder) => {
                    let label = match &placeholder.kind {
                        Kind::Cursor => continue,
                        Kind::Clipboard { offset: 0 } => "Clipboard".to_owned(),
                        Kind::Clipboard { offset } => format!("Clipboard {offset}"),
                        Kind::Selection => "Selection".to_owned(),
                        Kind::Date { .. } => "Date".to_owned(),
                        Kind::Uuid => "UUID".to_owned(),
                        Kind::Random(_) => "Random".to_owned(),
                        Kind::Argument(decl) => decl.name.clone().unwrap_or_else(|| {
                            let number = positions.get(&placeholder.range.start).unwrap_or(&0);
                            format!("Argument {number}")
                        }),
                        Kind::Snippet { name } => name.clone(),
                        Kind::Calculator { .. } => "Calculator".to_owned(),
                        Kind::Inlined(_) => "Snippet".to_owned(),
                    };
                    summary.push('{');
                    summary.push_str(&label);
                    summary.push('}');
                }
            }
        }
        summary
    }

    /// Whether the template has no placeholders, so rendering gives the same text every time
    /// and needs nothing from the [`Context`].
    pub fn is_static(&self) -> bool {
        self.segments
            .iter()
            .all(|segment| matches!(segment, Segment::Text(_)))
    }

    /// Returns the template with every `{snippet}` replaced by the named snippet's parsed text,
    /// recursively, so that [`Template::arguments`] and [`Template::needs`] cover the inserted
    /// snippets too. `lookup` returns a snippet's text by name. Diagnostics stay those of this
    /// template's own source.
    pub fn resolve_snippets(
        &self,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, RenderError> {
        let segments = Resolver::default().inline(&self.segments, &lookup)?;
        Ok(Self {
            segments,
            diagnostics: self.diagnostics.clone(),
        })
    }

    /// Renders the template as plain text, for snippets and AI commands.
    pub fn render(
        &self,
        context: &dyn Context,
        arguments: &Arguments,
    ) -> Result<Rendered, RenderError> {
        Renderer::new(context, arguments, false).render(&self.segments)
    }

    /// Renders the template as a URL, for quicklinks: like [`Template::render`], but every
    /// placeholder's value is percent-encoded unless its modifiers include `percent-encode`
    /// or `raw`. Text written in the template itself is left as it is.
    pub fn render_url(
        &self,
        context: &dyn Context,
        arguments: &Arguments,
    ) -> Result<Rendered, RenderError> {
        Renderer::new(context, arguments, true).render(&self.segments)
    }
}
