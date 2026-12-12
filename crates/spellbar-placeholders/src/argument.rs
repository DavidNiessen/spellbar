//! Arguments: values the user is asked for before a template renders.

use std::collections::HashMap;
use std::fmt;

/// Identifies one argument question.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ArgumentId {
    /// An `{argument name="..."}`. Every placeholder with the same name shares one answer.
    Named(String),
    /// An `{argument}` without a name, numbered from 1 in order of appearance among the
    /// unnamed ones. Each is its own question.
    Positional(usize),
}

impl fmt::Display for ArgumentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(name) => write!(f, "`{name}`"),
            Self::Positional(number) => write!(f, "#{number}"),
        }
    }
}

impl From<&str> for ArgumentId {
    fn from(name: &str) -> Self {
        Self::Named(name.to_owned())
    }
}

impl From<String> for ArgumentId {
    fn from(name: String) -> Self {
        Self::Named(name)
    }
}

impl From<usize> for ArgumentId {
    fn from(number: usize) -> Self {
        Self::Positional(number)
    }
}

/// One question to ask the user, from [`Template::arguments`].
///
/// [`Template::arguments`]: crate::Template::arguments
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgumentSpec {
    /// Which argument this is.
    pub id: ArgumentId,
    /// Value to prefill, and to use when no value is given.
    pub default: Option<String>,
    /// The only values allowed, for a picker; empty when any text is allowed.
    pub options: Vec<String>,
}

/// The user's answers, passed to [`Template::render`].
///
/// [`Template::render`]: crate::Template::render
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    values: HashMap<ArgumentId, String>,
}

impl Arguments {
    /// No answers yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the answer for `id`, replacing an earlier one.
    pub fn set(&mut self, id: impl Into<ArgumentId>, value: impl Into<String>) {
        self.values.insert(id.into(), value.into());
    }

    /// Builder form of [`Arguments::set`].
    #[must_use]
    pub fn with(mut self, id: impl Into<ArgumentId>, value: impl Into<String>) -> Self {
        self.set(id, value);
        self
    }

    /// The answer for `id`, if one was given.
    pub fn get(&self, id: &ArgumentId) -> Option<&str> {
        self.values.get(id).map(String::as_str)
    }
}

impl<I: Into<ArgumentId>, V: Into<String>> FromIterator<(I, V)> for Arguments {
    fn from_iter<T: IntoIterator<Item = (I, V)>>(iter: T) -> Self {
        let mut arguments = Self::new();
        for (id, value) in iter {
            arguments.set(id, value);
        }
        arguments
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_and_build() {
        let mut arguments = Arguments::new().with("name", "Ada").with(1, "first");
        arguments.set("name", "Grace");
        assert_eq!(arguments.get(&"name".into()), Some("Grace"));
        assert_eq!(arguments.get(&ArgumentId::Positional(1)), Some("first"));
        assert_eq!(arguments.get(&ArgumentId::Positional(2)), None);
        let collected: Arguments = [("a", "1"), ("b", "2")].into_iter().collect();
        assert_eq!(collected.get(&"b".into()), Some("2"));
    }

    #[test]
    fn ids_display_for_messages() {
        assert_eq!(ArgumentId::from("query").to_string(), "`query`");
        assert_eq!(ArgumentId::Positional(2).to_string(), "#2");
    }
}
