//! New script commands: the languages "Create Script Command" offers, the files it writes,
//! and the example script in a new scripts folder.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::header::Mode;

/// A language a new script can be written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Bash (on Windows through Git Bash).
    Bash,
    /// Python 3.
    Python,
    /// Node.js.
    Node,
    /// PowerShell.
    PowerShell,
    /// Scripts for `osascript`, on macOS.
    AppleScript,
}

impl Language {
    /// The languages offered on this platform, the default first.
    pub fn available() -> Vec<Self> {
        let mut languages = if cfg!(windows) {
            vec![Self::PowerShell, Self::Python, Self::Node, Self::Bash]
        } else {
            vec![Self::Bash, Self::Python, Self::Node, Self::PowerShell]
        };
        if cfg!(target_os = "macos") {
            languages.push(Self::AppleScript);
        }
        languages
    }

    /// The ID used in forms.
    pub fn id(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Python => "python",
            Self::Node => "node",
            Self::PowerShell => "powershell",
            Self::AppleScript => "applescript",
        }
    }

    /// The name users know it by.
    pub fn title(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Python => "Python",
            Self::Node => "Node.js",
            Self::PowerShell => "PowerShell",
            Self::AppleScript => "AppleScript",
        }
    }

    /// The language with this ID.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::available()
            .into_iter()
            .find(|language| language.id() == id)
    }

    /// The file extension.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Bash => "sh",
            Self::Python => "py",
            Self::Node => "js",
            Self::PowerShell => "ps1",
            Self::AppleScript => "applescript",
        }
    }

    fn shebang(self) -> &'static str {
        match self {
            Self::Bash => "#!/bin/bash",
            Self::Python => "#!/usr/bin/env python3",
            Self::Node => "#!/usr/bin/env node",
            Self::PowerShell => "#!/usr/bin/env pwsh",
            Self::AppleScript => "#!/usr/bin/osascript",
        }
    }

    fn comment(self) -> &'static str {
        match self {
            Self::Node => "//",
            _ => "#",
        }
    }

    /// A statement that prints `text` (which holds no quotes).
    fn print(self, text: &str) -> String {
        match self {
            Self::Bash => format!("echo \"{text}\""),
            Self::Python => format!("print(\"{text}\")"),
            Self::Node => format!("console.log(\"{text}\");"),
            Self::PowerShell => format!("Write-Output \"{text}\""),
            Self::AppleScript => format!("return \"{text}\""),
        }
    }
}

/// What a new script says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewScript {
    /// The title.
    pub title: String,
    /// The output mode.
    pub mode: Mode,
    /// The language.
    pub language: Language,
    /// A group name, or empty.
    pub package_name: String,
    /// What it does, or empty.
    pub description: String,
}

/// The text of a new script.
pub fn render(script: &NewScript) -> String {
    let language = script.language;
    let c = language.comment();
    let mut text = String::new();
    // PowerShell scripts run through powershell on Windows; the shebang serves pwsh elsewhere.
    let _ = writeln!(text, "{}\n", language.shebang());
    let _ = writeln!(text, "{c} @spellbar.schemaVersion 1");
    let _ = writeln!(text, "{c} @spellbar.title {}", one_line(&script.title));
    let _ = writeln!(text, "{c} @spellbar.mode {}", script.mode.name());
    if script.mode == Mode::Inline {
        let _ = writeln!(text, "{c} @spellbar.refreshTime 1m");
    }
    if !script.package_name.trim().is_empty() {
        let _ = writeln!(
            text,
            "{c} @spellbar.packageName {}",
            one_line(&script.package_name)
        );
    }
    if !script.description.trim().is_empty() {
        let _ = writeln!(
            text,
            "{c} @spellbar.description {}",
            one_line(&script.description)
        );
    }
    let _ = writeln!(text, "{c}");
    let _ = writeln!(
        text,
        "{c} More settings: @spellbar.icon, @spellbar.argument1 to 3, @spellbar.needsConfirmation and"
    );
    let _ = writeln!(
        text,
        "{c} others; see Spellbar's documentation on script commands.\n"
    );
    let _ = writeln!(text, "{}", body(language, script.mode));
    text
}

/// What a new script does: prints a line, or speaks the protocol of an adapter mode.
fn body(language: Language, mode: Mode) -> String {
    const LIST: &str = r#"{"items": [{"title": "Hello from Spellbar", "subtitle": "Enter copies it", "arg": "Hello"}]}"#;
    match mode {
        Mode::List => match language {
            Language::Bash => format!("cat <<'JSON'\n{LIST}\nJSON"),
            Language::Python => format!("print('{LIST}')"),
            Language::Node => format!("console.log('{LIST}');"),
            Language::PowerShell => format!("Write-Output '{LIST}'"),
            Language::AppleScript => format!("return \"{}\"", LIST.replace('"', "\\\"")),
        },
        Mode::Dmenu => {
            let c = language.comment();
            let choose = match language {
                Language::Bash => "if [ -z \"$SPELLBAR_CHOICE\" ]; then\n  printf '%s\\n' Apple Banana Cherry\nfi".to_owned(),
                Language::Python => "import os\n\nif not os.environ.get(\"SPELLBAR_CHOICE\"):\n    print(\"Apple\\nBanana\\nCherry\")".to_owned(),
                Language::Node => "if (!process.env.SPELLBAR_CHOICE) {\n  console.log(\"Apple\\nBanana\\nCherry\");\n}".to_owned(),
                Language::PowerShell => "if (-not $env:SPELLBAR_CHOICE) {\n  Write-Output \"Apple\", \"Banana\", \"Cherry\"\n}".to_owned(),
                Language::AppleScript => "return \"Apple\" & linefeed & \"Banana\" & linefeed & \"Cherry\"".to_owned(),
            };
            format!(
                "{c} Print one choice per line. The chosen line comes back in a second run, in\n\
                 {c} SPELLBAR_CHOICE and as the last argument; lines printed then are a new list.\n\
                 {choose}"
            )
        }
        Mode::JsonRpc => {
            let c = language.comment();
            format!(
                "{c} A JSON-RPC 2.0 server on standard input and output, one message per line:\n\
                 {c} answer \"query\" with a JSON item list and \"action\" with what to do; see\n\
                 {c} Spellbar's documentation on script commands and its examples."
            )
        }
        Mode::Inline => language.print("Shown next to the command in search"),
        Mode::Compact | Mode::Silent => language.print("Done"),
        Mode::Full => language.print("Hello from Spellbar"),
    }
}

/// A file name for `title` in `folder` that is not taken: `say-hello.sh`, `say-hello-2.sh`.
pub fn file_name(folder: &Path, title: &str, language: Language) -> PathBuf {
    let mut stem = String::new();
    for c in title.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            stem.push(c);
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    let stem = if stem.is_empty() { "script" } else { stem };
    let extension = language.extension();
    let mut path = folder.join(format!("{stem}.{extension}"));
    let mut number = 2;
    while path.exists() {
        path = folder.join(format!("{stem}-{number}.{extension}"));
        number += 1;
    }
    path
}

/// Writes a new script without replacing an existing file, and makes it executable.
pub fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    spellbar_platform::script::make_executable(path).map_err(std::io::Error::other)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The example in a new scripts folder.
#[cfg(windows)]
const EXAMPLE: (&str, &str) = (
    "hello-world.ps1",
    r#"# This is a script command. Spellbar lists every script in this folder whose first lines
# hold @spellbar. keys like the ones below. Edit it, copy it, or make a new one with
# "Create Script Command".
#
# @spellbar.schemaVersion 1
# @spellbar.title Hello World
# @spellbar.mode full
# @spellbar.icon 👋
# @spellbar.packageName Examples
# @spellbar.description Shows how script commands work
# @spellbar.argument1 { "type": "text", "placeholder": "Name", "optional": true }

param([string]$Name)
if (-not $Name) { $Name = "World" }
Write-Output "Hello, $Name!"
Write-Output ""
Write-Output "This output comes from $PSCommandPath."
"#,
);

/// The example in a new scripts folder.
#[cfg(not(windows))]
const EXAMPLE: (&str, &str) = (
    "hello-world.sh",
    r#"#!/bin/bash

# This is a script command. Spellbar lists every script in this folder whose first lines
# hold @spellbar. keys like the ones below. Edit it, copy it, or make a new one with
# "Create Script Command".
#
# @spellbar.schemaVersion 1
# @spellbar.title Hello World
# @spellbar.mode full
# @spellbar.icon 👋
# @spellbar.packageName Examples
# @spellbar.description Shows how script commands work
# @spellbar.argument1 { "type": "text", "placeholder": "Name", "optional": true }

name="${1:-World}"
echo "Hello, $name!"
echo
echo "This output comes from $0."
"#,
);

/// Creates the scripts folder with the example script.
pub fn create_default_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let (name, text) = EXAMPLE;
    write_new(&folder.join(name), text)
}

#[cfg(test)]
mod tests {
    use super::super::header::{self, Parsed};
    use super::*;

    #[test]
    fn every_template_has_a_valid_header() {
        for language in [
            Language::Bash,
            Language::Python,
            Language::Node,
            Language::PowerShell,
            Language::AppleScript,
        ] {
            for mode in Mode::OFFERED {
                let text = render(&NewScript {
                    title: "My\nCommand".into(),
                    mode,
                    language,
                    package_name: "Tools".into(),
                    description: "Does things".into(),
                });
                let Some(Parsed {
                    header: Some(header),
                    problems,
                }) = header::parse(&text)
                else {
                    panic!("{language:?} {mode:?}: {text}");
                };
                assert!(problems.is_empty(), "{language:?} {mode:?}: {problems:?}");
                assert_eq!(header.title, "My Command");
                assert_eq!(header.mode, mode);
                assert_eq!(header.package_name.as_deref(), Some("Tools"));
                assert_eq!(header.description.as_deref(), Some("Does things"));
                assert_eq!(header.refresh.is_some(), mode == Mode::Inline);
                assert!(text.starts_with("#!"));
            }
        }
    }

    #[test]
    fn the_example_has_a_valid_header() {
        let Some(Parsed {
            header: Some(header),
            problems,
        }) = header::parse(EXAMPLE.1)
        else {
            panic!("invalid example");
        };
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(header.title, "Hello World");
        assert_eq!(header.arguments.len(), 1);
    }

    #[test]
    fn file_names_follow_the_title_and_are_never_taken() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = file_name(dir.path(), "  Say Hello, World! ", Language::Bash);
        assert_eq!(first, dir.path().join("say-hello-world.sh"));
        write_new(&first, "x").expect("written");
        assert_eq!(
            file_name(dir.path(), "Say Hello World", Language::Bash),
            dir.path().join("say-hello-world-2.sh")
        );
        assert_eq!(
            file_name(dir.path(), "!!!", Language::Python),
            dir.path().join("script.py")
        );
        assert!(write_new(&first, "y").is_err(), "existing files are kept");
        assert!(spellbar_platform::script::is_executable(&first));
    }

    #[test]
    fn new_folders_get_the_example() {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = dir.path().join("scripts");
        create_default_folder(&folder).expect("created");
        assert!(folder.join(EXAMPLE.0).is_file());
    }
}
