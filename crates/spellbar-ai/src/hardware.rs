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

/// Bytes free on the disk that holds `path` (the closest existing folder of it).
pub fn free_space(path: &Path) -> Option<u64> {
    let path = path
        .ancestors()
        .find(|ancestor| ancestor.exists())
        .and_then(|ancestor| ancestor.canonicalize().ok())?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|disk| path.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map(sysinfo::Disk::available_space)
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
        assert!(free_space(&dir.join("not/yet/there")).is_some_and(|bytes| bytes > 0));
    }

    #[test]
    fn model_memory_grows_with_the_context() {
        let small = model_memory(1_000_000_000, 4096);
        assert!(model_memory(1_000_000_000, 32768) > small);
        assert!(small > 1_000_000_000);
    }
}
