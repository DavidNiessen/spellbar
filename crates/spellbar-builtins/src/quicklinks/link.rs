//! What a quicklink's link is and where it leads once its placeholders are filled in.
//!
//! A link that starts with a URL scheme (`https:`, `mailto:`, `obsidian:`) is a URL: its
//! placeholder values are percent-encoded ([`Template::render_url`]). Anything else is a
//! file or folder path, rendered as written, where a leading `~` is the home folder. A link
//! that starts with a placeholder, such as `{clipboard}`, is decided by what it renders to.

use std::path::{Path, PathBuf};

use spellbar_placeholders::{Arguments, Context, Template};

/// What kind of place a link leads to, from its text alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkKind {
    /// A web page (`http:`, `https:`).
    Web,
    /// An email address (`mailto:`).
    Mail,
    /// Another URL scheme, usually an application's.
    App,
    /// A file or folder.
    Path,
    /// Not known until its placeholders are filled in.
    Unknown,
}

impl LinkKind {
    /// The kind of `link`.
    pub(crate) fn of(link: &str) -> Self {
        let literal = link.trim_start();
        if literal.starts_with('{') && !Template::parse(literal).is_static() {
            return Self::Unknown;
        }
        match scheme(literal) {
            Some(scheme) if scheme.eq_ignore_ascii_case("http") => Self::Web,
            Some(scheme) if scheme.eq_ignore_ascii_case("https") => Self::Web,
            Some(scheme) if scheme.eq_ignore_ascii_case("mailto") => Self::Mail,
            Some(_) => Self::App,
            None => Self::Path,
        }
    }
}

/// Where a rendered link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// An absolute, percent-encoded URL.
    Url(String),
    /// An absolute path.
    Path(PathBuf),
}

impl Target {
    /// The target as text, for copying.
    pub(crate) fn to_text(&self) -> String {
        match self {
            Self::Url(url) => url.clone(),
            Self::Path(path) => path.display().to_string(),
        }
    }
}

/// Fills in the placeholders of `link` and decides where it leads.
///
/// # Errors
///
/// A message for the user when a placeholder cannot be filled in, or the result is neither a
/// valid URL nor an absolute path.
pub(crate) fn resolve(
    link: &str,
    context: &dyn Context,
    arguments: &Arguments,
    home: Option<&Path>,
) -> Result<Target, String> {
    let template = Template::parse(link.trim());
    let kind = LinkKind::of(link);
    let rendered = match kind {
        LinkKind::Web | LinkKind::Mail | LinkKind::App => template.render_url(context, arguments),
        LinkKind::Path | LinkKind::Unknown => template.render(context, arguments),
    }
    .map_err(|error| error.to_string())?
    .text;
    let rendered = rendered.trim();
    if rendered.is_empty() {
        return Err("The link is empty".into());
    }
    if scheme(rendered).is_some() {
        return spellbar_platform::shell::validate_url(rendered)
            .map(|url| Target::Url(url.to_owned()))
            .map_err(|_| format!("“{rendered}” is not a valid URL"));
    }
    let path = expand_home(rendered, home);
    if !path.is_absolute() {
        return Err(format!(
            "“{rendered}” is neither a URL nor a full path to a file or folder"
        ));
    }
    Ok(Target::Path(path))
}

/// The path of a link without placeholders, for its icon.
pub(crate) fn fixed_path(link: &str, home: Option<&Path>) -> Option<PathBuf> {
    let template = Template::parse(link.trim());
    if LinkKind::of(link) != LinkKind::Path || !template.is_static() {
        return None;
    }
    Some(expand_home(link.trim(), home)).filter(|path| path.is_absolute())
}

/// `~` and `~/...` relative to the home folder.
fn expand_home(path: &str, home: Option<&Path>) -> PathBuf {
    let rest = if path == "~" {
        Some("")
    } else {
        path.strip_prefix("~/")
            .or_else(|| path.strip_prefix("~\\").filter(|_| cfg!(windows)))
    };
    match (rest, home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

/// The URL scheme `text` starts with: a letter, then at least one letter, digit, `+`, `-`
/// or `.`, then `:`. One letter is a Windows drive, not a scheme.
fn scheme(text: &str) -> Option<&str> {
    let (scheme, _) = text.split_once(':')?;
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.len() >= 2
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some(scheme)
}

#[cfg(test)]
mod tests {
    use spellbar_placeholders::jiff::ZonedDateTime;

    use super::*;

    struct Fixed;

    impl Context for Fixed {
        fn now(&self) -> ZonedDateTime {
            "2026-12-12T10:00:00+01:00[Europe/Berlin]"
                .parse()
                .expect("a valid time")
        }
        fn clipboard(&self, _offset: usize) -> Option<String> {
            Some(" https://example.com/x?y=1 ".into())
        }
        fn selection(&self) -> Option<String> {
            Some("a b".into())
        }
        fn snippet(&self, _name: &str) -> Option<String> {
            None
        }
        fn calculate(&self, _expression: &str) -> Option<String> {
            None
        }
        fn random_u64(&self) -> u64 {
            1
        }
    }

    fn resolve_with(link: &str, argument: &str) -> Result<Target, String> {
        resolve(
            link,
            &Fixed,
            &Arguments::new().with(1, argument),
            Some(&absolute("/home/ada")),
        )
    }

    /// An absolute path: Windows ones start with a drive.
    fn absolute(path: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) {
            format!("C:{path}")
        } else {
            path.to_owned()
        })
    }

    #[test]
    fn kinds() {
        assert_eq!(LinkKind::of("https://a.b"), LinkKind::Web);
        assert_eq!(LinkKind::of("HTTP://a.b"), LinkKind::Web);
        assert_eq!(LinkKind::of("mailto:{argument}"), LinkKind::Mail);
        assert_eq!(LinkKind::of("obsidian://open?vault=x"), LinkKind::App);
        assert_eq!(LinkKind::of("~/Documents"), LinkKind::Path);
        assert_eq!(LinkKind::of("C:\\Users"), LinkKind::Path);
        assert_eq!(LinkKind::of("{clipboard}"), LinkKind::Unknown);
        assert_eq!(LinkKind::of("{not a placeholder}"), LinkKind::Path);
    }

    #[test]
    fn urls_encode_their_values() {
        assert_eq!(
            resolve_with("https://example.com/?q={argument}", "a & b"),
            Ok(Target::Url("https://example.com/?q=a%20%26%20b".into()))
        );
        assert_eq!(
            resolve_with("{clipboard}", ""),
            Ok(Target::Url("https://example.com/x?y=1".into()))
        );
        assert!(resolve_with("{selection}", "").is_err());
    }

    #[test]
    fn paths_are_rendered_as_written() {
        assert_eq!(
            resolve_with("~/Notes/{argument}.md", "a b"),
            Ok(Target::Path(absolute("/home/ada/Notes/a b.md")))
        );
        assert_eq!(
            resolve_with("~", ""),
            Ok(Target::Path(absolute("/home/ada")))
        );
        assert!(resolve_with("notes/{argument}", "x").is_err());
        assert!(resolve_with("{argument}", "").is_err());
    }

    #[test]
    fn fixed_paths_have_no_placeholders() {
        let home = absolute("/home/ada");
        let home = Some(home.as_path());
        assert_eq!(
            fixed_path("~/Documents", home),
            Some(absolute("/home/ada/Documents"))
        );
        assert_eq!(fixed_path("~/Notes/{argument}", home), None);
        assert_eq!(fixed_path("https://a.b", home), None);
    }
}
