//! Windows command-line quoting, following the rules of `CommandLineToArgvW` and the C runtime.
//! Pure Rust so it is unit-tested on every platform.

/// Joins arguments into one command-line string that parses back into the same arguments.
pub(crate) fn join_args<S: AsRef<str>>(args: &[S]) -> String {
    let mut out = String::new();
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        quote_arg(arg.as_ref(), &mut out);
    }
    out
}

/// Appends `extra` to an existing (already quoted) command line, separated by a space.
pub(crate) fn append(command_line: &str, extra: &str) -> String {
    match (command_line.trim().is_empty(), extra.is_empty()) {
        (true, _) => extra.to_owned(),
        (false, true) => command_line.trim().to_owned(),
        (false, false) => format!("{} {extra}", command_line.trim()),
    }
}

fn quote_arg(arg: &str, out: &mut String) {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // Escape the backslashes before a quote, then the quote itself.
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote must be doubled.
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_arguments() {
        let cases: [(&[&str], &str); 10] = [
            (&[], ""),
            (&["plain"], "plain"),
            (&["two words"], r#""two words""#),
            (&[""], r#""""#),
            (&[r"C:\Program Files\App\"], r#""C:\Program Files\App\\""#),
            (&[r"C:\path\file"], r"C:\path\file"),
            (&[r#"say "hi""#], r#""say \"hi\"""#),
            (&[r#"a\"b"#], r#""a\\\"b""#),
            (
                &["--flag", "value with space", "x"],
                r#"--flag "value with space" x"#,
            ),
            (&["tab\there"], "\"tab\there\""),
        ];
        for (args, expected) in cases {
            assert_eq!(join_args(args), expected, "{args:?}");
        }
    }

    #[test]
    fn appends_command_lines() {
        assert_eq!(append("", "--x"), "--x");
        assert_eq!(append("  --a ", ""), "--a");
        assert_eq!(append("--a", "--b"), "--a --b");
    }
}
