//! Which files of the config folder travel between computers (SET-4).
//!
//! Every file in the config folder falls into one [`FileClass`]:
//!
//! - [`FileClass::Synced`]: what the user made: settings, commands, snippets, quicklinks, script
//!   commands, AI commands and presets, workflows, window layouts, themes, focus presets,
//!   widgets, packs. A synced folder or a git repository carries these, exports and backups
//!   hold them, and imports may replace them.
//! - [`FileClass::Local`]: what belongs to this computer, such as the installed plugins and the
//!   permissions granted to them in `plugins.lock`. Backups hold these, sync and exports
//!   never do.
//! - [`FileClass::Secret`]: keys and tokens. Never copied anywhere.
//!
//! Files no rule names are [`FileClass::Local`]: nothing travels that was not meant to. Hidden
//! files (`.git`, temporary files of atomic writes, `.DS_Store`) are not config files at
//! all. Clipboard history, indexes, models, chats and the rest of the data folder are never
//! in the config folder, so none of this applies to them.

use serde::Serialize;

/// How a file of the config folder is treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "kebab-case")]
pub enum FileClass {
    /// Synced, exported, backed up.
    Synced,
    /// Backed up, never synced or exported.
    Local,
    /// Never copied.
    Secret,
}

/// One rule: a file or a folder (ending in `/`) and its class.
#[derive(Debug, Clone, Copy, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct SyncRule {
    /// A file name, or a folder ending in `/` whose files (at any depth) the rule covers.
    pub pattern: &'static str,
    /// How the files are treated.
    pub class: FileClass,
    /// What the files hold, for people.
    pub what: &'static str,
}

/// The rules, as the settings window lists them.
pub const RULES: &[SyncRule] = &[
    SyncRule {
        pattern: "settings.toml",
        class: FileClass::Synced,
        what: "Settings, with sections for each system and computer",
    },
    SyncRule {
        pattern: "commands.toml",
        class: FileClass::Synced,
        what: "Aliases, hotkeys, favorites and disabled commands",
    },
    SyncRule {
        pattern: "snippets.toml",
        class: FileClass::Synced,
        what: "Snippets",
    },
    SyncRule {
        pattern: "quicklinks.toml",
        class: FileClass::Synced,
        what: "Quicklinks",
    },
    SyncRule {
        pattern: "scripts.toml",
        class: FileClass::Synced,
        what: "Script command folders",
    },
    SyncRule {
        pattern: "scripts/",
        class: FileClass::Synced,
        what: "Script commands",
    },
    SyncRule {
        pattern: "ai-commands.toml",
        class: FileClass::Synced,
        what: "AI commands",
    },
    SyncRule {
        pattern: "ai-presets.json",
        class: FileClass::Synced,
        what: "AI chat presets",
    },
    SyncRule {
        pattern: "ai-providers.json",
        class: FileClass::Synced,
        what: "AI providers (their keys stay in the credential store)",
    },
    SyncRule {
        pattern: "ai-tools.json",
        class: FileClass::Synced,
        what: "What AI tools may do",
    },
    SyncRule {
        pattern: "mcp.json",
        class: FileClass::Synced,
        what: "MCP servers",
    },
    SyncRule {
        pattern: "workflows/",
        class: FileClass::Synced,
        what: "Workflows",
    },
    SyncRule {
        pattern: "window-layouts.toml",
        class: FileClass::Synced,
        what: "Window commands and layouts",
    },
    SyncRule {
        pattern: "themes/",
        class: FileClass::Synced,
        what: "Your themes",
    },
    SyncRule {
        pattern: "focus-presets.json",
        class: FileClass::Synced,
        what: "Focus presets",
    },
    SyncRule {
        pattern: "widgets.toml",
        class: FileClass::Synced,
        what: "Widgets",
    },
    SyncRule {
        pattern: "file-index.ignore",
        class: FileClass::Synced,
        what: "Files left out of file search",
    },
    SyncRule {
        pattern: "packs.toml",
        class: FileClass::Synced,
        what: "Added packs and the items they own",
    },
    SyncRule {
        pattern: "notes/",
        class: FileClass::Synced,
        what: "Notes, when the notes folder is inside the config folder",
    },
    SyncRule {
        pattern: "plugins.lock",
        class: FileClass::Local,
        what: "Installed plugins, added marketplaces and the permissions granted on this computer",
    },
    SyncRule {
        pattern: "MIGRATED",
        class: FileClass::Local,
        what: "Left by a carry-over from an earlier name",
    },
    SyncRule {
        pattern: "mcp-token",
        class: FileClass::Secret,
        what: "The token of Spellbar's MCP server (now kept in the data folder)",
    },
];

/// The class of the file at `path` (relative to the config folder, `/`-separated), or
/// `None` for hidden files, which are no config files.
pub fn classify(path: &str) -> Option<FileClass> {
    if path
        .split('/')
        .any(|part| part.starts_with('.') || part.is_empty())
    {
        return None;
    }
    let rule = RULES
        .iter()
        .find(|rule| match rule.pattern.strip_suffix('/') {
            Some(folder) => path
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/')),
            None => path == rule.pattern,
        });
    Some(rule.map_or(FileClass::Local, |rule| rule.class))
}

/// Whether the file at `path` is synced and exported.
pub fn is_synced(path: &str) -> bool {
    classify(path) == Some(FileClass::Synced)
}

/// Whether the file at `path` goes into backups: synced and local files, never secrets.
pub fn is_backed_up(path: &str) -> bool {
    matches!(classify(path), Some(FileClass::Synced | FileClass::Local))
}

/// A `.gitignore` for a config folder kept in git: everything that is not synced.
pub fn gitignore() -> String {
    let mut text = String::from(
        "# Written by Spellbar: files that belong to one computer or are secret.\n\
         # Spellbar commits only the synced files, whatever this file says.\n",
    );
    for rule in RULES.iter().filter(|rule| rule.class != FileClass::Synced) {
        text.push('/');
        text.push_str(rule.pattern);
        text.push('\n');
    }
    text
}

/// What sync tools leave when a file changed on two computers at once: the copy's path
/// and the file it is a copy of. Recognises the names of common sync services
/// (`settings (conflicted copy 2026-01-02).toml`, `settings (Laptop's conflicted copy).toml`,
/// `settings.sync-conflict-20260102-120000-ABCDEFG.toml`, `settings-laptop.toml` is not
/// one) and of iCloud (`settings 2.toml`).
pub fn conflict_copy_of(path: &str) -> Option<String> {
    let (folder, name) = match path.rsplit_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, path),
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (name, None),
    };
    let original = if let Some(index) = stem.find(".sync-conflict-") {
        Some(&stem[..index])
    } else if let Some(index) = stem.find(" (")
        && stem.ends_with(')')
        && stem[index..].contains("conflicted copy")
    {
        Some(&stem[..index])
    } else if let Some((head, number)) = stem.rsplit_once(' ')
        && !head.is_empty()
        && number.len() <= 2
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && number != "0"
        && number != "1"
    {
        Some(head)
    } else {
        None
    }?;
    let mut original = original.to_owned();
    if let Some(extension) = extension {
        original.push('.');
        original.push_str(extension);
    }
    Some(match folder {
        Some(folder) => format!("{folder}/{original}"),
        None => original,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_classified_by_name_and_folder() {
        assert_eq!(classify("settings.toml"), Some(FileClass::Synced));
        assert_eq!(classify("workflows/tidy.toml"), Some(FileClass::Synced));
        assert_eq!(classify("scripts/deep/run.sh"), Some(FileClass::Synced));
        assert_eq!(
            classify("themes/acme.midnight.json"),
            Some(FileClass::Synced)
        );
        assert_eq!(classify("plugins.lock"), Some(FileClass::Local));
        assert_eq!(classify("mcp-token"), Some(FileClass::Secret));
        // Unknown files stay on this computer.
        assert_eq!(classify("notes.txt"), Some(FileClass::Local));
        assert_eq!(classify("workflows"), Some(FileClass::Local));
        assert_eq!(classify("workflowsX/a.toml"), Some(FileClass::Local));
        // Hidden files are not config files.
        assert_eq!(classify(".git/config"), None);
        assert_eq!(classify(".settings.toml.12.tmp"), None);
        assert_eq!(classify("themes/.DS_Store"), None);
        assert!(is_backed_up("plugins.lock"));
        assert!(!is_backed_up("mcp-token"));
        assert!(!is_synced("plugins.lock"));
    }

    #[test]
    fn the_gitignore_lists_what_is_not_synced() {
        let text = gitignore();
        assert!(text.contains("/plugins.lock\n"));
        assert!(text.contains("/mcp-token\n"));
        assert!(!text.contains("settings.toml"));
    }

    #[test]
    fn conflict_copies_of_sync_services_are_recognised() {
        for (copy, original) in [
            (
                "settings (conflicted copy 2026-01-02).toml",
                "settings.toml",
            ),
            (
                "snippets (Ada's conflicted copy 2026-01-02).toml",
                "snippets.toml",
            ),
            (
                "settings.sync-conflict-20260102-120000-ABCDEFG.toml",
                "settings.toml",
            ),
            ("workflows/tidy 2.toml", "workflows/tidy.toml"),
        ] {
            assert_eq!(conflict_copy_of(copy).as_deref(), Some(original), "{copy}");
        }
        for name in [
            "settings.toml",
            "settings-laptop.toml",
            "Daily 1.md",
            "team (shared).toml",
        ] {
            assert_eq!(conflict_copy_of(name), None, "{name}");
        }
    }
}
