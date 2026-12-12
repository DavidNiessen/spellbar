//! Parsing and field-code expansion of the `Exec` key of desktop entries.
//!
//! The value is first unescaped with the general string rules (done by the caller through
//! [`super::desktop_entry::DesktopEntry::string`]), then split into arguments here:
//!
//! - arguments are separated by spaces;
//! - double quotes group an argument; inside them `\"`, `` \` ``, `\$` and `\\` stand for the
//!   escaped character;
//! - like `GLib`, single quotes (literal) and backslash escapes outside quotes are also accepted,
//!   since real-world files use them.
//!
//! Field codes are expanded after splitting. Spellbar passes user-supplied launch arguments
//! (APP-2) through the file/URL codes: a standalone `%f`, `%F`, `%u` or `%U` argument is
//! replaced by all launch arguments; if there is none, the arguments are appended.

use std::fmt;
use std::path::Path;

/// Why an `Exec` value could not be split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExecError {
    /// A quote was opened but not closed.
    UnterminatedQuote,
    /// The value contains no program.
    Empty,
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnterminatedQuote => f.write_str("unterminated quote in Exec"),
            Self::Empty => f.write_str("empty Exec"),
        }
    }
}

/// Splits an (already string-unescaped) `Exec` value into arguments.
pub(crate) fn split(exec: &str) -> Result<Vec<String>, ExecError> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\n' => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            '"' => {
                in_arg = true;
                loop {
                    match chars.next() {
                        None => return Err(ExecError::UnterminatedQuote),
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '`' | '$' | '\\')) => current.push(escaped),
                            Some(other) => {
                                current.push('\\');
                                current.push(other);
                            }
                            None => return Err(ExecError::UnterminatedQuote),
                        },
                        Some(other) => current.push(other),
                    }
                }
            }
            '\'' => {
                in_arg = true;
                loop {
                    match chars.next() {
                        None => return Err(ExecError::UnterminatedQuote),
                        Some('\'') => break,
                        Some(other) => current.push(other),
                    }
                }
            }
            '\\' => {
                in_arg = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            _ => {
                in_arg = true;
                current.push(c);
            }
        }
    }
    if in_arg {
        args.push(current);
    }
    if args.first().is_none_or(String::is_empty) {
        return Err(ExecError::Empty);
    }
    Ok(args)
}

/// Values for field-code expansion.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FieldCodes<'a> {
    /// Launch arguments, substituted for the file and URL codes.
    pub args: &'a [String],
    /// The `Icon` key, for `%i`.
    pub icon: Option<&'a str>,
    /// The translated `Name`, for `%c`.
    pub name: &'a str,
    /// The desktop file, for `%k`.
    pub desktop_file: Option<&'a Path>,
}

/// Expands field codes in split `Exec` arguments.
///
/// - `%f %F %u %U` as a whole argument: replaced by all launch arguments (first one only);
///   inside an argument: removed.
/// - `%i` as a whole argument: `--icon <Icon>`, or nothing without an icon; inside an argument:
///   the icon name.
/// - `%c`: the name; `%k`: the desktop file path; `%%`: a literal `%`.
/// - Deprecated (`%d %D %n %N %v %m`) and unknown codes are removed.
///
/// Arguments that become empty only because codes were removed are dropped. Launch arguments
/// not consumed by a file or URL code are appended.
pub(crate) fn expand(args: &[String], codes: &FieldCodes<'_>) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + codes.args.len());
    let mut args_used = false;
    for arg in args {
        match arg.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                if !args_used {
                    out.extend(codes.args.iter().cloned());
                    args_used = true;
                }
                continue;
            }
            "%i" => {
                if let Some(icon) = codes.icon.filter(|icon| !icon.is_empty()) {
                    out.push("--icon".to_owned());
                    out.push(icon.to_owned());
                }
                continue;
            }
            _ => {}
        }
        if !arg.contains('%') {
            out.push(arg.clone());
            continue;
        }
        let mut expanded = String::with_capacity(arg.len());
        let mut removed_code = false;
        let mut chars = arg.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                expanded.push(c);
                continue;
            }
            match chars.next() {
                Some('%') | None => expanded.push('%'),
                Some('i') => expanded.push_str(codes.icon.unwrap_or_default()),
                Some('c') => expanded.push_str(codes.name),
                Some('k') => {
                    if let Some(path) = codes.desktop_file {
                        expanded.push_str(&path.to_string_lossy());
                    }
                }
                Some(_) => removed_code = true,
            }
        }
        if !(expanded.is_empty() && removed_code) {
            out.push(expanded);
        }
    }
    if !args_used {
        out.extend(codes.args.iter().cloned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::desktop_entry::DesktopEntry;

    fn s(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn splits_arguments() {
        let cases: [(&str, &[&str]); 12] = [
            ("firefox %u", &["firefox", "%u"]),
            ("  spaced   out  ", &["spaced", "out"]),
            (
                r#""/opt/My App/app" --flag"#,
                &["/opt/My App/app", "--flag"],
            ),
            (
                r#"sh -c "echo \"hi\" \$HOME \`x\` \\ done""#,
                &["sh", "-c", r#"echo "hi" $HOME `x` \ done"#],
            ),
            (r#"app "a"b"c""#, &["app", "abc"]),
            (r#"app """#, &["app", ""]),
            ("app 'single quoted $x'", &["app", "single quoted $x"]),
            (r"app back\ slash", &["app", "back slash"]),
            (r#"app "keep \n unknown""#, &["app", r"keep \n unknown"]),
            ("app\ttab", &["app", "tab"]),
            ("app --opt=%f", &["app", "--opt=%f"]),
            ("app \"%U\"", &["app", "%U"]),
        ];
        for (exec, expected) in cases {
            assert_eq!(split(exec), Ok(s(expected)), "{exec}");
        }
    }

    #[test]
    fn rejects_bad_exec_values() {
        assert_eq!(split(r#"app "open"#), Err(ExecError::UnterminatedQuote));
        assert_eq!(split("app 'open"), Err(ExecError::UnterminatedQuote));
        assert_eq!(
            split(r#"app "trailing\"#),
            Err(ExecError::UnterminatedQuote)
        );
        assert_eq!(split(""), Err(ExecError::Empty));
        assert_eq!(split("   "), Err(ExecError::Empty));
        assert_eq!(split(r#""" arg"#), Err(ExecError::Empty));
    }

    #[test]
    fn exec_is_string_unescaped_before_splitting() {
        // In the file a literal backslash inside quotes is written as four backslashes.
        let entry = DesktopEntry::parse(
            "[Desktop Entry]\nExec=sh -c \"printf \\\\\\\\n; echo \\\\\"x\\\\\"\"\n",
        )
        .expect("parse");
        let exec = entry.string("Exec").expect("exec");
        assert_eq!(exec, r#"sh -c "printf \\n; echo \"x\"""#);
        assert_eq!(split(&exec), Ok(s(&["sh", "-c", r#"printf \n; echo "x""#])));
    }

    #[test]
    fn expands_field_codes() {
        let file = Path::new("/usr/share/applications/app.desktop");
        let launch_args = s(&["one", "two words"]);
        let with_args = FieldCodes {
            args: &launch_args,
            icon: Some("app-icon"),
            name: "My App",
            desktop_file: Some(file),
        };
        let no_args = FieldCodes {
            args: &[],
            ..with_args
        };
        let no_icon = FieldCodes {
            icon: None,
            ..no_args
        };

        let cases: [(&str, &FieldCodes<'_>, &[&str]); 17] = [
            ("app %u", &with_args, &["app", "one", "two words"]),
            ("app %U", &with_args, &["app", "one", "two words"]),
            ("app %f", &with_args, &["app", "one", "two words"]),
            (
                "app %F --after",
                &with_args,
                &["app", "one", "two words", "--after"],
            ),
            ("app %u", &no_args, &["app"]),
            ("app", &with_args, &["app", "one", "two words"]),
            ("app %f %u", &with_args, &["app", "one", "two words"]),
            (
                "app --file=%f",
                &with_args,
                &["app", "--file=", "one", "two words"],
            ),
            ("app %i", &no_args, &["app", "--icon", "app-icon"]),
            ("app %i", &no_icon, &["app"]),
            ("app --icon=%i", &no_args, &["app", "--icon=app-icon"]),
            ("app --title=%c", &no_args, &["app", "--title=My App"]),
            ("app %c", &no_args, &["app", "My App"]),
            (
                "app %k",
                &no_args,
                &["app", "/usr/share/applications/app.desktop"],
            ),
            ("app 100%% %d %D %n %N %v %m", &no_args, &["app", "100%"]),
            ("app %x trailing%", &no_args, &["app", "trailing%"]),
            (
                "flatpak run --file-forwarding org.App @@u %U @@",
                &with_args,
                &[
                    "flatpak",
                    "run",
                    "--file-forwarding",
                    "org.App",
                    "@@u",
                    "one",
                    "two words",
                    "@@",
                ],
            ),
        ];
        for (exec, codes, expected) in cases {
            let args = split(exec).expect("split");
            assert_eq!(expand(&args, codes), s(expected), "{exec}");
        }
    }

    #[test]
    fn quoted_percent_codes_are_still_expanded() {
        let args = split(r#"app "%c""#).expect("split");
        let codes = FieldCodes {
            name: "Name",
            ..FieldCodes::default()
        };
        assert_eq!(expand(&args, &codes), s(&["app", "Name"]));
    }
}
