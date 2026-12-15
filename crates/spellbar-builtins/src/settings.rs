//! Operating system settings pages (SYS-2): each page of the system settings app is a
//! command that opens it, found by its title and by keywords such as "wlan" or "dark mode".
//! The pages and how they open come from [`spellbar_platform::settings`].

use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, ActionSpec, Icon, ItemKind, Outcome, SectionKind,
};
use spellbar_platform::settings::{self, SettingsPageInfo};

/// The provider ID; item IDs are `settings:<page>`, such as `settings:bluetooth`.
pub const PROVIDER_ID: &str = "settings";

/// The settings pages this system can open.
///
/// On Linux this looks for the desktop's settings programs, so call it off the UI thread.
pub fn commands() -> CommandsProvider {
    provider(&settings::available())
}

fn provider(pages: &[SettingsPageInfo]) -> CommandsProvider {
    let commands = pages.iter().map(command).collect();
    CommandsProvider::new(PROVIDER_ID, SectionKind::Settings, commands).with_scope(
        spellbar_core::ScopeSpec::new(
            "settings",
            "System Settings",
            &["os"],
            spellbar_core::ScopeTarget::provider(PROVIDER_ID),
        )
        .with_icon(Icon::Glyph {
            name: "settings".into(),
        })
        .with_placeholder("Search system settings…"),
    )
}

fn command(page: &SettingsPageInfo) -> Command {
    let id = page.id;
    Command::new(
        id,
        page.title,
        move |_: &str, _: &ActionContext| -> Result<Outcome, ActionError> {
            settings::open(id)?;
            Ok(ActionOutcome::Close.into())
        },
    )
    .with_subtitle(page.subtitle)
    .with_icon(Icon::Glyph {
        name: page.icon.into(),
    })
    .with_keywords(&page.keywords)
    .with_kind(ItemKind::Setting)
    .with_action(ActionSpec::new("open", "Open Settings").with_shortcut("Enter"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use spellbar_core::{RankingSettings, SearchEngine};
    use spellbar_platform::settings::{SettingsPage, SettingsPlatform};
    use spellbar_store::Store;

    use super::*;

    /// Every page of a platform, as if all of them were available.
    fn all_pages(platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
        platform
            .catalogs()
            .iter()
            .flat_map(|catalog| {
                catalog
                    .pages
                    .iter()
                    .map(|page: &SettingsPage| SettingsPageInfo {
                        id: page.id,
                        title: page.title,
                        subtitle: catalog.app,
                        keywords: page.keywords(),
                        icon: page.icon,
                    })
            })
            .collect()
    }

    fn engine(platform: SettingsPlatform) -> SearchEngine {
        let engine = SearchEngine::new(
            Store::open_in_memory().expect("store"),
            RankingSettings::default(),
        );
        engine.register(Arc::new(provider(&all_pages(platform))));
        engine
    }

    /// The IDs of the settings results for `query`, best first.
    fn search(engine: &SearchEngine, query: &str) -> Vec<String> {
        engine
            .search(query, 50)
            .items()
            .map(|result| result.item.id.key().to_owned())
            .collect()
    }

    #[test]
    fn pages_become_setting_items() {
        let pages = all_pages(SettingsPlatform::Windows);
        let count = pages.len();
        let provider = provider(&pages);
        let items = spellbar_core::Provider::items(&provider);
        assert_eq!(items.len(), count);
        let bluetooth = items
            .iter()
            .find(|item| item.id.as_str() == "settings:bluetooth")
            .expect("bluetooth");
        assert_eq!(bluetooth.kind, ItemKind::Setting);
        assert_eq!(bluetooth.subtitle.as_deref(), Some("Settings"));
        assert_eq!(
            bluetooth.icon,
            Icon::Glyph {
                name: "bluetooth".into()
            }
        );
        assert!(bluetooth.keywords.iter().any(|k| k == "pair"));
        assert_eq!(bluetooth.actions[0].title, "Open Settings");
        assert_eq!(
            spellbar_core::Provider::section(&provider),
            SectionKind::Settings
        );
    }

    /// The best result for each query, on each platform.
    #[test]
    fn root_search_finds_the_right_page() {
        // Desktops whose Wi-Fi settings are part of the network settings.
        const WIFI_IN_NETWORK: &[(SettingsPlatform, &str)] = &[
            (SettingsPlatform::Kde, "network"),
            (SettingsPlatform::Cinnamon, "network"),
            (SettingsPlatform::Xfce, "network"),
        ];
        let cases: &[(&str, &[(SettingsPlatform, &str)])] = &[
            ("wifi", WIFI_IN_NETWORK),
            ("wlan", WIFI_IN_NETWORK),
            ("wireless", WIFI_IN_NETWORK),
            ("bluetooth", &[]),
            ("display", &[]),
            ("resolution", &[]),
            ("sound", &[]),
            ("keyboard", &[(SettingsPlatform::Windows, "typing")]),
            ("mouse", &[]),
            ("default apps", &[]),
            ("dark mode", &[]),
            ("battery", &[(SettingsPlatform::Windows, "power")]),
            ("notifications", &[]),
            ("printers", &[]),
            ("accessibility", &[]),
            ("date & time", &[]),
            ("network", &[]),
        ];
        let expected_id = |query: &'static str| match query {
            "wlan" | "wireless" => "wifi",
            "resolution" => "display",
            "dark mode" => "appearance",
            "battery" => "power",
            "date & time" => "date-time",
            "default apps" => "default-apps",
            other => other,
        };
        let mut failures = Vec::new();
        for platform in SettingsPlatform::ALL {
            let engine = engine(platform);
            for (query, exceptions) in cases {
                if platform == SettingsPlatform::Xfce && matches!(*query, "date & time") {
                    continue;
                }
                let expected = exceptions
                    .iter()
                    .find(|(p, _)| *p == platform)
                    .map_or_else(|| expected_id(query), |(_, id)| *id);
                let found = search(&engine, query);
                if found.first().map(String::as_str) != Some(expected) {
                    failures.push(format!(
                        "{platform}: {query:?} found {:?}, expected {expected}",
                        &found[..found.len().min(4)]
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Every icon must be a glyph the bar can draw.
    #[test]
    fn icons_are_known_glyphs() {
        let known = crate::testing::known_glyphs();
        for platform in SettingsPlatform::ALL {
            for page in all_pages(platform) {
                assert!(
                    known.contains(page.icon),
                    "{platform} {}: unknown glyph {:?}",
                    page.id,
                    page.icon
                );
            }
        }
    }
}
