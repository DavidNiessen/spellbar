//! Turns parsed segments into text.

use std::collections::HashMap;
use std::error::Error;
use std::fmt::{self, Write as _};

use crate::argument::{ArgumentId, Arguments};
use crate::context::Context;
use crate::date;
use crate::modifier::percent_encode;
use crate::parse::{self, ArgumentDecl, Kind, Placeholder, Random, Segment};

/// Deepest chain of snippets inside snippets.
pub(crate) const MAX_SNIPPET_DEPTH: usize = 16;
/// Most snippets one render may insert in total, so that a few snippets that each insert
/// another one many times can't produce gigabytes of text.
pub(crate) const MAX_SNIPPET_EXPANSIONS: usize = 1000;

/// A rendered template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The text to insert.
    pub text: String,
    /// Where the caret goes after inserting, from the first `{cursor}`: the number of
    /// characters (Unicode scalar values, not bytes) in `text` before it. `None` without a
    /// `{cursor}`, which usually means the caret ends after the text.
    pub cursor: Option<usize>,
}

/// Why a template could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderError {
    /// No value was given for an argument that has no default.
    MissingArgument {
        /// The argument.
        id: ArgumentId,
    },
    /// The value given for an argument with `options` is not one of them.
    InvalidArgument {
        /// The argument.
        id: ArgumentId,
        /// The value that was given.
        value: String,
    },
    /// The clipboard history has no text entry at this offset.
    NoClipboard {
        /// The requested offset, `0` for the current clipboard.
        offset: usize,
    },
    /// No text is selected in the frontmost app.
    NoSelection,
    /// No snippet has this name.
    UnknownSnippet {
        /// The requested name.
        name: String,
    },
    /// Snippets include each other in a loop.
    SnippetCycle {
        /// The names along the loop, starting and ending with the same one.
        chain: Vec<String>,
    },
    /// Snippets include each other more than 16 levels deep.
    SnippetTooDeep {
        /// The names from the outermost included snippet inwards.
        chain: Vec<String>,
    },
    /// The template would insert more than 1000 snippets in total.
    TooManySnippets,
    /// The calculator could not calculate an expression.
    CalculationFailed {
        /// The expression after its own placeholders were filled in.
        expression: String,
    },
    /// A date offset leads outside the supported years (-9999 to 9999).
    DateOutOfRange,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingArgument { id } => write!(f, "argument {id} has no value"),
            Self::InvalidArgument { id, value } => {
                write!(f, "{value:?} is not one of the options of argument {id}")
            }
            Self::NoClipboard { offset: 0 } => f.write_str("the clipboard holds no text"),
            Self::NoClipboard { offset } => {
                write!(f, "the clipboard history has no text entry {offset} back")
            }
            Self::NoSelection => f.write_str("no text is selected"),
            Self::UnknownSnippet { name } => write!(f, "there is no snippet called {name:?}"),
            Self::SnippetCycle { chain } => {
                write!(
                    f,
                    "snippets include each other in a loop: {}",
                    chain.join(" → ")
                )
            }
            Self::SnippetTooDeep { chain } => write!(
                f,
                "snippets are nested more than {MAX_SNIPPET_DEPTH} levels deep: {}",
                chain.join(" → ")
            ),
            Self::TooManySnippets => {
                write!(
                    f,
                    "more than {MAX_SNIPPET_EXPANSIONS} snippets would be inserted"
                )
            }
            Self::CalculationFailed { expression } => {
                write!(f, "{expression:?} could not be calculated")
            }
            Self::DateOutOfRange => {
                f.write_str("the date offset leads outside years -9999 to 9999")
            }
        }
    }
}

impl Error for RenderError {}

/// Looks up snippets for `{snippet}`, guarding against loops and runaway expansion.
#[derive(Debug, Default)]
pub(crate) struct Resolver {
    stack: Vec<String>,
    expansions: usize,
}

impl Resolver {
    /// Parses the snippet `name` whose text is `source`. Pair with [`Resolver::leave`].
    fn enter(&mut self, name: &str, source: Option<String>) -> Result<Vec<Segment>, RenderError> {
        let chain_from =
            |start: usize| self.stack[start..].iter().cloned().chain([name.to_owned()]);
        if let Some(start) = self.stack.iter().position(|entered| entered == name) {
            return Err(RenderError::SnippetCycle {
                chain: chain_from(start).collect(),
            });
        }
        if self.stack.len() == MAX_SNIPPET_DEPTH {
            return Err(RenderError::SnippetTooDeep {
                chain: chain_from(0).collect(),
            });
        }
        self.expansions += 1;
        if self.expansions > MAX_SNIPPET_EXPANSIONS {
            return Err(RenderError::TooManySnippets);
        }
        let source = source.ok_or_else(|| RenderError::UnknownSnippet {
            name: name.to_owned(),
        })?;
        self.stack.push(name.to_owned());
        Ok(parse::parse(&source).0)
    }

    fn leave(&mut self) {
        self.stack.pop();
    }

    /// Replaces every `{snippet}` in `segments` with the parsed snippet, recursively.
    pub(crate) fn inline(
        &mut self,
        segments: &[Segment],
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Vec<Segment>, RenderError> {
        segments
            .iter()
            .map(|segment| {
                let Segment::Placeholder(placeholder) = segment else {
                    return Ok(segment.clone());
                };
                let kind = match &placeholder.kind {
                    Kind::Snippet { name } => {
                        let body = self.enter(name, lookup(name))?;
                        let inlined = self.inline(&body, lookup);
                        self.leave();
                        Kind::Inlined(inlined?)
                    }
                    Kind::Calculator { expression } => Kind::Calculator {
                        expression: self.inline(expression, lookup)?,
                    },
                    _ => return Ok(segment.clone()),
                };
                Ok(Segment::Placeholder(Placeholder {
                    kind,
                    ..placeholder.clone()
                }))
            })
            .collect()
    }
}

/// State of one render.
pub(crate) struct Renderer<'a> {
    context: &'a dyn Context,
    arguments: &'a Arguments,
    url: bool,
    resolver: Resolver,
    /// Default and options of each named argument, from its first occurrence.
    named: HashMap<String, (Option<String>, Vec<String>)>,
    /// Unnamed arguments seen so far.
    positional: usize,
    cursor: Option<usize>,
}

impl<'a> Renderer<'a> {
    pub(crate) fn new(context: &'a dyn Context, arguments: &'a Arguments, url: bool) -> Self {
        Self {
            context,
            arguments,
            url,
            resolver: Resolver::default(),
            named: HashMap::new(),
            positional: 0,
            cursor: None,
        }
    }

    pub(crate) fn render(mut self, segments: &[Segment]) -> Result<Rendered, RenderError> {
        let mut text = String::new();
        self.segments(segments, &mut text, true)?;
        Ok(Rendered {
            text,
            cursor: self.cursor,
        })
    }

    /// Renders `segments` into `out`. `top` is true when `out` is the final text: only then
    /// do `{cursor}` and URL encoding apply.
    fn segments(
        &mut self,
        segments: &[Segment],
        out: &mut String,
        top: bool,
    ) -> Result<(), RenderError> {
        for segment in segments {
            match segment {
                Segment::Text(text) => out.push_str(text),
                Segment::Placeholder(placeholder) => self.placeholder(placeholder, out, top)?,
            }
        }
        Ok(())
    }

    fn placeholder(
        &mut self,
        placeholder: &Placeholder,
        out: &mut String,
        top: bool,
    ) -> Result<(), RenderError> {
        // A snippet without modifiers in plain text joins the surrounding text, so that its
        // `{cursor}` counts. Otherwise it is one value like any other placeholder.
        let inline = top && !self.url && placeholder.modifiers.is_empty();
        let context = self.context;
        let value = match &placeholder.kind {
            Kind::Cursor => {
                if top && self.cursor.is_none() {
                    self.cursor = Some(out.chars().count());
                }
                return Ok(());
            }
            Kind::Snippet { name } => {
                let body = self.resolver.enter(name, context.snippet(name))?;
                let value = self.group(&body, out, inline);
                self.resolver.leave();
                match value? {
                    Some(value) => value,
                    None => return Ok(()),
                }
            }
            Kind::Inlined(body) => match self.group(body, out, inline)? {
                Some(value) => value,
                None => return Ok(()),
            },
            Kind::Clipboard { offset } => context
                .clipboard(*offset)
                .ok_or(RenderError::NoClipboard { offset: *offset })?,
            Kind::Selection => context.selection().ok_or(RenderError::NoSelection)?,
            Kind::Date { fields, offset } => {
                let time = offset
                    .apply(&context.now())
                    .ok_or(RenderError::DateOutOfRange)?;
                date::format(&time, fields)
            }
            Kind::Uuid => uuid_v4(context),
            Kind::Random(Random::Range { min, max }) => random_between(context, *min, *max),
            Kind::Random(Random::Choice(choices)) => {
                let count = u64::try_from(choices.len()).expect("a list length fits in 64 bits");
                let index = below(context, count);
                choices[usize::try_from(index).expect("index is below a usize length")].clone()
            }
            Kind::Argument(decl) => self.argument(decl)?,
            Kind::Calculator { expression } => {
                let mut text = String::new();
                self.segments(expression, &mut text, false)?;
                context
                    .calculate(&text)
                    .ok_or(RenderError::CalculationFailed { expression: text })?
            }
        };
        let value = placeholder
            .modifiers
            .iter()
            .fold(value, |value, modifier| modifier.apply(value));
        if top
            && self.url
            && !placeholder
                .modifiers
                .iter()
                .any(|m| m.handles_url_encoding())
        {
            out.push_str(&percent_encode(&value));
        } else {
            out.push_str(&value);
        }
        Ok(())
    }

    /// Renders a snippet's segments into `out` when `inline`, otherwise returns them as text.
    fn group(
        &mut self,
        body: &[Segment],
        out: &mut String,
        inline: bool,
    ) -> Result<Option<String>, RenderError> {
        if inline {
            self.segments(body, out, true)?;
            return Ok(None);
        }
        let mut text = String::new();
        self.segments(body, &mut text, false)?;
        Ok(Some(text))
    }

    fn argument(&mut self, decl: &ArgumentDecl) -> Result<String, RenderError> {
        let (id, (default, options)) = if let Some(name) = &decl.name {
            let first = self
                .named
                .entry(name.clone())
                .or_insert_with(|| (decl.default.clone(), decl.options.clone()));
            (
                ArgumentId::Named(name.clone()),
                (first.0.as_ref(), &first.1),
            )
        } else {
            self.positional += 1;
            (
                ArgumentId::Positional(self.positional),
                (decl.default.as_ref(), &decl.options),
            )
        };
        let value = match (self.arguments.get(&id), default) {
            (Some(value), _) => value.to_owned(),
            (None, Some(default)) => default.clone(),
            (None, None) => return Err(RenderError::MissingArgument { id }),
        };
        if !options.is_empty() && !options.contains(&value) {
            return Err(RenderError::InvalidArgument { id, value });
        }
        Ok(value)
    }
}

/// A random number in `0..n` (`n > 0`) by multiply-and-shift. Its bias is below `n / 2^64`,
/// far too small to matter for snippets, and unlike rejection sampling it never loops.
fn below(context: &dyn Context, n: u64) -> u64 {
    let wide = u128::from(context.random_u64()) * u128::from(n);
    u64::try_from(wide >> 64).expect("the high half of a 128-bit product fits in 64 bits")
}

/// A random whole number between `min` and `max`, inclusive (`min <= max`).
fn random_between(context: &dyn Context, min: i64, max: i64) -> String {
    let width = i128::from(max) - i128::from(min) + 1;
    let step = match u64::try_from(width) {
        Ok(width) => below(context, width),
        // The whole i64 range: every u64 is a valid step.
        Err(_) => context.random_u64(),
    };
    (i128::from(min) + i128::from(step)).to_string()
}

/// A random (version 4) UUID in lowercase hyphenated form.
fn uuid_v4(context: &dyn Context) -> String {
    let high = context.random_u64().to_be_bytes();
    let low = context.random_u64().to_be_bytes();
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&high);
    bytes[8..].copy_from_slice(&low);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut out = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        write!(out, "{byte:02x}").expect("writing to a String cannot fail");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use jiff::ZonedDateTime;

    use super::*;

    /// A context that only answers random numbers, from a fixed list.
    struct Dice(Cell<usize>, Vec<u64>);

    impl Context for Dice {
        fn now(&self) -> ZonedDateTime {
            "2026-01-01T00:00+00:00[UTC]".parse().expect("a valid time")
        }
        fn clipboard(&self, _: usize) -> Option<String> {
            None
        }
        fn selection(&self) -> Option<String> {
            None
        }
        fn snippet(&self, _: &str) -> Option<String> {
            None
        }
        fn calculate(&self, _: &str) -> Option<String> {
            None
        }
        fn random_u64(&self) -> u64 {
            let index = self.0.get();
            self.0.set(index + 1);
            self.1[index % self.1.len()]
        }
    }

    fn dice(values: &[u64]) -> Dice {
        Dice(Cell::new(0), values.to_vec())
    }

    #[test]
    fn below_covers_the_range_evenly_at_the_edges() {
        let context = dice(&[0, u64::MAX, 1 << 63]);
        assert_eq!(below(&context, 6), 0);
        assert_eq!(below(&context, 6), 5);
        assert_eq!(below(&context, 6), 3);
    }

    #[test]
    fn random_between_handles_extremes() {
        let context = dice(&[0, u64::MAX]);
        assert_eq!(random_between(&context, -5, 5), "-5");
        assert_eq!(random_between(&context, -5, 5), "5");
        assert_eq!(
            random_between(&context, i64::MIN, i64::MAX),
            i64::MIN.to_string()
        );
        assert_eq!(
            random_between(&context, i64::MIN, i64::MAX),
            i64::MAX.to_string()
        );
        assert_eq!(random_between(&context, 7, 7), "7");
    }

    #[test]
    fn uuid_has_version_and_variant_bits() {
        let context = dice(&[u64::MAX, u64::MAX]);
        assert_eq!(uuid_v4(&context), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        let context = dice(&[0, 0]);
        assert_eq!(uuid_v4(&context), "00000000-0000-4000-8000-000000000000");
        let context = dice(&[0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210]);
        assert_eq!(uuid_v4(&context), "01234567-89ab-4def-bedc-ba9876543210");
    }

    #[test]
    fn errors_read_well() {
        let chain = vec!["a".to_owned(), "b".to_owned(), "a".to_owned()];
        assert_eq!(
            RenderError::SnippetCycle { chain }.to_string(),
            "snippets include each other in a loop: a → b → a"
        );
        assert_eq!(
            RenderError::NoClipboard { offset: 0 }.to_string(),
            "the clipboard holds no text"
        );
        assert_eq!(
            RenderError::MissingArgument {
                id: ArgumentId::Positional(1)
            }
            .to_string(),
            "argument #1 has no value"
        );
    }
}
