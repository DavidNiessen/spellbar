//! The plugin manifest, `spellbar.json` (extensions spec, section 2.1).
//!
//! [`Manifest::parse`] reads and checks a manifest in two passes: first its shape (types,
//! known keys, enumerations), stopping at the first problem because nothing after it can be
//! trusted, then every rule the shape cannot express (unique names, defaults of the right
//! type, intervals, patterns), collecting all problems. Each problem names the place in the
//! file as a path such as `commands[1].mode`.
//!
//! The JSON Schema in `schemas/plugin-manifest.v1.json` describes the same shape for editors
//! and is tested against the same examples.

use std::collections::HashSet;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use regex::Regex;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

/// File name of the manifest at the root of a plugin.
pub const MANIFEST_FILE: &str = "spellbar.json";

/// The manifest format this app reads (`manifestVersion`).
pub const MANIFEST_VERSION: u32 = 1;

/// The plugin API this app provides; a manifest's `engine` range must include it.
pub const API_VERSION: Version = Version::new(1, 0, 0);

/// The most inline arguments a command may declare (BAR-6).
pub const MAX_ARGUMENTS: usize = 3;

/// The shortest interval of background commands, tray commands and widgets.
pub const MIN_INTERVAL: Duration = Duration::from_mins(1);

/// A plugin's manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    /// The JSON Schema editors validate the file with; ignored by the app.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Version of the manifest format; [`MANIFEST_VERSION`] when left out.
    #[serde(default = "default_manifest_version")]
    pub manifest_version: u32,
    /// Unique ID, reverse-DNS style: `acme.issues`.
    pub id: PluginId,
    /// Display name.
    pub name: String,
    /// The plugin's version (semantic versioning).
    pub version: Version,
    /// One sentence on what the plugin does.
    pub description: String,
    /// Author or publisher.
    pub author: String,
    /// SPDX licence expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Icon, a PNG or SVG path relative to the plugin folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Marketplace categories.
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Operating systems the plugin works on; all of them when left out.
    #[serde(default = "Platform::all")]
    pub platforms: Vec<Platform>,
    /// The range of the plugin API the plugin works with, such as `^1.0.0`.
    pub engine: VersionReq,
    /// What the plugin may do beyond its own sandbox (section 3).
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Settings of the whole plugin.
    #[serde(default)]
    pub preferences: Vec<Preference>,
    /// Commands.
    #[serde(default)]
    pub commands: Vec<Command>,
    /// Widgets (M4).
    #[serde(default)]
    pub widgets: Vec<Widget>,
    /// Tools offered to Spellbar's AI model (M6).
    #[serde(default)]
    pub tools: Vec<Tool>,
}

fn default_manifest_version() -> u32 {
    MANIFEST_VERSION
}

/// A plugin ID: lowercase reverse-DNS segments of letters, digits and inner hyphens, at least
/// two of them (`acme.issues`), at most 64 characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(String);

impl PluginId {
    /// The longest ID.
    pub const MAX_LEN: usize = 64;

    /// Checks and wraps an ID.
    pub fn parse(id: &str) -> Result<Self, String> {
        if id.len() > Self::MAX_LEN {
            return Err(format!(
                "plugin ID {id:?} is longer than {} characters",
                Self::MAX_LEN
            ));
        }
        let segments: Vec<&str> = id.split('.').collect();
        if segments.len() < 2 || !segments.iter().all(|segment| is_slug(segment)) {
            return Err(format!(
                "plugin ID {id:?} must be reverse-DNS style: two or more dot-separated parts \
                 of lowercase letters, digits and inner hyphens, such as \"acme.issues\""
            ));
        }
        Ok(Self(id.to_owned()))
    }

    /// The ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for PluginId {
    type Error = String;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        Self::parse(&id)
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> Self {
        id.0
    }
}

impl FromStr for PluginId {
    type Err = String;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        Self::parse(id)
    }
}

/// Lowercase letters and digits, with single hyphens between them: `search-issues`.
fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && !text.ends_with('-')
        && !text.contains("--")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// A marketplace category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    /// Launching and managing apps.
    Applications,
    /// Chat, mail and calls.
    Communication,
    /// Databases and data formats.
    Data,
    /// Design tools.
    DesignTools,
    /// Developer tools.
    DeveloperTools,
    /// Docs and references.
    Documentation,
    /// Money and markets.
    Finance,
    /// Games and fun.
    Fun,
    /// Music, video and pictures.
    Media,
    /// News and feeds.
    News,
    /// Tasks, notes and calendars.
    Productivity,
    /// Passwords and security.
    Security,
    /// The operating system.
    System,
    /// Websites and browsers.
    Web,
    /// Anything else.
    Other,
}

/// An operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// macOS.
    Macos,
    /// Windows.
    Windows,
    /// Linux.
    Linux,
}

impl Platform {
    /// Every platform.
    pub fn all() -> Vec<Self> {
        vec![Self::Macos, Self::Windows, Self::Linux]
    }

    /// The platform this app was built for.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// What a plugin may do beyond its sandbox. Everything is off unless listed.
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per manifest key; the switches are independent"
)]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Hosts reachable over HTTP(S) and WebSocket: `api.example.com`, `*.example.org`, or
    /// `*` for any host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub network: Vec<String>,
    /// Files the plugin may read, as globs starting with `~/` or `/`.
    #[serde(rename = "fs.read", default, skip_serializing_if = "Vec::is_empty")]
    pub fs_read: Vec<String>,
    /// Files the plugin may write, as globs starting with `~/` or `/`.
    #[serde(rename = "fs.write", default, skip_serializing_if = "Vec::is_empty")]
    pub fs_write: Vec<String>,
    /// Reading and writing the clipboard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clipboard: Vec<ClipboardAccess>,
    /// Reading clipboard history.
    #[serde(
        rename = "clipboard.history",
        default,
        skip_serializing_if = "is_false"
    )]
    pub clipboard_history: bool,
    /// Executables the plugin may run, with a pattern for their arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shell: Vec<ShellRule>,
    /// Reading the selected text of the frontmost app.
    #[serde(default, skip_serializing_if = "is_false")]
    pub selection: bool,
    /// Listing installed apps and the frontmost app.
    #[serde(default, skip_serializing_if = "is_false")]
    pub apps: bool,
    /// Reading and moving windows.
    #[serde(default, skip_serializing_if = "is_false")]
    pub windows: bool,
    /// Showing OS notifications.
    #[serde(default, skip_serializing_if = "is_false")]
    pub notifications: bool,
    /// Reading how busy the computer is: CPU, memory and network throughput.
    #[serde(rename = "system.stats", default, skip_serializing_if = "is_false")]
    pub system_stats: bool,
    /// Calling Spellbar's AI model: the on-device one unless the user picked a provider.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ai: bool,
    /// Offering tools to the model.
    #[serde(rename = "ai.tools", default, skip_serializing_if = "is_false")]
    pub ai_tools: bool,
    /// OAuth providers the plugin may sign in with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oauth: Vec<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_false(value: &bool) -> bool {
    !value
}

/// Clipboard access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipboardAccess {
    /// Read the current clipboard.
    Read,
    /// Put text on the clipboard.
    Write,
}

/// An executable a plugin may run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShellRule {
    /// The executable's name or absolute path.
    pub cmd: String,
    /// A regular expression the arguments, joined by spaces, must match in full. Without
    /// one, the executable runs only without arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

/// How the install dialog and the privacy dashboard describe one capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityInfo {
    /// The manifest key: `network`, `clipboard`, `fs.read`.
    pub key: &'static str,
    /// One sentence for the user.
    pub summary: String,
    /// Worth a warning: any host, broad file access, running programs.
    pub warning: bool,
}

impl Capabilities {
    /// Whether nothing is requested.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Every requested capability in words, in the order of the manifest's keys.
    pub fn describe(&self) -> Vec<CapabilityInfo> {
        let mut out = Vec::new();
        let mut push = |key, summary: String, warning| {
            out.push(CapabilityInfo {
                key,
                summary,
                warning,
            });
        };
        if !self.network.is_empty() {
            let any = self.network.iter().any(|host| host == "*");
            let summary = if any {
                "Connect to any server on the internet".to_owned()
            } else {
                format!("Connect to {}", list(&self.network))
            };
            push("network", summary, any);
        }
        if !self.fs_read.is_empty() {
            push(
                "fs.read",
                format!("Read files in {}", list(&self.fs_read)),
                self.fs_read.iter().any(|glob| is_broad_glob(glob)),
            );
        }
        if !self.fs_write.is_empty() {
            push(
                "fs.write",
                format!("Change and create files in {}", list(&self.fs_write)),
                self.fs_write.iter().any(|glob| is_broad_glob(glob)),
            );
        }
        let read = self.clipboard.contains(&ClipboardAccess::Read);
        let write = self.clipboard.contains(&ClipboardAccess::Write);
        match (read, write) {
            (true, true) => push("clipboard", "Read and change the clipboard".into(), false),
            (true, false) => push("clipboard", "Read the clipboard".into(), false),
            (false, true) => push("clipboard", "Copy text to the clipboard".into(), false),
            (false, false) => {}
        }
        if self.clipboard_history {
            push(
                "clipboard.history",
                "Read your clipboard history".into(),
                false,
            );
        }
        if !self.shell.is_empty() {
            let commands: Vec<String> = self.shell.iter().map(|rule| rule.cmd.clone()).collect();
            push("shell", format!("Run {}", list(&commands)), true);
        }
        let flags = [
            (
                self.selection,
                "selection",
                "Read the text you select in other apps",
            ),
            (
                self.apps,
                "apps",
                "See your installed apps and the app in front",
            ),
            (self.windows, "windows", "See and move your windows"),
            (self.notifications, "notifications", "Show notifications"),
            (
                self.system_stats,
                "system.stats",
                "See how busy your computer's processor, memory and network are",
            ),
            (self.ai, "ai", "Use Spellbar's AI model"),
            (
                self.ai_tools,
                "ai.tools",
                "Offer tools to Spellbar's AI model",
            ),
        ];
        for (on, key, summary) in flags {
            if on {
                push(key, summary.to_owned(), false);
            }
        }
        if !self.oauth.is_empty() {
            push("oauth", format!("Sign in to {}", list(&self.oauth)), false);
        }
        out
    }
}

/// `a`, `a and b`, `a, b and c`.
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// A file glob that reaches the whole home folder or disk.
fn is_broad_glob(glob: &str) -> bool {
    matches!(glob, "/**" | "/**/*" | "~/**" | "~/**/*" | "~" | "/")
}

/// A preference: plugin-wide or for one command (section 2.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preference {
    /// Key the plugin reads it by: letters, digits, `_` and `-`, starting with a letter.
    pub name: String,
    /// The kind of value.
    #[serde(rename = "type")]
    pub kind: PreferenceType,
    /// Label in the settings.
    pub title: String,
    /// Hint under the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The command cannot run without a value; the onboarding form asks first.
    #[serde(default)]
    pub required: bool,
    /// Value until the user sets one: a string, or a boolean for `checkbox`, a number for
    /// `number`. Not allowed for `password`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Placeholder of an empty field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Text beside a checkbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Options of a dropdown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionEntry>,
}

/// The kind of a preference's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreferenceType {
    /// One line of text.
    Text,
    /// A secret, kept in the OS keychain.
    Password,
    /// On or off.
    Checkbox,
    /// One of the options.
    Dropdown,
    /// A number.
    Number,
    /// A file path.
    File,
    /// A folder path.
    Directory,
    /// An application ID.
    App,
}

/// One option of a dropdown argument or preference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionEntry {
    /// The value the plugin receives.
    pub value: String,
    /// What the user sees.
    pub title: String,
}

/// A command (section 2.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Command {
    /// Name, unique in the plugin, lowercase with hyphens: `search-issues`. The command's
    /// code is `dist/<name>.js`.
    pub name: String,
    /// Title in root search.
    pub title: String,
    /// Subtitle in root search; the plugin's name when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// What the command does, for the settings and the store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// How it runs.
    pub mode: CommandMode,
    /// Icon path relative to the plugin folder; the plugin's icon when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// More words root search finds the command by.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    /// Inline arguments, at most [`MAX_ARGUMENTS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<Argument>,
    /// Settings of this command alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferences: Vec<Preference>,
    /// How often a `background` or `tray` command runs, such as `15m`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
}

/// How a command runs (section 2.2, EXT-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommandMode {
    /// Shows a view in the bar.
    View,
    /// Runs and closes, optionally with a toast or HUD.
    NoView,
    /// Runs on an interval or on demand, without UI.
    Background,
    /// Renders a menu in the menu bar or notification area.
    Tray,
}

impl CommandMode {
    /// The manifest spelling.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::NoView => "no-view",
            Self::Background => "background",
            Self::Tray => "tray",
        }
    }
}

/// An inline argument of a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Argument {
    /// Name, unique in the command.
    pub name: String,
    /// The kind of value.
    #[serde(rename = "type")]
    pub kind: ArgumentType,
    /// Placeholder of the empty field.
    #[serde(default)]
    pub placeholder: String,
    /// The command runs only with a value.
    #[serde(default)]
    pub required: bool,
    /// Options of a dropdown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionEntry>,
}

/// The kind of an argument's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArgumentType {
    /// Free text.
    Text,
    /// Masked text, never remembered.
    Password,
    /// One of the options.
    Dropdown,
}

/// A widget (section 5): a card in the bar's widget row, on the desktop or in the dock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Widget {
    /// Name, unique among the plugin's widgets, lowercase with hyphens. A template widget's
    /// code is `dist/widgets/<name>.js`.
    pub name: String,
    /// Title in the widget gallery.
    pub title: String,
    /// What it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// How it draws: with templates (the default) or in a sandboxed frame.
    #[serde(default)]
    pub kind: WidgetKind,
    /// A canvas widget's document: an HTML file inside the plugin folder, such as
    /// `assets/clock/index.html`. Its scripts, styles and images load from the same folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// Sizes it supports.
    pub sizes: Vec<WidgetSize>,
    /// How often it renders again, such as `5m`; at least a minute. Without one, a template
    /// widget renders when it is placed and whenever it renders again on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<Interval>,
    /// Settings of this widget alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferences: Vec<Preference>,
}

/// How a widget draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetKind {
    /// Renders `Widget` templates from `@spellbar/api`, drawn by the app.
    #[default]
    Template,
    /// Draws its own HTML in a sandboxed frame.
    Canvas,
}

pub use spellbar_protocol::widget::WidgetSize;

/// A tool offered to the model (AI-5): a typed function in `dist/tools/<name>.js`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tool {
    /// Name, unique among the plugin's tools.
    pub name: String,
    /// Title.
    pub title: String,
    /// What it does, for the model. Required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// JSON Schema of its input: an object. No input when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<serde_json::Value>,
    /// The plugin's capabilities the tool uses, by key (`network`, `clipboard`…): shown
    /// when the model calls it, and each must be approved before it runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    /// Whether a call needs the user's approval, until the user changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ToolApproval>,
    /// Ask before each call: the same as `"approval": "ask"`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub confirm: bool,
}

impl Tool {
    /// The approval the manifest asks for: `approval`, else `ask` with `confirm`, else
    /// `ask-once`.
    pub fn approval(&self) -> ToolApproval {
        self.approval.unwrap_or(if self.confirm {
            ToolApproval::Ask
        } else {
            ToolApproval::AskOnce
        })
    }
}

/// Whether a tool's calls need the user's approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolApproval {
    /// Every call asks: for tools that change things or send data.
    Ask,
    /// The first call in each chat asks.
    AskOnce,
    /// Calls run without asking: for tools that only read harmless data.
    Allow,
}

/// A refresh interval: a whole number with `s`, `m`, `h` or `d`, at least one minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Interval(Duration);

impl Interval {
    /// The interval.
    pub fn duration(self) -> Duration {
        self.0
    }
}

impl TryFrom<String> for Interval {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl FromStr for Interval {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            format!(
                "interval {text:?} must be a whole number followed by s, m, h or d, such as \"15m\""
            )
        };
        let unit = text.chars().last().ok_or_else(invalid)?;
        let number: u64 = text[..text.len() - unit.len_utf8()]
            .parse()
            .map_err(|_| invalid())?;
        let seconds = match unit {
            's' => Some(number),
            'm' => number.checked_mul(60),
            'h' => number.checked_mul(3600),
            'd' => number.checked_mul(86_400),
            _ => None,
        }
        .ok_or_else(invalid)?;
        let duration = Duration::from_secs(seconds);
        if duration < MIN_INTERVAL {
            return Err(format!("interval {text:?} is shorter than one minute"));
        }
        Ok(Self(duration))
    }
}

impl From<Interval> for String {
    fn from(interval: Interval) -> Self {
        let seconds = interval.0.as_secs();
        for (unit, size) in [('d', 86_400), ('h', 3600), ('m', 60)] {
            if seconds.is_multiple_of(size) {
                return format!("{}{unit}", seconds / size);
            }
        }
        format!("{seconds}s")
    }
}

/// One problem in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestError {
    /// Where: `commands[1].mode`; empty for the file as a whole.
    pub path: String,
    /// What is wrong.
    pub message: String,
}

impl ManifestError {
    fn new(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// Every problem found in a manifest, at least one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct ManifestErrors(pub Vec<ManifestError>);

impl fmt::Display for ManifestErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, error) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl Manifest {
    /// Reads and checks a manifest.
    pub fn parse(text: &str) -> Result<Self, ManifestErrors> {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        let manifest: Self =
            serde_path_to_error::deserialize(&mut deserializer).map_err(|error| {
                let path = error.path().to_string();
                let inner = error.into_inner();
                let message = if inner.is_syntax() || inner.is_eof() {
                    format!("not valid JSON: {inner}")
                } else {
                    strip_position(&inner.to_string())
                };
                ManifestErrors(vec![ManifestError::new(
                    if path == "." { String::new() } else { path },
                    message,
                )])
            })?;
        deserializer.end().map_err(|error| {
            ManifestErrors(vec![ManifestError::new(
                "",
                format!("not valid JSON: {error}"),
            )])
        })?;
        let errors = manifest.validate();
        if errors.is_empty() {
            Ok(manifest)
        } else {
            Err(ManifestErrors(errors))
        }
    }

    /// The rules the shape of the file cannot express. Empty when the manifest is valid.
    pub fn validate(&self) -> Vec<ManifestError> {
        let mut errors = Vec::new();
        let mut error =
            |path: String, message: String| errors.push(ManifestError { path, message });

        if self.manifest_version != MANIFEST_VERSION {
            error(
                "manifestVersion".into(),
                format!(
                    "manifest version {} is not supported; this app reads version {MANIFEST_VERSION}",
                    self.manifest_version
                ),
            );
        }
        check_text(&mut error, "name", &self.name, 64);
        check_text(&mut error, "description", &self.description, 256);
        check_text(&mut error, "author", &self.author, 64);
        if let Some(icon) = &self.icon {
            check_asset(&mut error, "icon", icon);
        }
        check_unique(&mut error, "categories", &self.categories);
        if self.platforms.is_empty() {
            error("platforms".into(), "list at least one platform".into());
        }
        check_unique(&mut error, "platforms", &self.platforms);
        check_capabilities(&mut error, &self.capabilities);
        check_preferences(&mut error, "preferences", &self.preferences, &[]);

        if self.commands.is_empty() && self.widgets.is_empty() && self.tools.is_empty() {
            error(
                "commands".into(),
                "a plugin needs at least one command, widget or tool".into(),
            );
        }
        let mut names = HashSet::new();
        for (index, command) in self.commands.iter().enumerate() {
            let path = format!("commands[{index}]");
            check_name(&mut error, &format!("{path}.name"), &command.name);
            if !names.insert(command.name.as_str()) {
                error(
                    format!("{path}.name"),
                    format!("another command is already named {:?}", command.name),
                );
            }
            check_command(&mut error, &path, command, &self.preferences);
        }
        let mut names = HashSet::new();
        for (index, widget) in self.widgets.iter().enumerate() {
            let path = format!("widgets[{index}]");
            check_name(&mut error, &format!("{path}.name"), &widget.name);
            if !names.insert(widget.name.as_str()) {
                error(
                    format!("{path}.name"),
                    format!("another widget is already named {:?}", widget.name),
                );
            }
            check_widget(&mut error, &path, widget, &self.preferences);
        }
        let mut names = HashSet::new();
        for (index, tool) in self.tools.iter().enumerate() {
            let path = format!("tools[{index}]");
            check_name(&mut error, &format!("{path}.name"), &tool.name);
            if !names.insert(tool.name.as_str()) {
                error(
                    format!("{path}.name"),
                    format!("another tool is already named {:?}", tool.name),
                );
            }
            check_text(&mut error, &format!("{path}.title"), &tool.title, 64);
            check_tool(&mut error, &path, tool, &self.capabilities);
        }
        if !self.tools.is_empty() && !self.capabilities.ai_tools {
            error(
                "tools".into(),
                "declare \"ai.tools\": true in capabilities to offer tools to the model".into(),
            );
        }
        errors
    }

    /// Whether the plugin works with this app's plugin API.
    pub fn supports_api(&self) -> bool {
        self.engine.matches(&API_VERSION)
    }

    /// Whether the plugin works on the platform this app runs on.
    pub fn supports_current_platform(&self) -> bool {
        self.platforms.contains(&Platform::current())
    }

    /// The command named `name`.
    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|command| command.name == name)
    }

    /// The widget named `name`.
    pub fn widget(&self, name: &str) -> Option<&Widget> {
        self.widgets.iter().find(|widget| widget.name == name)
    }
}

/// `serde_json` appends "at line 3 column 5" to data errors; the path says more.
fn strip_position(message: &str) -> String {
    match message.rfind(" at line ") {
        Some(index) => message[..index].to_owned(),
        None => message.to_owned(),
    }
}

fn check_text(error: &mut impl FnMut(String, String), path: &str, text: &str, max: usize) {
    if text.trim().is_empty() {
        error(path.into(), "must not be empty".into());
    } else if text.chars().count() > max {
        error(path.into(), format!("is longer than {max} characters"));
    }
}

fn check_name(error: &mut impl FnMut(String, String), path: &str, name: &str) {
    if !is_slug(name) || name.len() > 64 {
        error(
            path.into(),
            format!(
                "{name:?} must be lowercase letters and digits with single hyphens between \
                 them, such as \"search-issues\""
            ),
        );
    }
}

fn check_unique<T: PartialEq + Serialize>(
    error: &mut impl FnMut(String, String),
    path: &str,
    values: &[T],
) {
    for (index, value) in values.iter().enumerate() {
        if values[..index].contains(value) {
            let shown = serde_json::to_string(value).unwrap_or_default();
            error(
                format!("{path}[{index}]"),
                format!("{shown} is listed twice"),
            );
        }
    }
}

/// A path to a file of the plugin: relative, inside the plugin folder, PNG or SVG.
fn check_asset(error: &mut impl FnMut(String, String), path: &str, asset: &str) {
    if !is_inside(asset) {
        error(
            path.into(),
            format!(
                "{asset:?} must be a relative path inside the plugin folder, such as \"assets/icon.png\""
            ),
        );
    } else if !has_image_extension(asset) {
        error(path.into(), format!("{asset:?} must be a PNG or SVG file"));
    }
}

/// A relative path that stays inside the plugin folder.
fn is_inside(relative: &str) -> bool {
    !relative.is_empty()
        && !relative.starts_with('/')
        && !relative.starts_with('\\')
        && !relative.contains(':')
        && relative
            .split(['/', '\\'])
            .all(|part| part != ".." && !part.is_empty())
}

/// Lowercase `.png` or `.svg`, as the JSON Schema requires.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "the manifest format allows lowercase extensions only"
)]
fn has_image_extension(asset: &str) -> bool {
    asset.ends_with(".png") || asset.ends_with(".svg")
}

fn check_command(
    error: &mut impl FnMut(String, String),
    path: &str,
    command: &Command,
    plugin_preferences: &[Preference],
) {
    check_text(error, &format!("{path}.title"), &command.title, 64);
    if let Some(icon) = &command.icon {
        check_asset(error, &format!("{path}.icon"), icon);
    }
    for (index, keyword) in command.keywords.iter().enumerate() {
        check_text(error, &format!("{path}.keywords[{index}]"), keyword, 32);
    }
    if command.interval.is_some()
        && !matches!(command.mode, CommandMode::Background | CommandMode::Tray)
    {
        error(
            format!("{path}.interval"),
            format!(
                "only background and tray commands run on an interval, not {} commands",
                command.mode.as_str()
            ),
        );
    }
    if command.arguments.len() > MAX_ARGUMENTS {
        error(
            format!("{path}.arguments"),
            format!("a command takes at most {MAX_ARGUMENTS} arguments"),
        );
    }
    if !command.arguments.is_empty()
        && !matches!(command.mode, CommandMode::View | CommandMode::NoView)
    {
        error(
            format!("{path}.arguments"),
            format!("{} commands take no arguments", command.mode.as_str()),
        );
    }
    let mut names = HashSet::new();
    for (index, argument) in command.arguments.iter().enumerate() {
        let at = format!("{path}.arguments[{index}]");
        if !is_key(&argument.name) {
            error(format!("{at}.name"), key_message(&argument.name));
        }
        if !names.insert(argument.name.as_str()) {
            error(
                format!("{at}.name"),
                format!("another argument is already named {:?}", argument.name),
            );
        }
        check_options(
            error,
            &at,
            argument.kind == ArgumentType::Dropdown,
            &argument.options,
        );
    }
    check_preferences(
        error,
        &format!("{path}.preferences"),
        &command.preferences,
        plugin_preferences,
    );
}

fn check_widget(
    error: &mut impl FnMut(String, String),
    path: &str,
    widget: &Widget,
    plugin_preferences: &[Preference],
) {
    check_text(error, &format!("{path}.title"), &widget.title, 64);
    if widget.sizes.is_empty() {
        error(format!("{path}.sizes"), "list at least one size".into());
    }
    check_unique(error, &format!("{path}.sizes"), &widget.sizes);
    match (widget.kind, &widget.entry) {
        (WidgetKind::Canvas, None) => error(
            format!("{path}.entry"),
            "a canvas widget needs an HTML entry, such as \"assets/clock/index.html\"".into(),
        ),
        (WidgetKind::Canvas, Some(entry)) => {
            if !is_inside(entry) {
                error(
                    format!("{path}.entry"),
                    format!("{entry:?} must be a relative path inside the plugin folder"),
                );
            } else if !has_html_extension(entry) {
                error(
                    format!("{path}.entry"),
                    format!("{entry:?} must be an HTML file"),
                );
            }
        }
        (WidgetKind::Template, Some(_)) => error(
            format!("{path}.entry"),
            "only canvas widgets have an entry; template widgets run dist/widgets/<name>.js".into(),
        ),
        (WidgetKind::Template, None) => {}
    }
    check_preferences(
        error,
        &format!("{path}.preferences"),
        &widget.preferences,
        plugin_preferences,
    );
}

/// Lowercase `.html`, like the other paths of the manifest.
#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "the manifest format allows lowercase extensions only"
)]
fn has_html_extension(path: &str) -> bool {
    path.ends_with(".html")
}

/// Preference and argument names: a letter, then letters, digits, `_` and `-`.
fn is_key(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn key_message(name: &str) -> String {
    format!("{name:?} must start with a letter and contain only letters, digits, \"_\" and \"-\"")
}

fn check_options(
    error: &mut impl FnMut(String, String),
    path: &str,
    dropdown: bool,
    options: &[OptionEntry],
) {
    if dropdown && options.is_empty() {
        error(
            format!("{path}.options"),
            "a dropdown needs at least one option".into(),
        );
    } else if !dropdown && !options.is_empty() {
        error(
            format!("{path}.options"),
            "only dropdowns have options".into(),
        );
    }
    for (index, option) in options.iter().enumerate() {
        if options[..index]
            .iter()
            .any(|other| other.value == option.value)
        {
            error(
                format!("{path}.options[{index}].value"),
                format!("{:?} is listed twice", option.value),
            );
        }
    }
}

fn check_preferences(
    error: &mut impl FnMut(String, String),
    path: &str,
    preferences: &[Preference],
    outer: &[Preference],
) {
    for (index, preference) in preferences.iter().enumerate() {
        let at = format!("{path}[{index}]");
        if !is_key(&preference.name) {
            error(format!("{at}.name"), key_message(&preference.name));
        }
        if preferences[..index]
            .iter()
            .any(|other| other.name == preference.name)
            || outer.iter().any(|other| other.name == preference.name)
        {
            error(
                format!("{at}.name"),
                format!("another preference is already named {:?}", preference.name),
            );
        }
        check_text(error, &format!("{at}.title"), &preference.title, 64);
        let dropdown = preference.kind == PreferenceType::Dropdown;
        check_options(error, &at, dropdown, &preference.options);
        if preference.label.is_some() && preference.kind != PreferenceType::Checkbox {
            error(format!("{at}.label"), "only checkboxes have a label".into());
        }
        let Some(default) = &preference.default else {
            continue;
        };
        let fits = match preference.kind {
            PreferenceType::Password => {
                error(
                    format!("{at}.default"),
                    "a password preference cannot have a default".into(),
                );
                continue;
            }
            PreferenceType::Checkbox => default.is_boolean(),
            PreferenceType::Number => default.is_number(),
            PreferenceType::Dropdown => default.as_str().is_some_and(|value| {
                preference
                    .options
                    .iter()
                    .any(|option| option.value == value)
            }),
            PreferenceType::Text
            | PreferenceType::File
            | PreferenceType::Directory
            | PreferenceType::App => default.is_string(),
        };
        if !fits {
            let expected = match preference.kind {
                PreferenceType::Checkbox => "true or false",
                PreferenceType::Number => "a number",
                PreferenceType::Dropdown => "the value of one of the options",
                _ => "a string",
            };
            error(format!("{at}.default"), format!("must be {expected}"));
        }
    }
}

fn check_tool(
    error: &mut impl FnMut(String, String),
    path: &str,
    tool: &Tool,
    capabilities: &Capabilities,
) {
    match tool.description.as_deref().map(str::trim) {
        Some(description) if !description.is_empty() => {
            check_text(error, &format!("{path}.description"), description, 1024);
        }
        _ => error(
            format!("{path}.description"),
            "describe what the tool does, for the model".into(),
        ),
    }
    if let Some(input) = &tool.input {
        if input.get("type").and_then(serde_json::Value::as_str) != Some("object") {
            error(
                format!("{path}.input"),
                "the input must be a JSON Schema of an object (\"type\": \"object\")".into(),
            );
        } else if let Err(problem) = jsonschema::validator_for(input) {
            error(
                format!("{path}.input"),
                format!("not a valid JSON Schema: {problem}"),
            );
        }
    }
    let declared: Vec<&str> = capabilities
        .describe()
        .into_iter()
        .map(|info| info.key)
        .collect();
    for (index, key) in tool.capabilities.iter().enumerate() {
        if !declared.contains(&key.as_str()) {
            error(
                format!("{path}.capabilities[{index}]"),
                format!("{key:?} is not among the plugin's capabilities"),
            );
        }
    }
}

fn check_capabilities(error: &mut impl FnMut(String, String), capabilities: &Capabilities) {
    for (index, host) in capabilities.network.iter().enumerate() {
        if !is_host_pattern(host) {
            error(
                format!("capabilities.network[{index}]"),
                format!(
                    "{host:?} must be a host name (\"api.example.com\"), a wildcard over its \
                     subdomains (\"*.example.com\") or \"*\", optionally with a port"
                ),
            );
        }
    }
    check_unique(error, "capabilities.network", &capabilities.network);
    for (key, globs) in [
        ("fs.read", &capabilities.fs_read),
        ("fs.write", &capabilities.fs_write),
    ] {
        for (index, glob) in globs.iter().enumerate() {
            let rooted = glob.starts_with('/') || glob == "~" || glob.starts_with("~/");
            if !rooted || glob.split('/').any(|part| part == "..") {
                error(
                    format!("capabilities.{key}[{index}]"),
                    format!(
                        "{glob:?} must be a glob starting with \"~/\" or \"/\", without \"..\""
                    ),
                );
            }
        }
    }
    check_unique(error, "capabilities.clipboard", &capabilities.clipboard);
    for (index, rule) in capabilities.shell.iter().enumerate() {
        let at = format!("capabilities.shell[{index}]");
        if rule.cmd.trim().is_empty() || rule.cmd.contains(char::is_whitespace) {
            error(
                format!("{at}.cmd"),
                "must be one executable name or path, without arguments".into(),
            );
        }
        if let Some(args) = &rule.args
            && let Err(problem) = Regex::new(args)
        {
            error(
                format!("{at}.args"),
                format!("not a valid regular expression: {problem}"),
            );
        }
    }
    for (index, provider) in capabilities.oauth.iter().enumerate() {
        if !is_host_pattern(provider) || provider.contains('*') {
            error(
                format!("capabilities.oauth[{index}]"),
                format!("{provider:?} must be a host name, such as \"github.com\""),
            );
        }
    }
}

/// `example.com`, `*.example.com`, `localhost:8080` or `*`.
pub(crate) fn is_host_pattern(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let (host, port) = match pattern.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (pattern, None),
    };
    if port.is_some_and(|port| port.parse::<u16>().is_err()) {
        return false;
    }
    let host = host.strip_prefix("*.").unwrap_or(host);
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
