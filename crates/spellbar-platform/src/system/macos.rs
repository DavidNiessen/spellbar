//! macOS: Apple Events to loginwindow, Finder and System Events, and `NSWorkspace`.
//!
//! - **Lock screen.** macOS has no public API to lock the screen. Spellbar calls
//!   `SACLockScreenImmediate` from the private `login` framework, which is what the system's
//!   own "Lock Screen" menu item uses: it locks at once regardless of the user's password
//!   settings and needs no permission. The framework is loaded at run time, so a future macOS
//!   without it only loses this path: Spellbar then turns the display off (`pmset
//!   displaysleepnow`), which locks only if "Require password after screen saver begins or
//!   display is turned off" is set to "Immediately". Sending the lock keyboard shortcut was
//!   rejected because it needs Accessibility access and depends on the keyboard layout.
//! - **Sleep, restart, shut down, log out.** The `kAESleep`, `kAERestart`, `kAEShutDown` and
//!   `kAEReallyLogOut` Apple Events sent to loginwindow (Technical Q&A QA1134), which ask
//!   applications to quit and let them cancel, without a confirmation dialog. Sleep falls back
//!   to `pmset sleepnow`.
//! - **Empty trash.** Finder's `empty trash` command, which covers the trash of every volume
//!   and handles locked items. The first time, macOS asks the user to allow Spellbar to control
//!   Finder (the app bundle needs `NSAppleEventsUsageDescription`).
//! - **Trash contents.** `~/.Trash` is protected: reading it needs Full Disk Access. Without
//!   it, Finder counts the items if Spellbar may already control Finder (checked without
//!   prompting); otherwise [`trash_info`] fails rather than showing a permission prompt in the
//!   middle of a search.
//! - **Appearance.** Read from the `AppleInterfaceStyle` user default; switched through System
//!   Events (`appearance preferences`), which asks once for permission to control it.
//! - **Eject.** `NSWorkspace unmountAndEjectDeviceAtURL:error:` for every local, ejectable or
//!   removable volume other than the startup volume, disk images included.

pub(super) mod automation;

use std::ffi::{c_long, c_void};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::OnceLock;

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_core_services::{
    AECreateAppleEvent, AECreateDesc, AEDesc, AEDeterminePermissionToAutomateTarget, AEDisposeDesc,
    AEEventID, AESendMessage, AESendMode, kAEDefaultTimeout, kAENoReply, kAEReallyLogOut,
    kAERestart, kAEShutDown, kAESleep, kAnyTransactionID, kAutoGenerateReturnID, kCoreEventClass,
    typeApplicationBundleID, typeNull, typeWildCard,
};
use objc2_foundation::{
    NSArray, NSFileManager, NSNumber, NSString, NSURL, NSURLResourceKey, NSURLVolumeIsEjectableKey,
    NSURLVolumeIsLocalKey, NSURLVolumeIsRemovableKey, NSURLVolumeIsRootFileSystemKey,
    NSUserDefaults, NSVolumeEnumerationOptions,
};

use super::unix_fs::disk_usage;
use super::{Appearance, SystemCommand, TrashInfo};
use crate::{Error, Result};

const LOGINWINDOW: &str = "com.apple.loginwindow";
const FINDER: &str = "com.apple.finder";
const OSASCRIPT: &str = "/usr/bin/osascript";
const PMSET: &str = "/usr/bin/pmset";
const LOGIN_FRAMEWORK: &std::ffi::CStr =
    c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";

/// Emptying a large trash can take longer than the default two-minute Apple Event timeout.
const EMPTY_TRASH: &str = r#"with timeout of 3600 seconds
    tell application id "com.apple.finder" to empty trash
end timeout"#;

/// `errAEEventNotPermitted`: the user denied Spellbar control of the target application.
const EVENT_NOT_PERMITTED: i32 = -1743;

pub(super) fn available() -> Vec<SystemCommand> {
    // Every command works on every supported macOS version; the ones that need permission
    // ask for it when they run.
    SystemCommand::ALL.to_vec()
}

pub(super) fn run(command: SystemCommand) -> Result<()> {
    match command {
        SystemCommand::LockScreen => lock_screen(),
        SystemCommand::Sleep => send_event(LOGINWINDOW, kAESleep).or_else(|err| {
            log::debug!("loginwindow did not accept sleep, using pmset: {err}");
            run_tool(PMSET, &["sleepnow"]).map(drop)
        }),
        SystemCommand::Restart => send_event(LOGINWINDOW, kAERestart),
        SystemCommand::ShutDown => send_event(LOGINWINDOW, kAEShutDown),
        SystemCommand::LogOut => send_event(LOGINWINDOW, kAEReallyLogOut),
        SystemCommand::EmptyTrash => osascript("Finder", EMPTY_TRASH).map(drop),
        SystemCommand::OpenTrash => open_trash(),
        SystemCommand::ToggleAppearance => super::toggle_appearance(),
        SystemCommand::EjectAll => eject_all(),
    }
}

pub(super) fn trash_info() -> Result<TrashInfo> {
    let trash = home()?.join(".Trash");
    match std::fs::read_dir(&trash) {
        Ok(entries) => {
            let mut info = TrashInfo {
                items: 0,
                bytes: Some(0),
            };
            for entry in entries.flatten() {
                if entry.file_name() == ".DS_Store" {
                    continue;
                }
                info.items += 1;
                let bytes = disk_usage(&entry.path());
                info.bytes = info.bytes.map(|total| total.saturating_add(bytes));
            }
            Ok(info)
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            log::debug!("no Full Disk Access to read the trash, asking Finder");
            if !may_control(FINDER) {
                return Err(Error::os(
                    "trash",
                    "reading the trash needs Full Disk Access or permission to control Finder",
                ));
            }
            let count = osascript(
                "Finder",
                r#"tell application id "com.apple.finder" to count items of trash"#,
            )?;
            let items = count.trim().parse().map_err(|_| {
                Error::os(
                    "Finder",
                    format!("unexpected item count {:?}", count.trim()),
                )
            })?;
            Ok(TrashInfo { items, bytes: None })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(TrashInfo {
            items: 0,
            bytes: Some(0),
        }),
        Err(err) => Err(Error::io(trash, err)),
    }
}

pub(super) fn move_to_trash(path: &std::path::Path) -> Result<()> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path)
            .ok_or_else(|| Error::os("NSURL", format!("invalid path {}", path.display())))?;
        let manager = NSFileManager::defaultManager();
        manager
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|err| {
                Error::os(
                    "NSFileManager trashItemAtURL",
                    err.localizedDescription().to_string(),
                )
            })
    })
}

#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(super) fn appearance() -> Result<Appearance> {
    let style = autoreleasepool(|_| {
        NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleInterfaceStyle"))
            .map(|style| style.to_string())
    });
    // The key is absent in light mode.
    Ok(match style.as_deref() {
        Some(style) if style.eq_ignore_ascii_case("dark") => Appearance::Dark,
        _ => Appearance::Light,
    })
}

pub(super) fn set_appearance(appearance: Appearance) -> Result<()> {
    let dark = match appearance {
        Appearance::Dark => "true",
        Appearance::Light => "false",
    };
    let script = format!(
        r#"tell application id "com.apple.systemevents" to tell appearance preferences to set dark mode to {dark}"#
    );
    osascript("System Events", &script).map(drop)
}

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .ok_or_else(|| Error::os("HOME", "the home folder is not set"))
}

/// Locks with `SACLockScreenImmediate` if the private framework provides it, otherwise by
/// turning the display off.
fn lock_screen() -> Result<()> {
    if let Some(lock) = sac_lock_screen_immediate() {
        // SAFETY: the symbol has this signature in every macOS version that ships it; it takes
        // no arguments and may be called from any thread.
        let status = unsafe { lock() };
        if status == 0 {
            return Ok(());
        }
        log::warn!("SACLockScreenImmediate failed with {status}, turning the display off");
    } else {
        log::warn!("SACLockScreenImmediate is unavailable, turning the display off");
    }
    run_tool(PMSET, &["displaysleepnow"]).map(drop)
}

type LockFn = unsafe extern "C" fn() -> i32;

fn sac_lock_screen_immediate() -> Option<LockFn> {
    static LOCK: OnceLock<Option<usize>> = OnceLock::new();
    let address = *LOCK.get_or_init(|| {
        // SAFETY: dlopen and dlsym get valid NUL-terminated strings. The handle is never
        // closed, so the symbol stays valid for the life of the process.
        unsafe {
            let handle = libc::dlopen(LOGIN_FRAMEWORK.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
            if handle.is_null() {
                return None;
            }
            let symbol = libc::dlsym(handle, c"SACLockScreenImmediate".as_ptr());
            (!symbol.is_null()).then_some(symbol as usize)
        }
    });
    // SAFETY: the address is a function exported by the login framework with this signature.
    address.map(|address| unsafe {
        std::mem::transmute::<*mut c_void, LockFn>(address as *mut c_void)
    })
}

/// An Apple Event descriptor, disposed of when dropped.
struct Desc(AEDesc);

impl Desc {
    fn null() -> Self {
        Self(AEDesc {
            descriptorType: typeNull,
            dataHandle: ptr::null_mut(),
        })
    }

    /// An address descriptor for the application with `bundle_id`.
    fn application(bundle_id: &str) -> Result<Self> {
        let mut desc = Self::null();
        let len =
            c_long::try_from(bundle_id.len()).map_err(|err| Error::os("AECreateDesc", err))?;
        // SAFETY: the data pointer and length describe `bundle_id`, which AECreateDesc copies.
        let status = unsafe {
            AECreateDesc(
                typeApplicationBundleID,
                bundle_id.as_ptr().cast(),
                len,
                &raw mut desc.0,
            )
        };
        check("AECreateDesc", status.into())?;
        Ok(desc)
    }
}

impl Drop for Desc {
    fn drop(&mut self) {
        // SAFETY: the descriptor is either null or was created by the Apple Event Manager.
        unsafe { AEDisposeDesc(&raw mut self.0) };
    }
}

fn check(api: &'static str, status: i32) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(Error::os(api, format!("error {status}")))
    }
}

/// Sends a core Apple Event to an application without waiting for a reply.
fn send_event(bundle_id: &str, event: AEEventID) -> Result<()> {
    let target = Desc::application(bundle_id)?;
    let mut apple_event = Desc::null();
    // SAFETY: `target` is a valid address descriptor and `apple_event` a valid out descriptor.
    let status = unsafe {
        AECreateAppleEvent(
            kCoreEventClass,
            event,
            &raw const target.0,
            i16::try_from(kAutoGenerateReturnID).unwrap_or(-1),
            kAnyTransactionID,
            &raw mut apple_event.0,
        )
    };
    check("AECreateAppleEvent", status.into())?;
    let mut reply = Desc::null();
    // SAFETY: both descriptors are valid; with kAENoReply the reply stays a null descriptor.
    let status = unsafe {
        AESendMessage(
            &raw const apple_event.0,
            &raw mut reply.0,
            AESendMode::try_from(kAENoReply).unwrap_or(1),
            c_long::from(kAEDefaultTimeout),
        )
    };
    check("AESendMessage", status)
}

/// Whether Spellbar may send Apple Events to the application, without asking the user.
fn may_control(bundle_id: &str) -> bool {
    let Ok(target) = Desc::application(bundle_id) else {
        return false;
    };
    // SAFETY: `target` is a valid address descriptor.
    let status = unsafe {
        AEDeterminePermissionToAutomateTarget(
            &raw const target.0,
            typeWildCard,
            typeWildCard,
            false,
        )
    };
    status == 0
}

/// Runs an `AppleScript` and returns its result. `app` names the controlled application in the
/// error shown when the user did not allow Spellbar to control it.
fn osascript(app: &str, script: &str) -> Result<String> {
    let output = Command::new(OSASCRIPT)
        .args(["-e", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| Error::launch(OSASCRIPT, err))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains(&format!("({EVENT_NOT_PERMITTED})")) {
        return Err(Error::os(
            "Apple Events",
            format!(
                "Spellbar is not allowed to control {app}. Allow it in System Settings > \
                 Privacy & Security > Automation."
            ),
        ));
    }
    Err(Error::os("AppleScript", stderr.trim()))
}

fn run_tool(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| Error::launch(program, err))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(Error::launch(
            program,
            format!(
                "{}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ))
    }
}

fn open_trash() -> Result<()> {
    let trash = home()?.join(".Trash");
    autoreleasepool(|_| {
        let url = NSURL::from_directory_path(&trash)
            .ok_or_else(|| Error::os("NSURL", format!("invalid path {}", trash.display())))?;
        if NSWorkspace::sharedWorkspace().openURL(&url) {
            Ok(())
        } else {
            Err(Error::os(
                "NSWorkspace openURL",
                "Finder did not open the trash",
            ))
        }
    })
}

fn eject_all() -> Result<()> {
    autoreleasepool(|_| {
        // SAFETY: the resource keys are immutable framework constants.
        let (ejectable, removable, local, root) = unsafe {
            (
                NSURLVolumeIsEjectableKey,
                NSURLVolumeIsRemovableKey,
                NSURLVolumeIsLocalKey,
                NSURLVolumeIsRootFileSystemKey,
            )
        };
        let keys: objc2::rc::Retained<NSArray<NSURLResourceKey>> =
            NSArray::from_slice(&[ejectable, removable, local, root]);
        let Some(volumes) = NSFileManager::defaultManager()
            .mountedVolumeURLsIncludingResourceValuesForKeys_options(
                Some(&keys),
                NSVolumeEnumerationOptions::SkipHiddenVolumes,
            )
        else {
            return Ok(());
        };

        let workspace = NSWorkspace::sharedWorkspace();
        let mut failures = Vec::new();
        for volume in &volumes {
            let Ok(values) = volume.resourceValuesForKeys_error(&keys) else {
                continue;
            };
            let flag = |key: &NSURLResourceKey| {
                values
                    .objectForKey(key)
                    .and_then(|value| value.downcast::<NSNumber>().ok())
                    .is_some_and(|number| number.boolValue())
            };
            if flag(root) || !flag(local) || !(flag(ejectable) || flag(removable)) {
                continue;
            }
            let path = volume.to_file_path();
            if let Err(err) = workspace.unmountAndEjectDeviceAtURL_error(&volume) {
                // Ejecting one volume of a disk also removes the disk's other volumes.
                if path.as_ref().is_some_and(|path| path.exists()) {
                    let message = err.localizedDescription().to_string();
                    log::warn!("cannot eject {path:?}: {message}");
                    failures.push(message);
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(Error::os("NSWorkspace eject", failures.join("; ")))
        }
    })
}
