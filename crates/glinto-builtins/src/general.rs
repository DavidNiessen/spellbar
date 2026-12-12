//! General settings in `settings.toml`, a TOML file users may edit by hand until the settings
//! window edits it (SET-1, SET-3).
//!
//! ```toml
//! [bar]
//! pop-to-root-after = 90   # seconds hidden before the bar opens at root search again
//! ```
//!
//! A setting with a problem keeps its default and the problem is reported; the file is only
//! read, never written, so the user's formatting is never touched.

use std::time::Duration;

use glinto_config::ConfigDocument;
use toml_edit::{DocumentMut, Item};

/// How long the bar may stay hidden before it opens at root search again, by default.
pub const DEFAULT_POP_TO_ROOT_AFTER: Duration = Duration::from_secs(90);

/// The general settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeneralSettings {
    /// How long the bar may stay hidden and still open where the user left it (BAR-10).
    /// Zero opens it at root search every time.
    pub pop_to_root_after: Duration,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            pop_to_root_after: DEFAULT_POP_TO_ROOT_AFTER,
        }
    }
}

/// The parsed settings file.
#[derive(Debug, Clone, Default)]
pub struct SettingsFile {
    document: DocumentMut,
    settings: GeneralSettings,
    problems: Vec<String>,
}

impl ConfigDocument for SettingsFile {
    /// The file holds one set of settings.
    type Entry = GeneralSettings;

    fn parse(text: &str) -> Result<Self, String> {
        let document: DocumentMut = text
            .parse()
            .map_err(|error: toml_edit::TomlError| error.to_string())?;
        let mut file = Self {
            document,
            ..Self::default()
        };
        file.read();
        Ok(file)
    }

    fn to_text(&self) -> String {
        self.document.to_string()
    }

    fn entries(&self) -> &[GeneralSettings] {
        std::slice::from_ref(&self.settings)
    }

    fn warnings(&self) -> Vec<String> {
        self.problems.clone()
    }
}

impl SettingsFile {
    /// The settings, with defaults where the file has none or a wrong value.
    pub fn settings(&self) -> GeneralSettings {
        self.settings
    }

    fn read(&mut self) {
        let Some(bar) = self.document.get("bar") else {
            return;
        };
        let Some(bar) = bar.as_table_like() else {
            self.problems.push("`bar` must be a table: [bar]".into());
            return;
        };
        if let Some(value) = bar.get("pop-to-root-after") {
            match seconds(value) {
                Some(after) => self.settings.pop_to_root_after = after,
                None => self.problems.push(format!(
                    "`bar.pop-to-root-after` must be a number of seconds, not {}",
                    value.to_string().trim()
                )),
            }
        }
    }
}

fn seconds(value: &Item) -> Option<Duration> {
    let value = value.as_value()?;
    if let Some(whole) = value.as_integer() {
        return u64::try_from(whole).ok().map(Duration::from_secs);
    }
    value
        .as_float()
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> SettingsFile {
        <SettingsFile as ConfigDocument>::parse(text).expect("parses")
    }

    #[test]
    fn reads_the_delay_with_a_default() {
        assert_eq!(parse("").settings(), GeneralSettings::default());
        let file = parse("[bar]\npop-to-root-after = 0\n");
        assert_eq!(file.settings().pop_to_root_after, Duration::ZERO);
        let file = parse("bar.pop-to-root-after = 2.5\n");
        assert_eq!(
            file.settings().pop_to_root_after,
            Duration::from_millis(2500)
        );
    }

    #[test]
    fn wrong_values_keep_the_default_and_are_reported() {
        for text in [
            "[bar]\npop-to-root-after = -1\n",
            "[bar]\npop-to-root-after = \"soon\"\n",
        ] {
            let file = parse(text);
            assert_eq!(file.settings(), GeneralSettings::default(), "{text}");
            assert_eq!(file.warnings().len(), 1, "{text}");
        }
        assert_eq!(
            parse("bar = 1\n").warnings(),
            ["`bar` must be a table: [bar]"]
        );
    }
}
