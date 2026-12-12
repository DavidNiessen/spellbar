use std::collections::HashSet;

use super::*;

fn pages(platform: SettingsPlatform) -> impl Iterator<Item = &'static SettingsPage> {
    platform
        .catalogs()
        .iter()
        .flat_map(|catalog| catalog.pages.iter())
}

fn is_plain_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace) && !text.contains('/')
}

#[test]
fn page_ids_are_unique_per_platform() {
    for platform in SettingsPlatform::ALL {
        let mut seen = HashSet::new();
        for page in pages(platform) {
            assert!(
                seen.insert(page.id),
                "{platform}: duplicate page {}",
                page.id
            );
            assert!(
                page.id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{platform}: page ID {:?} is not kebab-case",
                page.id
            );
        }
        assert!(seen.len() >= 15, "{platform} has only {} pages", seen.len());
    }
}

#[test]
fn pages_have_titles_icons_and_keywords() {
    for platform in SettingsPlatform::ALL {
        for catalog in platform.catalogs() {
            assert!(!catalog.app.is_empty());
            for page in catalog.pages {
                assert_eq!(page.title.trim(), page.title, "{platform} {}", page.id);
                assert!(!page.title.is_empty(), "{platform} {}", page.id);
                assert!(!page.icon.is_empty(), "{platform} {}", page.id);
                let keywords = page.keywords();
                assert!(
                    !keywords.is_empty(),
                    "{platform} {} has no keywords",
                    page.id
                );
                for keyword in keywords {
                    assert!(
                        !keyword.is_empty()
                            && keyword.trim() == keyword
                            && keyword.to_lowercase() == keyword,
                        "{platform} {}: keyword {keyword:?} must be lowercase and trimmed",
                        page.id
                    );
                }
            }
        }
    }
}

#[test]
fn keywords_are_deduplicated() {
    let page = SettingsPage {
        id: "test",
        title: "Test",
        keywords: &[&["a", "b"], &["b", "c"]],
        icon: "settings",
        target: Target::MsSettings("test"),
    };
    assert_eq!(page.keywords(), ["a", "b", "c"]);
}

#[test]
fn targets_fit_their_platform() {
    for platform in SettingsPlatform::ALL {
        for page in pages(platform) {
            let ok = match (platform, page.target) {
                (SettingsPlatform::MacOs, Target::MacPane { pane, legacy }) => {
                    [Some(pane), legacy].into_iter().flatten().all(|pane| {
                        pane.starts_with("com.apple.")
                            && crate::shell::validate_url(&format!(
                                "x-apple.systempreferences:{pane}"
                            ))
                            .is_ok()
                    })
                }
                (SettingsPlatform::Windows, Target::MsSettings(name)) => {
                    is_plain_word(name)
                        && !name.contains(':')
                        && crate::shell::validate_url(&format!("ms-settings:{name}")).is_ok()
                }
                (SettingsPlatform::Windows, Target::WindowsTool { program, args }) => {
                    is_plain_word(program)
                        && [".exe", ".msc"].iter().any(|ext| program.ends_with(ext))
                        && args.iter().all(|arg| {
                            !arg.is_empty()
                                && !arg.contains(char::is_whitespace)
                                && !arg.contains('"')
                        })
                }
                (SettingsPlatform::Gnome, Target::Gnome { args, fallback }) => {
                    [Some(args), fallback]
                        .into_iter()
                        .flatten()
                        .all(|args| !args.is_empty() && args.iter().all(|a| is_plain_word(a)))
                }
                (SettingsPlatform::Kde, Target::Kde { module, plasma5 }) => [Some(module), plasma5]
                    .into_iter()
                    .flatten()
                    .all(|m| m.starts_with("kcm_") && is_plain_word(m)),
                (SettingsPlatform::Cinnamon, Target::Cinnamon(module)) => is_plain_word(module),
                (
                    SettingsPlatform::Cinnamon | SettingsPlatform::Xfce,
                    Target::Program { program, args },
                ) => is_plain_word(program) && args.iter().all(|a| is_plain_word(a)),
                _ => false,
            };
            assert!(ok, "{platform} {}: bad target {:?}", page.id, page.target);
        }
    }
}

/// A rough stand-in for root search: the page whose title or keywords contain the query.
fn find(platform: SettingsPlatform, query: &str) -> Vec<&'static str> {
    let query = query.to_lowercase();
    pages(platform)
        .filter(|page| {
            page.title.to_lowercase().contains(&query)
                || page.keywords().iter().any(|k| k.contains(&query))
        })
        .map(|page| page.id)
        .collect()
}

#[test]
fn common_pages_are_found_on_every_platform() {
    let everywhere = [
        "bluetooth",
        "display",
        "wifi",
        "wlan",
        "wireless",
        "sound",
        "volume",
        "keyboard",
        "default apps",
        "night light",
        "dark mode",
        "resolution",
        "battery",
        "mouse",
        "touchpad",
        "network",
        "printers",
        "notifications",
        "accessibility",
        "wallpaper",
        "language",
        "autostart",
    ];
    // Pages that some desktops do not have.
    let missing: &[(SettingsPlatform, &[&str])] = &[
        (SettingsPlatform::Kde, &[]),
        (SettingsPlatform::Xfce, &["night light"]),
    ];
    let more = ["date", "time zone", "privacy", "users", "updates"];
    let missing_more: &[(SettingsPlatform, &[&str])] = &[
        (SettingsPlatform::Gnome, &["updates", "autostart"]),
        (SettingsPlatform::Kde, &["privacy"]),
        (SettingsPlatform::Cinnamon, &["updates"]),
        (
            SettingsPlatform::Xfce,
            &[
                "date",
                "time zone",
                "privacy",
                "users",
                "updates",
                "language",
            ],
        ),
    ];
    for platform in SettingsPlatform::ALL {
        let skip: Vec<&str> = missing
            .iter()
            .chain(missing_more)
            .filter(|(p, _)| *p == platform)
            .flat_map(|(_, queries)| queries.iter().copied())
            .collect();
        for query in everywhere.iter().chain(&more) {
            if skip.contains(query) {
                continue;
            }
            assert!(
                !find(platform, query).is_empty(),
                "{platform}: nothing found for {query:?}"
            );
        }
    }
}

#[test]
fn wifi_finds_the_wifi_page() {
    for platform in SettingsPlatform::ALL {
        for query in ["wifi", "wlan", "wireless", "wi-fi"] {
            let found = find(platform, query);
            assert!(
                found.contains(&"wifi") || found.contains(&"network"),
                "{platform}: {query:?} found {found:?}"
            );
        }
    }
}

#[test]
fn recognizes_linux_desktops() {
    let cases = [
        ("GNOME", Some(SettingsPlatform::Gnome)),
        ("ubuntu:GNOME", Some(SettingsPlatform::Gnome)),
        ("pop:GNOME", Some(SettingsPlatform::Gnome)),
        ("GNOME-Classic:GNOME", Some(SettingsPlatform::Gnome)),
        ("KDE", Some(SettingsPlatform::Kde)),
        ("plasma", Some(SettingsPlatform::Kde)),
        ("X-Cinnamon", Some(SettingsPlatform::Cinnamon)),
        ("cinnamon", Some(SettingsPlatform::Cinnamon)),
        ("XFCE", Some(SettingsPlatform::Xfce)),
        ("xfce", Some(SettingsPlatform::Xfce)),
        ("COSMIC", None),
        ("Pantheon", None),
        ("", None),
        (":", None),
    ];
    for (value, expected) in cases {
        assert_eq!(
            SettingsPlatform::from_linux_desktop(value),
            expected,
            "{value:?}"
        );
    }
}

#[test]
fn finds_pages_by_id() {
    let (catalog, page) = SettingsPlatform::Windows
        .page("device-manager")
        .expect("device manager");
    assert_eq!(catalog.app, "Windows Tools");
    assert_eq!(page.title, "Device Manager");
    assert!(SettingsPlatform::Gnome.page("device-manager").is_none());
}

#[test]
fn open_rejects_unknown_pages() {
    assert!(open("no-such-page").is_err());
}
