//! Heuristics that keep Start menu clutter (uninstallers, help files, websites) out of the
//! application list. Pure functions, unit-tested on every platform; used by the Windows
//! backend.

/// Words in a shortcut name that mark it as clutter.
const NOISE_WORDS: &[&str] = &[
    "uninstall",
    "uninstaller",
    "uninst",
    "deinstall",
    "readme",
    "help",
    "documentation",
    "docs",
    "manual",
    "website",
    "homepage",
    "license",
    "licence",
    "changelog",
    "eula",
    "faq",
];

/// Phrases (as whole word sequences) in a shortcut name that mark it as clutter.
const NOISE_PHRASES: &[&[&str]] = &[
    &["read", "me"],
    &["release", "notes"],
    &["web", "site"],
    &["home", "page"],
    &["what", "s", "new"],
    &["whats", "new"],
    &["user", "guide"],
    &["getting", "started"],
];

/// Target file types that are documents rather than programs.
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "url", "chm", "hlp", "txt", "pdf", "htm", "html", "rtf", "md", "doc", "docx", "xml", "ini",
    "log", "website",
];

/// Whether a shortcut with this display name and resolved target is clutter.
///
/// `target` is the shortcut's target path or URL, if it could be resolved.
pub(crate) fn is_noise(name: &str, target: Option<&str>) -> bool {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|word| NOISE_WORDS.contains(word)) {
        return true;
    }
    if NOISE_PHRASES
        .iter()
        .any(|phrase| words.windows(phrase.len()).any(|w| w == *phrase))
    {
        return true;
    }
    let Some(target) = target.map(str::trim).filter(|t| !t.is_empty()) else {
        return false;
    };
    let target = target.to_lowercase();
    if target.starts_with("http:") || target.starts_with("https:") || target.starts_with("mailto:")
    {
        return true;
    }
    let file = target.rsplit(['\\', '/']).next().unwrap_or(&target);
    if let Some((stem, extension)) = file.rsplit_once('.') {
        if DOCUMENT_EXTENSIONS.contains(&extension) {
            return true;
        }
        if stem.starts_with("unins") || stem.contains("uninstall") {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_shortcuts() {
        let cases: [(&str, Option<&str>, bool); 22] = [
            (
                "Firefox",
                Some(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
                false,
            ),
            (
                "Visual Studio Code",
                Some(r"C:\Users\u\AppData\Local\Programs\Code\Code.exe"),
                false,
            ),
            (
                "Remote Desktop Connection",
                Some(r"%windir%\system32\mstsc.exe"),
                false,
            ),
            ("Helper Tool", Some(r"C:\Tools\helper.exe"), false),
            ("Documents Organizer", None, false),
            (
                "Command Prompt",
                Some(r"C:\Windows\system32\cmd.exe"),
                false,
            ),
            ("Uninstall Foo", Some(r"C:\Foo\uninstall.exe"), true),
            ("Foo Uninstaller", None, true),
            ("Remove Foo", Some(r"C:\Foo\unins000.exe"), true),
            ("Foo", Some(r"C:\Foo\Uninstall Foo.exe"), true),
            ("Foo Help", Some(r"C:\Foo\foo.chm"), true),
            ("Read Me", Some(r"C:\Foo\readme.txt"), true),
            ("README", None, true),
            ("Release Notes", None, true),
            ("Foo Web Site", None, true),
            ("Foo on the Web", Some("https://example.com"), true),
            ("Foo Manual", Some(r"C:\Foo\manual.pdf"), true),
            ("What's New in Foo", None, true),
            ("License Agreement", None, true),
            ("Foo Documentation", Some(r"C:\Foo\docs\index.html"), true),
            ("Foo", Some(r"C:\Foo\Foo.url"), true),
            ("Contact", Some("mailto:support@example.com"), true),
        ];
        for (name, target, expected) in cases {
            assert_eq!(is_noise(name, target), expected, "{name} -> {target:?}");
        }
    }
}
