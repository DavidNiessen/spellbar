use std::time::Duration;

use spellbar_config::{ConfigDocument, ConfigStore, SaveError, UserFile};

use super::*;

fn parse(text: &str) -> SettingsFile {
    <SettingsFile as ConfigDocument>::parse(text).expect("parses")
}

fn override_keys(file: &SettingsFile) -> Vec<&str> {
    file.overrides()
        .iter()
        .map(|entry| entry.key.as_str())
        .collect()
}

fn keys_of(file: &SettingsFile) -> Vec<&str> {
    file.problems()
        .iter()
        .map(|problem| problem.key.as_str())
        .collect()
}

#[test]
fn an_empty_file_has_the_defaults() {
    let file = parse("");
    assert_eq!(*file.settings(), Settings::default());
    assert!(file.problems().is_empty());
    let settings = file.settings();
    assert_eq!(settings.bar.hotkey, "Alt+Space");
    assert_eq!(settings.bar.pop_to_root_after(), DEFAULT_POP_TO_ROOT_AFTER);
    assert!(settings.general.show_in_tray);
    assert!(settings.general.check_for_updates);
    assert!(settings.clipboard.history && settings.clipboard.ignore_passwords);
    assert_eq!(
        settings.clipboard.retention(),
        Some(Duration::from_hours(30 * 24))
    );
    assert_eq!(settings.advanced.log_level, LogLevel::Info);
    assert!(!settings.ai.download_model);
}

#[test]
fn reads_every_setting() {
    let file = parse(
        r#"
[general]
launch-at-login = true
show-in-tray = false
check-for-updates = false

[appearance]
theme = "dark"
reduce-motion = true

[bar]
hotkey = "super+shift+space"
pop-to-root-after = 2.5

[fallbacks]
order = ["quicklinks:github", "web:search", "web:search"]
disabled = ["web:translate"]

[clipboard]
history = false
keep-days = 0
max-items = 50
exclude-apps = [" org.example.Vault ", ""]
ignore-passwords = false
recognize-text = false

[files]
roots = ["~", "/srv/projects"]
include-hidden = true
contents-in-root = true
content-index = false
system-content-search = false
content-kinds = ["pdf", "images"]
content-max-mb = 5
content-excluded = ["~/Private"]
pause-on-battery = false

[automations]
shortcuts-in-root = false

[window-management]
gap = 8

[ai]
download-model = true
model = "chat-mini"
context-length = 4096
threads = 4
gpu = false
idle-minutes = 0
memory-limit-gb = 6
keep-chats = false

[advanced]
log-level = "debug"
"#,
    );
    assert!(file.problems().is_empty(), "{:?}", file.problems());
    let s = file.settings();
    assert!(s.general.launch_at_login && !s.general.show_in_tray);
    assert!(!s.general.check_for_updates);
    assert_eq!(s.appearance.theme, Theme::Dark);
    assert!(s.appearance.reduce_motion);
    assert_eq!(s.bar.hotkey, canonical("Shift+Super+Space"));
    assert_eq!(s.bar.pop_to_root_after(), Duration::from_millis(2500));
    // Duplicates are dropped.
    assert_eq!(s.fallbacks.order, ["quicklinks:github", "web:search"]);
    assert_eq!(s.fallbacks.disabled, ["web:translate"]);
    assert!(!s.clipboard.history && !s.clipboard.ignore_passwords);
    assert_eq!(s.clipboard.retention(), None);
    assert_eq!(s.clipboard.max_items, 50);
    assert_eq!(s.clipboard.exclude_apps, ["org.example.Vault"]);
    assert_eq!(s.files.roots, ["~", "/srv/projects"]);
    assert!(s.files.include_hidden);
    assert!(s.files.contents_in_root);
    assert!(!s.files.content_index && !s.files.system_content_search);
    assert_eq!(s.files.content_kinds, ["pdf", "images"]);
    assert_eq!(s.files.content_max_mb, 5);
    assert_eq!(s.files.content_excluded, ["~/Private"]);
    assert!(!s.files.pause_on_battery);
    assert!(!s.clipboard.recognize_text);
    assert!(!s.automations.shortcuts_in_root);
    assert_eq!(s.window_management.gap, 8);
    assert!(s.ai.download_model);
    assert_eq!(s.ai.model, "chat-mini");
    assert_eq!(
        (
            s.ai.context_length,
            s.ai.threads,
            s.ai.idle_minutes,
            s.ai.memory_limit_gb
        ),
        (4096, 4, 0, 6)
    );
    assert!(!s.ai.gpu && !s.ai.keep_chats);
    assert_eq!(s.advanced.log_level, LogLevel::Debug);
}

/// The canonical spelling of a hotkey on this platform.
fn canonical(text: &str) -> String {
    text.parse::<Hotkey>().expect("valid").to_string()
}

#[test]
fn an_empty_hotkey_means_none() {
    let file = parse("[bar]\nhotkey = \"\"\n");
    assert_eq!(file.settings().bar.hotkey, "");
    assert_eq!(file.settings().bar.hotkey(), None);
}

#[test]
fn wrong_values_keep_their_default_and_are_reported_by_key() {
    let file = parse(
        r#"
unknown-top = 1
[general]
launch-at-login = "yes"
[appearance]
theme = "blue"
[bar]
hotkey = "T"
pop-to-root-after = -1
favourite-color = "green"
[fallbacks]
order = ["no-colon"]
[clipboard]
max-items = 0
keep-days = 99999
exclude-apps = "vault"
[files]
roots = ["relative/path"]
[window-management]
gap = 65
[advanced]
log-level = 3
[plugins]
x = 1
"#,
    );
    assert_eq!(*file.settings(), Settings::default());
    assert_eq!(
        keys_of(&file),
        [
            "general.launch-at-login",
            "appearance.theme",
            "bar.hotkey",
            "bar.pop-to-root-after",
            "fallbacks.order",
            "clipboard.keep-days",
            "clipboard.max-items",
            "clipboard.exclude-apps",
            "files.roots",
            "window-management.gap",
            "advanced.log-level",
            "unknown-top",
            "bar.favourite-color",
            "plugins.x",
        ]
    );
    let message = |key: &str| {
        file.problems()
            .iter()
            .find(|problem| problem.key == key)
            .map(|problem| problem.message.clone())
            .expect("reported")
    };
    assert_eq!(
        message("clipboard.max-items"),
        "must be a whole number from 1 to 100000, not 0"
    );
    assert_eq!(
        message("appearance.theme"),
        "must be \"system\", \"light\" or \"dark\", not \"blue\""
    );
    assert!(message("bar.hotkey").contains("Ctrl, Alt or Super"));
}

#[test]
fn a_table_that_is_not_a_table_is_reported_once() {
    let file = parse("bar = 1\n");
    assert_eq!(keys_of(&file), ["bar"]);
    assert_eq!(file.problems()[0].message, "must be a table: [bar]");
    // Dotted keys and inline tables are tables.
    let file = parse("bar.pop-to-root-after = 3\nclipboard = { max-items = 7 }\n");
    assert!(file.problems().is_empty());
    assert_eq!(file.settings().clipboard.max_items, 7);
}

#[test]
fn edits_keep_comments_and_unknown_keys() {
    let text = "\
# My settings
[bar]
# How long the bar remembers where I was.
pop-to-root-after = 90 # seconds
mystery = true

[clipboard] # privacy
max-items = 10
";
    let mut file = parse(text);
    file.apply(&SettingChange::PopToRootAfter(30.0))
        .expect("valid");
    file.apply(&SettingChange::MaxItems(500)).expect("valid");
    file.apply(&SettingChange::Theme(Theme::Light))
        .expect("valid");
    file.apply(&SettingChange::ExcludeApps(vec![
        "a".into(),
        "b".into(),
        "c".into(),
    ]))
    .expect("valid");
    let written = file.to_text();
    assert_eq!(
        written,
        "\
# My settings
[bar]
# How long the bar remembers where I was.
pop-to-root-after = 30 # seconds
mystery = true

[clipboard] # privacy
max-items = 500
exclude-apps = [
  \"a\",
  \"b\",
  \"c\",
]

[appearance]
theme = \"light\"
"
    );
    // The written text reads back the same.
    let again = parse(&written);
    assert_eq!(again.settings(), file.settings());
    assert_eq!(again.settings().appearance.theme, Theme::Light);
}

#[test]
fn plugins_can_be_turned_off() {
    let mut file = parse("[plugins]\ndev-folders = [\"~/plugins\"]\n");
    file.apply(&SettingChange::DisabledPlugins(vec!["acme.issues".into()]))
        .expect("valid");
    assert_eq!(file.settings().plugins.disabled, ["acme.issues"]);
    assert!(file.to_text().contains("disabled = [\"acme.issues\"]"));
    // Turning the last one back on removes the key.
    file.apply(&SettingChange::DisabledPlugins(Vec::new()))
        .expect("valid");
    assert!(file.settings().plugins.disabled.is_empty());
    assert!(!file.to_text().contains("disabled"), "{}", file.to_text());
}

#[test]
fn a_new_file_starts_with_the_header() {
    let mut file = SettingsFile::default();
    file.apply(&SettingChange::LaunchAtLogin(true))
        .expect("valid");
    let written = file.to_text();
    assert!(written.starts_with("# Spellbar settings."), "{written}");
    assert!(
        written.ends_with("[general]\nlaunch-at-login = true\n"),
        "{written}"
    );
}

#[test]
fn invalid_edits_are_refused_and_change_nothing() {
    let mut file = parse("[bar]\npop-to-root-after = 5\n");
    let before = file.to_text();
    for change in [
        SettingChange::PopToRootAfter(-3.0),
        SettingChange::MaxItems(0),
        SettingChange::WindowGap(MAX_GAP + 1),
        SettingChange::Hotkey("Q".into()),
        SettingChange::FileRoots(vec!["relative".into()]),
        SettingChange::FallbackOrder(vec!["nope".into()]),
    ] {
        assert!(
            matches!(file.apply(&change), Err(EditError::Invalid(_))),
            "{change:?}"
        );
    }
    assert_eq!(file.to_text(), before);
    assert_eq!(
        parse("bar = 3\n").apply(&SettingChange::Hotkey("Ctrl+K".into())),
        Err(EditError::Malformed(
            "`bar` in the settings file is not a table; fix it by hand first".into()
        ))
    );
}

#[test]
fn hotkeys_are_written_canonically_and_roots_removed_when_empty() {
    let mut file = parse("[files]\nroots = [\"~/code\"]\n");
    file.apply(&SettingChange::Hotkey("ctrl+alt+k".into()))
        .expect("valid");
    assert_eq!(file.settings().bar.hotkey, "Ctrl+Alt+K");
    assert!(file.to_text().contains("hotkey = \"Ctrl+Alt+K\""));
    file.apply(&SettingChange::Hotkey(String::new()))
        .expect("none is fine");
    assert_eq!(file.settings().bar.hotkey(), None);
    file.apply(&SettingChange::FileRoots(Vec::new()))
        .expect("valid");
    assert!(!file.to_text().contains("roots"));
    assert!(file.settings().files.roots.is_empty());
}

#[test]
fn whole_seconds_are_written_as_integers() {
    let mut file = parse("");
    file.apply(&SettingChange::PopToRootAfter(45.0))
        .expect("valid");
    assert!(file.to_text().contains("pop-to-root-after = 45\n"));
    file.apply(&SettingChange::PopToRootAfter(1.5))
        .expect("valid");
    assert!(file.to_text().contains("pop-to-root-after = 1.5\n"));
}

#[test]
fn changes_are_serialised_with_their_setting_name() {
    let json = serde_json::to_string(&SettingChange::MaxItems(5)).expect("serialises");
    assert_eq!(json, r#"{"setting":"maxItems","value":5}"#);
    let back: SettingChange =
        serde_json::from_str(r#"{"setting":"theme","value":"dark"}"#).expect("parses");
    assert_eq!(back, SettingChange::Theme(Theme::Dark));
    assert_eq!(SettingChange::WindowGap(2).key(), "window-management.gap");
    assert_eq!(
        SettingChange::DownloadModel(true).key(),
        "ai.download-model"
    );
    assert_eq!(
        SettingChange::ContextLength(2048).key(),
        "ai.context-length"
    );
}

#[test]
fn ai_settings_are_checked_and_written() {
    let mut file =
        SettingsFile::parse("[ai]\ncontext-length = 100\nthreads = 999\n").expect("parses");
    assert_eq!(file.settings().ai.context_length, DEFAULT_CONTEXT_LENGTH);
    assert_eq!(file.settings().ai.threads, 0);
    assert_eq!(file.problems().len(), 2, "{:?}", file.problems());
    file.apply(&SettingChange::AiModel("chat-mini".into()))
        .expect("valid");
    file.apply(&SettingChange::ContextLength(16384))
        .expect("valid");
    file.apply(&SettingChange::AiGpu(false)).expect("valid");
    let text = file.to_text();
    assert!(text.contains("model = \"chat-mini\""), "{text}");
    assert!(text.contains("context-length = 16384"), "{text}");
    assert!(file.apply(&SettingChange::ContextLength(10)).is_err());
    file.apply(&SettingChange::AiModel(String::new()))
        .expect("valid");
    assert!(!file.to_text().contains("model ="));
}

#[test]
fn notes_and_focus_settings_are_checked_and_written() {
    let mut file = SettingsFile::parse(
        "[notes]\nfolder = \"relative/notes\"\n[focus]\ndefault-minutes = 0\nblocked-apps = \"hide\"\n",
    )
    .expect("parses");
    assert_eq!(file.settings().notes.folder, "");
    assert!(file.settings().notes.in_root);
    assert_eq!(file.settings().focus.default_minutes, 25);
    assert_eq!(
        file.settings().focus.blocked_apps,
        crate::focus::BlockedApps::Minimize
    );
    assert_eq!(file.problems().len(), 3, "{:?}", file.problems());
    file.apply(&SettingChange::NotesFolder("~/Notes".into()))
        .expect("valid");
    file.apply(&SettingChange::NotesInRoot(false))
        .expect("valid");
    file.apply(&SettingChange::FocusMinutes(50)).expect("valid");
    file.apply(&SettingChange::FocusPreset("none".into()))
        .expect("valid");
    file.apply(&SettingChange::FocusBlockedApps(
        crate::focus::BlockedApps::Warn,
    ))
    .expect("valid");
    file.apply(&SettingChange::FocusDoNotDisturb(false))
        .expect("valid");
    file.apply(&SettingChange::FocusBar(false)).expect("valid");
    let settings = file.settings();
    assert_eq!(settings.notes.folder, "~/Notes");
    assert!(!settings.notes.in_root);
    assert_eq!(settings.focus.default_minutes, 50);
    assert_eq!(settings.focus.preset, "none");
    assert_eq!(settings.focus.blocked_apps, crate::focus::BlockedApps::Warn);
    assert!(!settings.focus.do_not_disturb && !settings.focus.focus_bar);
    let text = file.to_text();
    assert!(text.contains("blocked-apps = \"warn\""), "{text}");
    assert!(file.apply(&SettingChange::FocusMinutes(0)).is_err());
    assert!(
        file.apply(&SettingChange::NotesFolder("not/absolute".into()))
            .is_err()
    );
    file.apply(&SettingChange::NotesFolder(String::new()))
        .expect("valid");
    assert!(!file.to_text().contains("folder ="));
}

#[test]
fn the_store_round_trips_through_the_disk_and_refuses_a_broken_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("settings.toml");
    let store = ConfigStore::<SettingsFile>::open(UserFile::new(&path));
    store
        .edit(|file| file.apply(&SettingChange::WindowGap(12)))
        .expect("saved");
    let reopened = ConfigStore::<SettingsFile>::open(UserFile::new(&path));
    assert_eq!(
        reopened.read(|file| file.settings().window_management.gap),
        12
    );

    std::fs::write(&path, "[bar\n").expect("broken by hand");
    let broken = ConfigStore::<SettingsFile>::open(UserFile::new(&path));
    assert!(broken.error().is_some());
    assert!(matches!(
        broken.edit(|file| file.apply(&SettingChange::WindowGap(1))),
        Err(SaveError::Invalid(_))
    ));
    assert_eq!(std::fs::read_to_string(&path).expect("readable"), "[bar\n");
}

#[test]
fn roots_expand_the_home_folder() {
    let home = std::path::Path::new("/home/ada");
    assert_eq!(expand_root("~", Some(home)), home);
    assert_eq!(expand_root("~/code", Some(home)), home.join("code"));
    assert_eq!(
        expand_root("/srv", Some(home)),
        std::path::PathBuf::from("/srv")
    );
    assert!(is_root_path("C:\\Users") && is_root_path("\\\\server\\share"));
    assert!(!is_root_path("code") && !is_root_path("~code"));
}

#[test]
fn reads_and_edits_the_developer_settings() {
    let mut file = parse(
        "[developer]\nproject-roots = [\"~/code\", \"/srv/git\"]\neditor = \" Zed \"\nterminal = 3\n",
    );
    let developer = &file.settings().developer;
    assert_eq!(developer.project_roots, vec!["~/code", "/srv/git"]);
    assert_eq!(developer.editor, "Zed");
    assert_eq!(developer.terminal, "");
    assert_eq!(keys_of(&file), vec!["developer.terminal"]);
    assert!(matches!(
        file.apply(&SettingChange::ProjectRoots(vec!["code".into()])),
        Err(EditError::Invalid(_))
    ));
    file.apply(&SettingChange::Terminal("kitty".into()))
        .expect("valid");
    file.apply(&SettingChange::Editor(String::new()))
        .expect("valid");
    assert_eq!(file.settings().developer.terminal, "kitty");
    assert!(!file.to_text().contains("editor"));
    file.apply(&SettingChange::ProjectRoots(Vec::new()))
        .expect("valid");
    assert!(file.settings().developer.project_roots.is_empty());
}

#[test]
fn browser_history_stays_out_of_root_search_by_default() {
    let mut file = parse("");
    assert!(file.settings().browsers.bookmarks_in_root);
    assert!(!file.settings().browsers.history_in_root);
    file.apply(&SettingChange::HistoryInRoot(true))
        .expect("valid");
    assert!(
        file.to_text()
            .contains("[browsers]\nhistory-in-root = true")
    );
    assert!(file.settings().browsers.history_in_root);
}

#[test]
fn reads_and_edits_the_contact_and_calendar_settings() {
    let mut file = parse(
        "[contacts]\nenabled = false\nfolders = [\"~/.contacts\"]\n\n[calendar]\nfolders = [\"relative\"]\nhidden = [\"work\", 3]\n",
    );
    let settings = file.settings();
    assert!(!settings.contacts.enabled);
    assert_eq!(settings.contacts.folders, vec!["~/.contacts"]);
    assert!(settings.calendar.enabled);
    assert!(settings.calendar.folders.is_empty());
    assert!(settings.calendar.hidden.is_empty());
    assert_eq!(keys_of(&file), vec!["calendar.folders", "calendar.hidden"]);
    file.apply(&SettingChange::HiddenCalendars(vec!["work".into()]))
        .expect("valid");
    file.apply(&SettingChange::CalendarFolders(vec!["~/.calendars".into()]))
        .expect("valid");
    file.apply(&SettingChange::ContactsEnabled(true))
        .expect("valid");
    file.apply(&SettingChange::ContactFolders(Vec::new()))
        .expect("valid");
    let settings = file.settings();
    assert!(settings.contacts.enabled);
    assert!(settings.contacts.folders.is_empty());
    assert_eq!(settings.calendar.hidden, vec!["work"]);
    assert_eq!(settings.calendar.folders, vec!["~/.calendars"]);
    assert!(matches!(
        file.apply(&SettingChange::ContactFolders(vec!["contacts".into()])),
        Err(EditError::Invalid(_))
    ));
}

#[test]
fn the_theme_is_chosen_by_id() {
    let mut file = parse("[appearance]\ntheme = \"dark\"\n");
    assert_eq!(file.settings().appearance.theme_id, DEFAULT_THEME_ID);
    file.apply(&SettingChange::ThemeId("spellbar.paper".into()))
        .expect("valid");
    assert_eq!(
        file.to_text(),
        "[appearance]\ntheme = \"dark\"\ntheme-id = \"spellbar.paper\"\n"
    );
    assert_eq!(file.settings().appearance.theme_id, "spellbar.paper");
    // The default theme leaves the file as it was.
    file.apply(&SettingChange::ThemeId(DEFAULT_THEME_ID.into()))
        .expect("valid");
    assert_eq!(file.to_text(), "[appearance]\ntheme = \"dark\"\n");
    // Something that is not a theme ID is refused and, by hand, reported.
    assert!(
        file.apply(&SettingChange::ThemeId("My Theme".into()))
            .is_err()
    );
    let bad = parse("[appearance]\ntheme-id = \"My Theme\"\n");
    assert_eq!(bad.settings().appearance.theme_id, DEFAULT_THEME_ID);
    assert_eq!(bad.problems()[0].key, "appearance.theme-id");
    assert!(is_theme_id("acme.midnight-blue"));
    assert!(!is_theme_id("acme"));
    assert!(!is_theme_id("acme.-x"));
}

#[test]
fn reads_and_edits_the_bar_size_and_compact_mode() {
    let file = parse("");
    assert_eq!(file.settings().bar.size, BarSize::Default);
    assert!(!file.settings().bar.compact);

    let file = parse("[bar]\nsize = \"larger\"\ncompact = true\n");
    assert!(file.problems().is_empty(), "{:?}", file.problems());
    assert_eq!(file.settings().bar.size, BarSize::Larger);
    assert!(file.settings().bar.compact);
    assert!((BarSize::Larger.width() - 920.0).abs() < f64::EPSILON);
    assert!((BarSize::Default.scale() - 1.0).abs() < f64::EPSILON);
    assert!((BarSize::Large.scale() - 840.0 / 760.0).abs() < 1e-9);

    let file = parse("[bar]\nsize = \"huge\"\ncompact = 1\n");
    assert_eq!(file.settings().bar.size, BarSize::Default);
    assert_eq!(keys_of(&file), ["bar.size", "bar.compact"]);

    let mut file = parse("[bar]\nsize = \"large\" # bigger\n");
    file.apply(&SettingChange::BarSize(BarSize::Default))
        .expect("size");
    file.apply(&SettingChange::CompactBar(true))
        .expect("compact");
    let text = file.to_text();
    assert!(text.contains("size = \"default\" # bigger"), "{text}");
    assert!(text.contains("compact = true"), "{text}");
}

#[test]
fn search_history_is_on_until_turned_off() {
    assert!(parse("").settings().bar.search_history);
    let mut file = parse("[bar]\nsearch-history = false\n");
    assert!(!file.settings().bar.search_history);
    file.apply(&SettingChange::SearchHistory(true))
        .expect("history");
    assert!(file.to_text().contains("search-history = true"));
}

#[test]
fn context_awareness_is_on_until_turned_off() {
    assert!(parse("").settings().bar.context_awareness);
    let mut file = parse("[bar]\ncontext-awareness = false\n");
    assert!(!file.settings().bar.context_awareness);
    file.apply(&SettingChange::ContextAwareness(true))
        .expect("context");
    assert!(file.to_text().contains("context-awareness = true"));
}

#[test]
fn the_hyper_key_is_off_until_turned_on() {
    let defaults = parse("").settings().hyper_key;
    assert!(!defaults.enabled);
    assert_eq!(defaults.key, HyperTriggerKey::CapsLock);
    assert_eq!(defaults.quick_press, HyperQuickPress::Escape);

    let file = parse("[hyper-key]\nenabled = true\nkey = \"right-alt\"\nquick-press = \"none\"\n");
    assert!(file.problems().is_empty(), "{:?}", file.problems());
    let hyper = file.settings().hyper_key;
    assert!(hyper.enabled);
    assert_eq!(hyper.key, HyperTriggerKey::RightAlt);
    assert_eq!(hyper.quick_press, HyperQuickPress::None);

    let file = parse("[hyper-key]\nkey = \"fn\"\nquick-press = \"tab\"\n");
    assert_eq!(keys_of(&file), ["hyper-key.key", "hyper-key.quick-press"]);

    let mut file = parse("");
    file.apply(&SettingChange::HyperKey(true)).expect("on");
    file.apply(&SettingChange::HyperTrigger(HyperTriggerKey::RightMeta))
        .expect("key");
    file.apply(&SettingChange::HyperQuickPress(HyperQuickPress::None))
        .expect("quick press");
    let text = file.to_text();
    assert!(
        text.contains("[hyper-key]\nenabled = true\nkey = \"right-meta\"\nquick-press = \"none\""),
        "{text}"
    );
}

#[test]
fn content_kinds_must_be_known() {
    let file = parse("[files]\ncontent-kinds = [\"pdf\", \"videos\"]\ncontent-max-mb = 0\n");
    assert_eq!(
        keys_of(&file),
        ["files.content-kinds", "files.content-max-mb"]
    );
    assert_eq!(file.settings().files, Files::default());
    let mut file = parse("");
    file.apply(&SettingChange::ContentKinds(vec![
        "text".into(),
        "code".into(),
    ]))
    .expect("apply");
    assert_eq!(file.settings().files.content_kinds, ["text", "code"]);
    assert!(
        file.apply(&SettingChange::ContentKinds(vec!["movies".into()]))
            .is_err()
    );
}

const OVERRIDES: &str = r#"[bar]
hotkey = "Alt+Space"
compact = false

[clipboard]
max-items = 500

[os.macos.bar]
hotkey = "Super+Space" # the Mac way

[os.linux.bar]
compact = true

[os.linux.clipboard]
max-items = "lots"

[os.windows.bar]
hotkey = "Ctrl+Space"
volume = 11

[os.amiga.bar]
hotkey = "F1"
"#;

#[test]
fn per_os_overrides_win_on_their_system() {
    let mac = SettingsFile::parse_for(OVERRIDES, "macos").expect("parses");
    assert_eq!(mac.os(), "macos");
    assert_eq!(mac.settings().bar.hotkey, canonical("Super+Space"));
    assert!(!mac.settings().bar.compact);
    assert_eq!(mac.settings().clipboard.max_items, 500);
    assert_eq!(
        mac.overrides(),
        [Override {
            key: "bar.hotkey".into(),
            layer: OverrideLayer::Os
        }]
    );

    let linux = SettingsFile::parse_for(OVERRIDES, "linux").expect("parses");
    assert_eq!(linux.settings().bar.hotkey, "Alt+Space");
    assert!(linux.settings().bar.compact);
    // A bad override keeps the default, not the shared value, and says where it is.
    assert_eq!(linux.settings().clipboard.max_items, DEFAULT_MAX_ITEMS);
    let problem = linux
        .problems()
        .iter()
        .find(|problem| problem.key == "clipboard.max-items")
        .expect("reported");
    assert!(
        problem.message.starts_with("in [os.linux.clipboard]: "),
        "{}",
        problem.message
    );
    assert_eq!(
        override_keys(&linux),
        ["bar.compact", "clipboard.max-items"]
    );

    // Unknown keys and systems are reported for every system, wherever the file is read.
    let keys = keys_of(&mac);
    assert!(keys.contains(&"os.windows.bar.volume"), "{keys:?}");
    assert!(keys.contains(&"os.amiga"), "{keys:?}");
    assert!(!keys.contains(&"clipboard.max-items"), "{keys:?}");
}

#[test]
fn edits_go_where_the_value_comes_from() {
    let mut mac = SettingsFile::parse_for(OVERRIDES, "macos").expect("parses");
    mac.apply(&SettingChange::Hotkey("Super+Shift+Space".into()))
        .expect("saved");
    let text = mac.to_text();
    assert!(
        text.contains(&format!(
            "[os.macos.bar]\nhotkey = \"{}\" # the Mac way",
            canonical("Shift+Super+Space")
        )),
        "{text}"
    );
    assert!(text.contains("[bar]\nhotkey = \"Alt+Space\""), "{text}");
    assert_eq!(mac.settings().bar.hotkey, canonical("Shift+Super+Space"));

    // Not overridden on macOS: the shared table changes.
    mac.apply(&SettingChange::CompactBar(true)).expect("saved");
    assert!(
        mac.to_text()
            .contains("[bar]\nhotkey = \"Alt+Space\"\ncompact = true")
    );

    // Removing the override brings back the shared value and drops the empty table.
    assert!(mac.remove_override("bar.hotkey").expect("removed"));
    assert_eq!(mac.settings().bar.hotkey, "Alt+Space");
    assert!(mac.overrides().is_empty());
    assert!(!mac.to_text().contains("os.macos"), "{}", mac.to_text());
    assert!(
        !mac.remove_override("bar.hotkey")
            .expect("nothing to remove")
    );
    assert!(mac.remove_override("bar.nonsense").is_err());
    // The other systems' overrides stay.
    assert!(mac.to_text().contains("[os.windows.bar]"));
}

#[test]
fn overrides_for_this_system_and_computer_win_and_edits_go_where_values_come_from() {
    set_machine("Test Laptop.local");
    assert_eq!(machine(), Some("test-laptop"));
    assert_eq!(machine_key("Ada's MacBook"), "ada-s-macbook");
    let os = CURRENT_OS;
    let text = format!(
        "[bar]\nhotkey = \"Alt+Space\"\ncompact = false\n\n[os.{os}.bar]\ncompact = true\n\n\
         [machine.test-laptop.bar]\nhotkey = \"Ctrl+Space\"\n\n[machine.other.bar]\nhotkey = \"Alt+K\"\n"
    );
    let mut file = parse(&text);
    assert!(file.problems().is_empty(), "{:?}", file.problems());
    assert_eq!(file.settings().bar.hotkey, "Ctrl+Space");
    assert!(file.settings().bar.compact);
    assert_eq!(
        file.overrides(),
        [
            Override {
                key: "bar.compact".into(),
                layer: OverrideLayer::Os
            },
            Override {
                key: "bar.hotkey".into(),
                layer: OverrideLayer::Machine
            },
        ]
    );
    assert_eq!(file.pinned(), ["bar"]);

    // A table pinned to this computer takes every edit of its settings.
    file.apply(&SettingChange::Hotkey("Ctrl+K".into()))
        .expect("hotkey");
    file.apply(&SettingChange::CompactBar(false))
        .expect("compact");
    let written = file.to_text();
    assert!(
        written.contains("[machine.test-laptop.bar]\nhotkey = \"Ctrl+K\"\ncompact = false"),
        "{written}"
    );
    assert!(
        written.contains(&format!("[os.{os}.bar]\ncompact = true")),
        "{written}"
    );
    assert!(!file.settings().bar.compact);
    assert!(
        written.contains("[bar]\nhotkey = \"Alt+Space\""),
        "{written}"
    );

    // Pinning copies the shared values; unpinning brings them back.
    file.pin("files", true).expect("pinned");
    assert_eq!(file.pinned(), ["bar", "files"]);
    file.pin("bar", false).expect("unpinned");
    assert_eq!(file.settings().bar.hotkey, "Alt+Space");
    // Without the pin, an override takes the edits of its key.
    file.apply(&SettingChange::CompactBar(false))
        .expect("compact");
    assert!(
        file.to_text()
            .contains(&format!("[os.{os}.bar]\ncompact = false"))
    );
    assert!(file.pin("nonsense", true).is_err());
    file.pin("files", false).expect("unpinned");
    assert!(
        !file.to_text().contains("test-laptop"),
        "{}",
        file.to_text()
    );
    assert!(file.to_text().contains("[machine.other.bar]"));

    // Unknown keys in overrides are reported with their whole path.
    let file = parse("[machine.other.bar]\nnonsense = 1\n");
    assert_eq!(keys_of(&file), ["machine.other.bar.nonsense"]);
}

#[test]
fn pinning_keeps_what_applies_here_and_removing_an_override_steps_down_one_layer() {
    set_machine("Test Laptop.local");
    let text = "[bar]\nhotkey = \"Alt+Space\"\ncompact = false\n\n[os.linux.bar]\ncompact = true\n\n\
                [machine.other.bar]\ncompact = true\n";
    let mut file = SettingsFile::parse_for(text, "linux").expect("parses");

    // Pinning copies the values that apply here, the system's over the shared ones.
    file.pin("bar", true).expect("pinned");
    assert!(file.settings().bar.compact);
    assert!(
        file.to_text()
            .contains("[machine.test-laptop.bar]\nhotkey = \"Alt+Space\"\ncompact = true"),
        "{}",
        file.to_text()
    );
    file.apply(&SettingChange::CompactBar(false))
        .expect("compact");
    assert!(!file.settings().bar.compact);

    // Removing this computer's value brings back the system's, and the table stays pinned.
    assert!(file.remove_override("bar.compact").expect("removed"));
    assert!(file.settings().bar.compact);
    assert_eq!(file.pinned(), ["bar"]);
    assert_eq!(
        file.overrides(),
        [
            Override {
                key: "bar.compact".into(),
                layer: OverrideLayer::Os
            },
            Override {
                key: "bar.hotkey".into(),
                layer: OverrideLayer::Machine
            },
        ]
    );

    // Removing the system's brings back the shared value and drops the empty table.
    assert!(file.remove_override("bar.compact").expect("removed"));
    assert!(!file.settings().bar.compact);
    assert!(!file.to_text().contains("[os.linux"), "{}", file.to_text());

    // Removing the computer's last value leaves no empty table behind, and the shared
    // value applies (SET review: "Use Shared Value" left `[machine.<name>.bar]`).
    assert!(file.remove_override("bar.hotkey").expect("removed"));
    assert_eq!(file.settings().bar.hotkey, "Alt+Space");
    assert!(file.pinned().is_empty());
    assert!(
        !file.to_text().contains("[machine.test-laptop"),
        "{}",
        file.to_text()
    );
    assert!(
        file.to_text().contains("[machine.other.bar]"),
        "{}",
        file.to_text()
    );
}

#[test]
fn later_default_fallbacks_stay_out_of_an_order_the_user_chose() {
    let fallbacks = |order: &[&str], disabled: &[&str]| Fallbacks {
        order: order.iter().map(|id| (*id).to_owned()).collect(),
        disabled: disabled.iter().map(|id| (*id).to_owned()).collect(),
    };
    let withheld = |f: &Fallbacks| f.withheld().collect::<Vec<_>>();
    // Never ordered, or only turned on and off: Search Files is a default like the others.
    assert!(withheld(&fallbacks(&[], &[])).is_empty());
    assert!(withheld(&fallbacks(&[], &["web:search"])).is_empty());
    // An order chosen before Search Files was a default keeps it out until it is added.
    assert_eq!(
        withheld(&fallbacks(&["ai:ask", "web:search"], &[])),
        ["search-files:search"]
    );
    assert!(withheld(&fallbacks(&["web:search", "search-files:search"], &[])).is_empty());
}
