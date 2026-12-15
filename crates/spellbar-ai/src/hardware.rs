//! What the computer has room for: memory, for recommending a model and refusing one that
//! would not fit, and disk space, for downloads.

use std::path::Path;

/// Bytes of memory the computer has, `None` when it cannot tell.
pub fn total_memory() -> Option<u64> {
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_memory();
    Some(system.total_memory()).filter(|bytes| *bytes > 0)
}

/// Bytes of memory available now, `None` when it cannot tell.
pub fn available_memory() -> Option<u64> {
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_memory();
    Some(system.available_memory()).filter(|bytes| *bytes > 0)
}

/// Whole gigabytes of memory, rounded to the nearest (8 GB machines report a little less).
pub fn memory_gb() -> Option<u32> {
    total_memory().map(|bytes| u32::try_from((bytes + (1 << 29)) >> 30).unwrap_or(u32::MAX))
}

/// Bytes free on the disk that holds `path` (the closest existing folder of it), for this
/// user (quotas count). `None` when it cannot tell.
pub fn free_space(path: &Path) -> Option<u64> {
    let path = std::path::absolute(path).ok()?;
    let existing = path.ancestors().find(|ancestor| ancestor.is_dir())?;
    available_space(existing)
}

/// The disk that holds `dir` is the mounted disk with the longest mount point above it.
#[cfg(not(windows))]
fn available_space(dir: &Path) -> Option<u64> {
    let dir = dir.canonicalize().ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|disk| dir.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map(sysinfo::Disk::available_space)
}

/// Windows answers for any folder directly: drive letters, mounted folders and network
/// shares alike (canonical `\\?\` paths never start with a drive's mount point).
#[cfg(windows)]
fn available_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt as _;

    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    // A share's root (`\\server\share`) must end in a separator; any folder may.
    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    if !matches!(wide.last(), Some(&separator) if separator == u16::from(b'\\') || separator == u16::from(b'/'))
    {
        wide.push(u16::from(b'\\'));
    }
    wide.push(0);
    let mut available = 0_u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call, and
    // `available` is a valid place for the one count asked for.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&raw mut available), None, None) }
        .ok()?;
    Some(available)
}

/// Memory a model takes while it runs: its file (mapped), the context's cache and a
/// margin for the runtime. An estimate, on the safe side for models up to a few billion
/// parameters.
pub fn model_memory(file_bytes: u64, context_length: u32) -> u64 {
    // About 64 KiB of cache per token of context for small models, plus 300 MB of runtime.
    file_bytes + u64::from(context_length) * 64 * 1024 + 300 * 1024 * 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_has_memory_and_disk_space() {
        assert!(memory_gb().is_some_and(|gb| gb > 0));
        let dir = std::env::temp_dir();
        assert!(free_space(&dir).is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn free_space_is_that_of_the_closest_existing_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("not").join("yet").join("there");
        assert!(free_space(&missing).is_some_and(|bytes| bytes > 0));
        // A file is not a folder: its folder's disk answers.
        let file = dir.path().join("file");
        std::fs::write(&file, "x").expect("written");
        assert!(free_space(&file.join("below")).is_some_and(|bytes| bytes > 0));
        // Relative paths are taken from the working folder.
        assert!(free_space(Path::new("not-yet-there")).is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn free_space_answers_for_the_root_of_the_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().ancestors().last().expect("root");
        assert!(free_space(root).is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn model_memory_grows_with_the_context() {
        let small = model_memory(1_000_000_000, 4096);
        assert!(model_memory(1_000_000_000, 32768) > small);
        assert!(small > 1_000_000_000);
    }
}
