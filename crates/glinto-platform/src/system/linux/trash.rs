//! The freedesktop.org trash: <https://specifications.freedesktop.org/trash-spec/latest/>.
//!
//! A trash directory holds `files/` (the trashed items), `info/` (one `<name>.trashinfo` per
//! item) and optionally a `directorysizes` cache. There is one in the home data folder
//! (`$XDG_DATA_HOME/Trash`) and up to two per mounted volume: `$topdir/.Trash/$uid`, used only
//! if `$topdir/.Trash` is a real directory with the sticky bit set, and `$topdir/.Trash-$uid`.
//!
//! Emptying only ever removes entries of `files/` and `info/` of directories that pass those
//! checks, are not symbolic links and belong to the user, so it cannot reach outside the trash.
//! It deletes each item before its `.trashinfo` file, as the specification asks, and does not
//! follow symbolic links inside the trash.
//!
//! Trashing ([`put`]) renames the item into the trash of its own volume, so nothing is copied:
//! the home trash when the item is on the same file system as the home data folder, otherwise
//! the volume's `.Trash/$uid` or `.Trash-$uid`. The `.trashinfo` file is created first with an
//! exclusive create, which reserves the name, as the specification asks.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::io::{self, Write as _};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt, OpenOptionsExt as _, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::super::TrashInfo;
use super::super::unix_fs::disk_usage;
use crate::{Error, Result};

const INFO_SUFFIX: &str = ".trashinfo";
const SIZES_CACHE: &str = "directorysizes";
const STICKY_BIT: u32 = 0o1000;

/// File system types that never hold a trash folder, or must not be touched: virtual file
/// systems, and `autofs`, where looking would mount the volume.
const SKIPPED_FS_TYPES: &[&str] = &[
    "autofs",
    "binfmt_misc",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "nsfs",
    "proc",
    "pstore",
    "ramfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
    "squashfs",
    "sysfs",
    "tracefs",
];

/// Network file systems are skipped: an unreachable server would block the scan for minutes.
const NETWORK_FS_TYPES: &[&str] = &[
    "9p",
    "afs",
    "ceph",
    "cifs",
    "davfs",
    "fuse.rclone",
    "fuse.sshfs",
    "glusterfs",
    "ncpfs",
    "nfs",
    "nfs4",
    "smb3",
    "smbfs",
    "sshfs",
];

/// The trash folders of one user.
#[derive(Debug, Clone)]
pub(crate) struct Trash {
    dirs: Vec<PathBuf>,
}

impl Trash {
    /// Finds the trash folders of the current user: the home trash and those of mounted local
    /// volumes.
    pub(crate) fn current() -> Self {
        // SAFETY: geteuid has no preconditions and cannot fail.
        let uid = unsafe { libc::geteuid() };
        let home = home_trash(|key| std::env::var_os(key));
        let mounts = fs::read_to_string("/proc/self/mountinfo").map_or_else(
            |err| {
                log::debug!("cannot read the mount table, only using the home trash: {err}");
                Vec::new()
            },
            |text| parse_mountinfo(&text),
        );
        Self::find(home.as_deref(), &volume_topdirs(&mounts), uid)
    }

    /// Collects the usable trash folders: `home` and the trash folders below `topdirs`.
    pub(crate) fn find(home: Option<&Path>, topdirs: &[PathBuf], uid: u32) -> Self {
        let mut candidates: Vec<PathBuf> = home.map(Path::to_path_buf).into_iter().collect();
        for topdir in topdirs {
            let shared = topdir.join(".Trash");
            if is_shared_trash_root(&shared) {
                candidates.push(shared.join(uid.to_string()));
            }
            candidates.push(topdir.join(format!(".Trash-{uid}")));
        }
        // A volume mounted twice (bind mounts) has the same trash folder under both paths.
        let mut seen = HashSet::new();
        let dirs = candidates
            .into_iter()
            .filter_map(|dir| {
                let meta = owned_dir(&dir, uid)?;
                seen.insert((meta.dev(), meta.ino())).then_some(dir)
            })
            .collect();
        Self { dirs }
    }

    /// The usable trash folders.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// The home trash folder to show in a file manager.
    pub(crate) fn home_files() -> Option<PathBuf> {
        home_trash(|key| std::env::var_os(key)).map(|dir| dir.join("files"))
    }

    /// Counts the trashed items and adds up their disk usage.
    pub(crate) fn info(&self) -> TrashInfo {
        let mut info = TrashInfo {
            items: 0,
            bytes: Some(0),
        };
        for dir in &self.dirs {
            let Some(entries) = real_dir_entries(&dir.join("files")) else {
                continue;
            };
            let sizes = read_size_cache(&dir.join(SIZES_CACHE));
            for entry in entries {
                info.items += 1;
                let bytes = cached_size(dir, &entry, &sizes).unwrap_or_else(|| disk_usage(&entry));
                info.bytes = info.bytes.map(|total| total.saturating_add(bytes));
            }
        }
        info
    }

    /// Permanently deletes everything in the trash folders.
    ///
    /// Keeps going after a failure, so that one undeletable item does not keep the rest, and
    /// then reports the first failure.
    pub(crate) fn empty(&self) -> Result<()> {
        let mut first_error: Option<Error> = None;
        let mut failures = 0usize;
        let mut fail = |path: &Path, err: io::Error| {
            log::warn!("cannot delete {} from the trash: {err}", path.display());
            failures += 1;
            first_error.get_or_insert_with(|| Error::io(path, err));
        };

        for dir in &self.dirs {
            let info_dir = dir.join("info");
            if let Some(entries) = real_dir_entries(&dir.join("files")) {
                for entry in entries {
                    if let Err(err) = remove_entry(&entry) {
                        fail(&entry, err);
                        continue;
                    }
                    if let Some(name) = entry.file_name() {
                        let info_file = info_dir.join(info_file_name(name));
                        if let Err(err) = remove_file_if_present(&info_file) {
                            fail(&info_file, err);
                        }
                    }
                }
            }
            // Leftover descriptions of items that are gone, for example after a crash.
            if let Some(entries) = real_dir_entries(&info_dir) {
                for entry in entries {
                    let is_info = entry
                        .file_name()
                        .is_some_and(|name| name.as_bytes().ends_with(INFO_SUFFIX.as_bytes()));
                    let has_item = entry.file_stem().is_some_and(|stem| {
                        fs::symlink_metadata(dir.join("files").join(stem)).is_ok()
                    });
                    if is_info
                        && !has_item
                        && let Err(err) = remove_file_if_present(&entry)
                    {
                        fail(&entry, err);
                    }
                }
            }
            let cache = dir.join(SIZES_CACHE);
            if let Err(err) = remove_file_if_present(&cache) {
                fail(&cache, err);
            }
        }

        match first_error {
            None => Ok(()),
            Some(err) => {
                if failures > 1 {
                    log::warn!("{failures} items could not be deleted from the trash");
                }
                Err(err)
            }
        }
    }
}

/// Moves `path` (absolute, not followed if it is a symbolic link) into the trash of the volume
/// it is on, and returns where it went.
pub(crate) fn put(path: &Path) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(path).map_err(|err| Error::io(path, err))?;
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let home = home_trash(|key| std::env::var_os(key))
        .ok_or_else(|| Error::unsupported("the trash without a home folder"))?;
    let target = if same_device(&home, meta.dev()) {
        TrashTarget {
            dir: home,
            topdir: None,
        }
    } else {
        let mounts = fs::read_to_string("/proc/self/mountinfo")
            .map(|text| parse_mountinfo(&text))
            .map_err(|err| Error::io("/proc/self/mountinfo", err))?;
        let topdir = mount_point_of(path, &mounts)
            .ok_or_else(|| Error::unsupported(format!("the trash for {}", path.display())))?;
        volume_trash(&topdir, uid)
    };
    target.put(path, uid)
}

/// Where an item goes: a trash folder, and for volume trashes the volume's top folder, which
/// the recorded path is relative to.
struct TrashTarget {
    dir: PathBuf,
    topdir: Option<PathBuf>,
}

impl TrashTarget {
    fn put(&self, path: &Path, uid: u32) -> Result<PathBuf> {
        let files = self.dir.join("files");
        let info = self.dir.join("info");
        for dir in [&self.dir, &files, &info] {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|err| Error::io(dir, err))?;
        }
        if owned_dir(&self.dir, uid).is_none() {
            return Err(Error::unsupported(format!(
                "the trash folder {}, which is not a folder of this user",
                self.dir.display()
            )));
        }
        let name = path
            .file_name()
            .ok_or_else(|| Error::io(path, io::ErrorKind::InvalidInput.into()))?;
        let recorded = match &self.topdir {
            Some(topdir) => path.strip_prefix(topdir).unwrap_or(path),
            None => path,
        };
        let description = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            percent_encode(recorded.as_os_str().as_bytes()),
            jiff::Timestamp::now()
                .to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%dT%H:%M:%S"),
        );
        for attempt in 1..=10_000u32 {
            let candidate = trashed_name(name, attempt);
            let item = files.join(&candidate);
            if fs::symlink_metadata(&item).is_ok() {
                continue;
            }
            let info_file = info.join(info_file_name(&candidate));
            let created = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&info_file);
            let mut file = match created {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(Error::io(&info_file, err)),
            };
            let written = file
                .write_all(description.as_bytes())
                .and_then(|()| file.sync_all())
                .and_then(|()| fs::rename(path, &item));
            return match written {
                Ok(()) => Ok(item),
                Err(err) => {
                    let _ = fs::remove_file(&info_file);
                    Err(Error::io(path, err))
                }
            };
        }
        Err(Error::io(path, io::ErrorKind::AlreadyExists.into()))
    }
}

/// Whether the home trash (or the nearest folder of it that exists) is on device `dev`.
fn same_device(home_trash: &Path, dev: u64) -> bool {
    home_trash
        .ancestors()
        .find_map(|dir| fs::metadata(dir).ok())
        .is_some_and(|meta| meta.dev() == dev)
}

/// The mount point that holds `path`: the longest mount point it starts with.
fn mount_point_of(path: &Path, mounts: &[Mount]) -> Option<PathBuf> {
    mounts
        .iter()
        .map(|mount| &mount.mount_point)
        .filter(|point| path.starts_with(point) && path != point.as_path())
        .max_by_key(|point| point.as_os_str().len())
        .cloned()
}

/// The trash folder of `uid` on the volume at `topdir`: `.Trash/$uid` when the shared folder
/// may be used, otherwise `.Trash-$uid`.
fn volume_trash(topdir: &Path, uid: u32) -> TrashTarget {
    let shared = topdir.join(".Trash");
    let dir = if is_shared_trash_root(&shared) {
        shared.join(uid.to_string())
    } else {
        topdir.join(format!(".Trash-{uid}"))
    };
    TrashTarget {
        dir,
        topdir: Some(topdir.to_path_buf()),
    }
}

/// The name of an item in the trash: its own name, then `name.2.ext`, `name.3.ext`… when an
/// item of that name is already there.
fn trashed_name(name: &OsStr, attempt: u32) -> OsString {
    if attempt == 1 {
        return name.to_os_string();
    }
    let bytes = name.as_bytes();
    let split = bytes
        .iter()
        .rposition(|&b| b == b'.')
        .filter(|&dot| dot > 0)
        .unwrap_or(bytes.len());
    let mut out = bytes[..split].to_vec();
    out.extend_from_slice(format!(".{attempt}").as_bytes());
    out.extend_from_slice(&bytes[split..]);
    OsString::from_vec(out)
}

/// Percent-encodes a path for a `.trashinfo` file, as URLs encode paths: everything but
/// unreserved characters and `/`.
fn percent_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0xf)]));
        }
    }
    out
}

/// `$XDG_DATA_HOME/Trash`, defaulting to `~/.local/share/Trash`.
fn home_trash(get: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let data_home = get("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| {
            get("HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .map(|home| home.join(".local/share"))
        })?;
    Some(data_home.join("Trash"))
}

/// The shared `$topdir/.Trash` folder may only be used when it is a real directory with the
/// sticky bit set, so other users cannot replace a user's folder inside it.
fn is_shared_trash_root(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_dir() && meta.permissions().mode() & STICKY_BIT != 0)
}

/// The metadata of `path` if it is a real directory (not a symbolic link) owned by `uid`.
fn owned_dir(path: &Path, uid: u32) -> Option<Metadata> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_dir() {
        return None;
    }
    if meta.uid() != uid {
        log::debug!("ignoring trash folder {} of another user", path.display());
        return None;
    }
    Some(meta)
}

/// The entries of `dir` if it is a real directory, sorted for deterministic order.
fn real_dir_entries(dir: &Path) -> Option<Vec<PathBuf>> {
    let meta = fs::symlink_metadata(dir).ok()?;
    if !meta.file_type().is_dir() {
        return None;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    Some(entries)
}

fn info_file_name(item: &OsStr) -> OsString {
    let mut name = item.to_os_string();
    name.push(INFO_SUFFIX);
    name
}

/// Deletes a trashed item. Directories are removed with their contents without following
/// symbolic links; folders the user made read-only are made writable first.
fn remove_entry(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.file_type().is_dir() {
        return fs::remove_file(path);
    }
    match fs::remove_dir_all(path) {
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            make_dirs_writable(path);
            fs::remove_dir_all(path)
        }
        result => result,
    }
}

/// Gives the owner full access to every real directory below `root` that the user owns, so
/// that their entries can be deleted. Symbolic links are not followed.
fn make_dirs_writable(root: &Path) {
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if !meta.file_type().is_dir() || meta.uid() != uid {
            continue;
        }
        let mode = meta.permissions().mode();
        if mode & 0o700 != 0o700 {
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(mode | 0o700));
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            pending.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
}

/// Removes a file or symbolic link; a missing file is not an error, a directory is left alone.
fn remove_file_if_present(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Ok(_) => fs::remove_file(path).or_else(ignore_not_found),
        Err(err) => ignore_not_found(err),
    }
}

fn ignore_not_found(err: io::Error) -> io::Result<()> {
    if err.kind() == io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(err)
    }
}

/// One line of the `directorysizes` cache: the size of a trashed directory and the
/// modification time of its `.trashinfo` file when the size was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CachedSize {
    bytes: u64,
    info_mtime: i64,
}

fn read_size_cache(path: &Path) -> HashMap<OsString, CachedSize> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => fs::read(path)
            .map(|bytes| parse_size_cache(&bytes))
            .unwrap_or_default(),
        _ => HashMap::new(),
    }
}

/// Parses `directorysizes`: lines of `<size> <mtime> <percent-encoded name>`. Malformed lines
/// are skipped.
fn parse_size_cache(text: &[u8]) -> HashMap<OsString, CachedSize> {
    let mut sizes = HashMap::new();
    for line in text.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let mut fields = line.splitn(3, |&b| b == b' ');
        let (Some(bytes), Some(mtime), Some(name)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let parse = |field: &[u8]| std::str::from_utf8(field).ok()?.parse().ok();
        let (Some(bytes), Some(info_mtime)) = (parse(bytes), parse(mtime)) else {
            continue;
        };
        let Some(name) = percent_decode(name) else {
            continue;
        };
        if name.is_empty() || name.contains(&b'/') {
            continue;
        }
        sizes.insert(
            OsString::from_vec(name),
            CachedSize {
                bytes,
                info_mtime: i64::try_from(info_mtime).unwrap_or(i64::MAX),
            },
        );
    }
    sizes
}

/// The cached size of a trashed directory, if the cache entry is still current: the
/// specification ties it to the modification time of the item's `.trashinfo` file.
fn cached_size(dir: &Path, item: &Path, sizes: &HashMap<OsString, CachedSize>) -> Option<u64> {
    let name = item.file_name()?;
    let cached = sizes.get(name)?;
    if !fs::symlink_metadata(item).ok()?.file_type().is_dir() {
        return None;
    }
    let info = fs::metadata(dir.join("info").join(info_file_name(name))).ok()?;
    let mtime = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    let mtime = i64::try_from(mtime.as_secs()).ok()?;
    (mtime == cached.info_mtime).then_some(cached.bytes)
}

fn percent_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    let mut bytes = input.iter();
    while let Some(&byte) = bytes.next() {
        if byte == b'%' {
            let hex = [*bytes.next()?, *bytes.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
        } else {
            out.push(byte);
        }
    }
    Some(out)
}

/// A mounted file system from `/proc/self/mountinfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mount {
    pub mount_point: PathBuf,
    pub fs_type: String,
}

/// Parses `/proc/self/mountinfo` (see `proc_pid_mountinfo(5)`). Malformed lines are skipped.
pub(crate) fn parse_mountinfo(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let (before, after) = line.split_once(" - ")?;
            let mount_point = before.split(' ').nth(4)?;
            let fs_type = after.split(' ').next()?;
            Some(Mount {
                mount_point: PathBuf::from(OsString::from_vec(unescape_octal(mount_point))),
                fs_type: fs_type.to_owned(),
            })
        })
        .collect()
}

/// Undoes the `\ooo` escapes the kernel uses for spaces, tabs, newlines and backslashes.
fn unescape_octal(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && let Some(code) = bytes
                .get(i + 1..i + 4)
                .filter(|digits| digits.iter().all(|d| (b'0'..=b'7').contains(d)))
                .and_then(|digits| std::str::from_utf8(digits).ok())
                .and_then(|digits| u8::from_str_radix(digits, 8).ok())
        {
            out.push(code);
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// The mount points that may hold a per-volume trash folder: local, real file systems outside
/// the kernel and runtime folders (removable media under `/run/media` are kept).
pub(crate) fn volume_topdirs(mounts: &[Mount]) -> Vec<PathBuf> {
    let mut topdirs: Vec<PathBuf> = Vec::new();
    for mount in mounts {
        let fs_type = mount.fs_type.as_str();
        if SKIPPED_FS_TYPES.contains(&fs_type) || NETWORK_FS_TYPES.contains(&fs_type) {
            continue;
        }
        let path = &mount.mount_point;
        let system = ["/proc", "/sys", "/dev", "/snap"]
            .iter()
            .any(|dir| path.starts_with(dir))
            || (path.starts_with("/run") && !path.starts_with("/run/media"));
        if system || !path.is_absolute() || topdirs.contains(path) {
            continue;
        }
        topdirs.push(path.clone());
    }
    topdirs
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn uid() -> u32 {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() }
    }

    /// Trashes a file or folder into `trash` the way a file manager does.
    fn trash_item(trash: &Path, name: &str, folder: bool) -> PathBuf {
        fs::create_dir_all(trash.join("files")).expect("mkdir files");
        fs::create_dir_all(trash.join("info")).expect("mkdir info");
        fs::write(
            trash.join("info").join(format!("{name}.trashinfo")),
            format!("[Trash Info]\nPath=/home/user/{name}\nDeletionDate=2026-01-02T03:04:05\n"),
        )
        .expect("write info");
        let item = trash.join("files").join(name);
        if folder {
            fs::create_dir_all(item.join("nested/deeper")).expect("mkdir item");
            fs::write(item.join("nested/deeper/file.txt"), b"content").expect("write");
            fs::write(item.join("top.txt"), b"top").expect("write");
        } else {
            fs::write(&item, b"some bytes").expect("write item");
        }
        item
    }

    #[test]
    fn trashing_reserves_a_name_and_records_the_path() {
        let root = tempfile::tempdir().expect("tempdir");
        let target = TrashTarget {
            dir: root.path().join("Trash"),
            topdir: None,
        };
        let first = root.path().join("my file.txt");
        fs::write(&first, b"one").expect("write");
        let trashed = target.put(&first, uid()).expect("trash");
        assert_eq!(trashed, root.path().join("Trash/files/my file.txt"));
        assert!(!first.exists());
        let info =
            fs::read_to_string(root.path().join("Trash/info/my file.txt.trashinfo")).expect("info");
        let expected = format!(
            "[Trash Info]\nPath={}/my%20file.txt\nDeletionDate=",
            percent_encode(root.path().as_os_str().as_bytes())
        );
        assert!(info.starts_with(&expected), "{info}");

        // A second item of the same name gets a numbered name; folders move whole.
        fs::write(&first, b"two").expect("write");
        let second = target.put(&first, uid()).expect("trash again");
        assert_eq!(second, root.path().join("Trash/files/my file.2.txt"));
        let folder = root.path().join("folder");
        fs::create_dir_all(folder.join("inner")).expect("mkdir");
        let trashed = target.put(&folder, uid()).expect("trash folder");
        assert!(trashed.join("inner").is_dir());
        assert!(root.path().join("Trash/info/folder.trashinfo").is_file());
    }

    #[test]
    fn volume_trash_paths_are_relative_to_the_volume() {
        let root = tempfile::tempdir().expect("tempdir");
        let target = volume_trash(root.path(), uid());
        assert_eq!(target.dir, root.path().join(format!(".Trash-{}", uid())));
        let file = root.path().join("docs/a.txt");
        fs::create_dir_all(file.parent().expect("parent")).expect("mkdir");
        fs::write(&file, b"x").expect("write");
        target.put(&file, uid()).expect("trash");
        let info = fs::read_to_string(target.dir.join("info/a.txt.trashinfo")).expect("info");
        assert!(info.contains("\nPath=docs/a.txt\n"), "{info}");
    }

    #[test]
    fn names_and_mount_points() {
        assert_eq!(trashed_name(OsStr::new("a.tar.gz"), 3), "a.tar.3.gz");
        assert_eq!(trashed_name(OsStr::new(".hidden"), 2), ".hidden.2");
        assert_eq!(trashed_name(OsStr::new("plain"), 1), "plain");
        assert_eq!(percent_encode("/a b/ü".as_bytes()), "/a%20b/%C3%BC");
        let mounts = parse_mountinfo(
            "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n\
             2 1 8:2 / /media/usb rw - vfat /dev/sdb1 rw\n",
        );
        assert_eq!(
            mount_point_of(Path::new("/media/usb/x/y"), &mounts),
            Some(PathBuf::from("/media/usb"))
        );
        assert_eq!(
            mount_point_of(Path::new("/home/u/x"), &mounts),
            Some(PathBuf::from("/"))
        );
        assert_eq!(
            mount_point_of(Path::new("/media/usb"), &mounts),
            Some(PathBuf::from("/"))
        );
    }

    #[test]
    fn home_trash_follows_xdg_data_home() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        assert_eq!(
            home_trash(env(&[("XDG_DATA_HOME", "/data"), ("HOME", "/home/u")])),
            Some(PathBuf::from("/data/Trash"))
        );
        assert_eq!(
            home_trash(env(&[("XDG_DATA_HOME", "relative"), ("HOME", "/home/u")])),
            Some(PathBuf::from("/home/u/.local/share/Trash"))
        );
        assert_eq!(home_trash(env(&[])), None);
        assert_eq!(home_trash(env(&[("HOME", "")])), None);
    }

    #[test]
    fn counts_items_of_all_trash_folders() {
        let root = tempfile::tempdir().expect("tempdir");
        let home = root.path().join("home-trash");
        trash_item(&home, "a.txt", false);
        trash_item(&home, "folder", true);

        let volume = root.path().join("volume");
        let volume_trash = volume.join(format!(".Trash-{}", uid()));
        trash_item(&volume_trash, "b.txt", false);

        let trash = Trash::find(Some(&home), &[volume], uid());
        assert_eq!(trash.dirs(), [home.clone(), volume_trash]);
        let info = trash.info();
        assert_eq!(info.items, 3);
        let bytes = info.bytes.expect("bytes");
        let folder = disk_usage(&home.join("files/folder"));
        assert!(bytes >= folder, "{bytes} < {folder}");
    }

    #[test]
    fn empty_or_missing_trash_has_no_items() {
        let root = tempfile::tempdir().expect("tempdir");
        let missing = Trash::find(Some(&root.path().join("nope")), &[], uid());
        assert!(missing.dirs().is_empty());
        assert_eq!(
            missing.info(),
            TrashInfo {
                items: 0,
                bytes: Some(0)
            }
        );
        missing.empty().expect("emptying nothing succeeds");

        let home = root.path().join("Trash");
        fs::create_dir(&home).expect("mkdir");
        let empty = Trash::find(Some(&home), &[], uid());
        assert_eq!(empty.info().items, 0);
    }

    #[test]
    fn shared_trash_needs_the_sticky_bit() {
        let root = tempfile::tempdir().expect("tempdir");
        let volume = root.path().join("volume");
        let shared = volume.join(".Trash");
        let user_dir = shared.join(uid().to_string());
        trash_item(&user_dir, "x", false);

        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).expect("chmod");
        let trash = Trash::find(None, std::slice::from_ref(&volume), uid());
        assert!(trash.dirs().is_empty(), "{:?}", trash.dirs());

        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).expect("chmod");
        let trash = Trash::find(None, &[volume], uid());
        assert_eq!(trash.dirs(), [user_dir]);
        assert_eq!(trash.info().items, 1);
    }

    #[test]
    fn ignores_symlinked_trash_folders() {
        let root = tempfile::tempdir().expect("tempdir");
        let elsewhere = root.path().join("elsewhere");
        trash_item(&elsewhere, "precious", false);

        let volume = root.path().join("volume");
        fs::create_dir(&volume).expect("mkdir");
        symlink(&elsewhere, volume.join(format!(".Trash-{}", uid()))).expect("symlink");
        let shared = root.path().join("shared");
        fs::create_dir(&shared).expect("mkdir");
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o1777)).expect("chmod");
        symlink(&shared, volume.join(".Trash")).expect("symlink");

        let home = root.path().join("home-trash");
        fs::create_dir(&home).expect("mkdir");
        symlink(elsewhere.join("files"), home.join("files")).expect("symlink");

        let trash = Trash::find(Some(&home), &[volume], uid());
        assert_eq!(trash.dirs(), [home]);
        assert_eq!(trash.info().items, 0);
        trash.empty().expect("empty");
        assert!(elsewhere.join("files/precious").exists());
    }

    #[test]
    fn ignores_trash_folders_of_other_users() {
        let root = tempfile::tempdir().expect("tempdir");
        let home = root.path().join("Trash");
        trash_item(&home, "x", false);
        let other = uid().wrapping_add(1);
        assert!(Trash::find(Some(&home), &[], other).dirs().is_empty());
    }

    #[test]
    fn deduplicates_bind_mounted_volumes() {
        let root = tempfile::tempdir().expect("tempdir");
        let volume = root.path().join("volume");
        trash_item(&volume.join(format!(".Trash-{}", uid())), "x", false);
        let alias = root.path().join("alias");
        symlink(&volume, &alias).expect("symlink");
        let trash = Trash::find(None, &[volume, alias], uid());
        assert_eq!(trash.dirs().len(), 1);
    }

    #[test]
    fn empties_every_trash_folder_and_nothing_else() {
        let root = tempfile::tempdir().expect("tempdir");
        let home = root.path().join("home-trash");
        trash_item(&home, "a.txt", false);
        let folder = trash_item(&home, "folder", true);
        trash_item(&home, "with space & ünïcode", false);
        // A read-only folder inside a trashed folder must not stop emptying.
        let locked = folder.join("nested");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).expect("chmod");
        // Symbolic links in the trash are deleted, their targets are not.
        let outside = root.path().join("outside");
        fs::create_dir(&outside).expect("mkdir");
        fs::write(outside.join("keep.txt"), b"keep").expect("write");
        symlink(&outside, home.join("files/link-to-outside")).expect("symlink");
        // An orphaned description and the size cache go too; other files in info/ stay.
        fs::write(home.join("info/gone.trashinfo"), b"[Trash Info]\n").expect("write");
        fs::write(home.join("info/README"), b"not ours").expect("write");
        fs::write(home.join(SIZES_CACHE), b"10 0 folder\n").expect("write");
        // A sibling of the trash folder is never touched.
        fs::write(root.path().join("sibling.txt"), b"sibling").expect("write");

        let volume = root.path().join("volume");
        let volume_trash = volume.join(format!(".Trash-{}", uid()));
        trash_item(&volume_trash, "b.txt", false);
        fs::write(volume.join("data.txt"), b"data").expect("write");

        let trash = Trash::find(Some(&home), std::slice::from_ref(&volume), uid());
        assert_eq!(trash.info().items, 5);
        trash.empty().expect("empty");

        assert_eq!(trash.info().items, 0);
        assert_eq!(fs::read_dir(home.join("files")).expect("files").count(), 0);
        let left: Vec<_> = fs::read_dir(home.join("info"))
            .expect("info")
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, [OsString::from("README")]);
        assert!(!home.join(SIZES_CACHE).exists());
        assert_eq!(
            fs::read_dir(volume_trash.join("files"))
                .expect("files")
                .count(),
            0
        );
        assert_eq!(
            fs::read_dir(volume_trash.join("info"))
                .expect("info")
                .count(),
            0
        );
        assert!(outside.join("keep.txt").exists());
        assert!(root.path().join("sibling.txt").exists());
        assert!(volume.join("data.txt").exists());
        assert!(home.join("files").is_dir() && home.join("info").is_dir());
    }

    #[test]
    fn keeps_the_description_of_an_item_that_could_not_be_deleted() {
        let root = tempfile::tempdir().expect("tempdir");
        let home = root.path().join("Trash");
        trash_item(&home, "stuck", true);
        trash_item(&home, "ok.txt", false);
        // Without write access to files/, nothing in it can be deleted.
        let files = home.join("files");
        fs::set_permissions(&files, fs::Permissions::from_mode(0o500)).expect("chmod");
        if fs::write(files.join("probe"), b"").is_ok() {
            return; // Running as root, which permissions do not stop.
        }

        let trash = Trash::find(Some(&home), &[], uid());
        let err = trash.empty().expect_err("must report the failure");
        assert!(matches!(err, Error::Io { .. }), "{err}");
        fs::set_permissions(&files, fs::Permissions::from_mode(0o700)).expect("chmod");
        assert!(home.join("info/stuck.trashinfo").exists());
        assert!(home.join("info/ok.txt.trashinfo").exists());
        assert_eq!(trash.info().items, 2);
    }

    #[test]
    fn uses_current_directory_size_cache_entries() {
        let root = tempfile::tempdir().expect("tempdir");
        let home = root.path().join("Trash");
        trash_item(&home, "big folder", true);
        trash_item(&home, "stale", true);
        let mtime = |name: &str| {
            fs::metadata(home.join("info").join(format!("{name}.trashinfo")))
                .expect("info")
                .modified()
                .expect("mtime")
                .duration_since(UNIX_EPOCH)
                .expect("after epoch")
                .as_secs()
        };
        let cache = format!(
            "123456789 {} big%20folder\n999999999 {} stale\ngarbage line\n",
            mtime("big folder"),
            mtime("stale") - 1
        );
        fs::write(home.join(SIZES_CACHE), cache).expect("write");

        let info = Trash::find(Some(&home), &[], uid()).info();
        let stale = disk_usage(&home.join("files/stale"));
        assert_eq!(info.bytes, Some(123_456_789 + stale));
    }

    #[test]
    fn parses_the_size_cache() {
        let sizes = parse_size_cache(b"10 20 a%2Fb\n30 40 caf%C3%A9\r\nx y z\n50 60\n70 80 %zz\n");
        assert_eq!(sizes.len(), 1, "{sizes:?}");
        assert_eq!(
            sizes.get(OsStr::new("café")),
            Some(&CachedSize {
                bytes: 30,
                info_mtime: 40
            })
        );
    }

    #[test]
    fn parses_mountinfo() {
        let text = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:21 / /proc rw,nosuid - proc proc rw
24 22 8:17 / /run/media/user/My\\040Stick rw shared:5 - vfat /dev/sdb1 rw
25 22 0:40 / /mnt/nas rw - nfs4 server:/export rw
26 22 0:41 / /home rw shared:2 - btrfs /dev/sda3 rw
27 22 0:42 / /run/user/1000 rw - tmpfs tmpfs rw
28 22 0:43 / /mnt/auto rw - autofs systemd-1 rw
29 22 8:2 / /home rw - btrfs /dev/sda3 rw
broken line
";
        let mounts = parse_mountinfo(text);
        assert_eq!(mounts.len(), 8);
        assert_eq!(
            mounts[2],
            Mount {
                mount_point: PathBuf::from("/run/media/user/My Stick"),
                fs_type: "vfat".into()
            }
        );
        assert_eq!(
            volume_topdirs(&mounts),
            [
                PathBuf::from("/"),
                PathBuf::from("/run/media/user/My Stick"),
                PathBuf::from("/home")
            ]
        );
    }

    #[test]
    fn unescapes_mount_points() {
        assert_eq!(unescape_octal(r"/a\040b\011c\134d"), b"/a b\tc\\d");
        assert_eq!(unescape_octal(r"/odd\04"), br"/odd\04");
        assert_eq!(unescape_octal(r"/not\999"), br"/not\999");
    }
}
