//! File system helpers for the Unix trash implementations.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Disk space used by `path` and, for a directory, everything below it, as `du` counts it.
///
/// Symbolic links are not followed. Entries that cannot be read count as zero, so the result
/// is a lower bound when part of the tree is unreadable.
pub(super) fn disk_usage(path: &Path) -> u64 {
    let mut total = 0u64;
    let mut pending: Vec<PathBuf> = vec![path.to_path_buf()];
    while let Some(path) = pending.pop() {
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        total = total.saturating_add(meta.blocks().saturating_mul(512));
        if meta.is_dir()
            && let Ok(entries) = fs::read_dir(&path)
        {
            pending.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_files_and_folders_without_following_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("root");
        fs::create_dir_all(root.join("a/b")).expect("mkdir");
        fs::write(root.join("a/b/file"), noise(20_000)).expect("write");
        fs::write(root.join("top"), b"x").expect("write");

        let outside = dir.path().join("outside");
        fs::create_dir(&outside).expect("mkdir");
        fs::write(outside.join("big"), noise(200_000)).expect("write");
        std::os::unix::fs::symlink(&outside, root.join("link")).expect("symlink");

        let usage = disk_usage(&root);
        // Exact block counts depend on the file system; the 20 kB file must count, the
        // 200 kB file behind the link must not.
        assert!(usage >= 20_000, "{usage}");
        assert!(usage < 200_000, "{usage}");
        assert_eq!(disk_usage(&dir.path().join("missing")), 0);
    }

    /// Incompressible bytes, so that compressing file systems still allocate the blocks.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()[0]
            })
            .collect()
    }
}
