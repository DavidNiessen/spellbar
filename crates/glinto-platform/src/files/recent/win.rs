//! Windows: the shortcuts Explorer and the common file dialogs keep in the Recent folder.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::RecentFile;
use crate::Result;
use crate::apps::{ComGuard, resolve_shortcut};

/// `%APPDATA%\Microsoft\Windows\Recent`.
pub(super) fn recent_dir() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    let dir = PathBuf::from(app_data).join(r"Microsoft\Windows\Recent");
    dir.is_dir().then_some(dir)
}

/// Resolves the newest shortcuts, at most twice `limit` (some point to files that are gone
/// or to the same file), with the shortcut's modification time as the last use.
#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(super) fn read(limit: usize) -> Result<Vec<RecentFile>> {
    let Some(dir) = recent_dir() else {
        return Ok(Vec::new());
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut shortcuts: Vec<(i64, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        })
        .filter_map(|path| Some((modified_ms(&path)?, path)))
        .collect();
    shortcuts.sort_by_key(|(used_at, _)| std::cmp::Reverse(*used_at));
    shortcuts.truncate(limit.saturating_mul(2));

    let _com = ComGuard::new();
    Ok(shortcuts
        .into_iter()
        .filter_map(|(used_at, shortcut)| match resolve_shortcut(&shortcut) {
            Ok(resolved) if !resolved.target.is_empty() => Some(RecentFile {
                path: PathBuf::from(resolved.target),
                used_at,
                mime_type: None,
                applications: Vec::new(),
            }),
            Ok(_) => None,
            Err(err) => {
                log::debug!("skipping {}: {err}", shortcut.display());
                None
            }
        })
        .collect())
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}
