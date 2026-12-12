//! What a template needs from the app while it renders.

use jiff::ZonedDateTime;

/// The app's side of rendering: the clock, the clipboard, the selection, other snippets, the
/// calculator and randomness.
///
/// The engine calls a method only when the template uses the matching placeholder, so an app
/// can fetch expensive values lazily, or check [`Template::needs`] and fetch them up front.
/// Returning `None` makes rendering fail with a [`RenderError`] that names what was missing;
/// an app that prefers an empty value returns `Some(String::new())` instead.
///
/// [`Template::needs`]: crate::Template::needs
/// [`RenderError`]: crate::RenderError
pub trait Context {
    /// The current date and time in the user's time zone, for `{date}`, `{time}`,
    /// `{datetime}` and `{day}`. Called once per date placeholder.
    fn now(&self) -> ZonedDateTime;

    /// A clipboard history entry as text: `0` is the current clipboard, `1` the one before it,
    /// and so on. `None` when there is no such entry or it holds no text.
    fn clipboard(&self, offset: usize) -> Option<String>;

    /// The text selected in the frontmost app, `None` when nothing is selected.
    fn selection(&self) -> Option<String>;

    /// The text of the snippet called `name`, unexpanded; `None` when there is none.
    fn snippet(&self, name: &str) -> Option<String>;

    /// The result of a calculation as text, `None` when `expression` can't be calculated.
    fn calculate(&self, expression: &str) -> Option<String>;

    /// A uniformly distributed random number, for `{random}` and `{uuid}`. Apps use a
    /// cryptographically secure generator; tests can return a fixed sequence.
    fn random_u64(&self) -> u64;
}
