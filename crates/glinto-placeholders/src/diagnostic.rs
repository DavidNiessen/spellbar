//! Problems found while parsing a template.

use std::fmt;
use std::ops::Range;

/// How serious a [`Diagnostic`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// The placeholder is malformed. It is left out of [`Template::arguments`] and
    /// [`Template::needs`] and renders verbatim, exactly as written.
    ///
    /// [`Template::arguments`]: crate::Template::arguments
    /// [`Template::needs`]: crate::Template::needs
    Error,
    /// The placeholder works, but probably not the way the author meant, for example a second
    /// `{cursor}` that is ignored.
    Warning,
}

/// A problem found while parsing a template, for editors to underline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Byte range of the problem in the parsed source text. Problems inside a quoted
    /// `expression` value point at the whole value.
    pub range: Range<usize>,
    /// Whether the placeholder still works.
    pub severity: Severity,
    /// What is wrong, as an English sentence fragment without a trailing period.
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn error(range: Range<usize>, message: impl Into<String>) -> Self {
        Self {
            range,
            severity: Severity::Error,
            message: message.into(),
        }
    }

    pub(crate) fn warning(range: Range<usize>, message: impl Into<String>) -> Self {
        Self {
            range,
            severity: Severity::Warning,
            message: message.into(),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(
            f,
            "{label} at {}..{}: {}",
            self.range.start, self.range.end, self.message
        )
    }
}
