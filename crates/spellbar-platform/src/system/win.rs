//! Windows: Win32 power, session and shell APIs.
//!
//! - **Lock screen**: `LockWorkStation`, unless a policy disables locking.
//! - **Sleep**: `SetSuspendState` on machines with S1–S3 sleep. Modern Standby (S0 low power
//!   idle) machines have no public API to enter standby; there Spellbar turns the displays off,
//!   which lets Windows enter Modern Standby as it does after the display timeout.
//! - **Restart, shut down**: `InitiateShutdownW` without a grace period or forced closing, so
//!   applications can still save work or cancel. Shutting down keeps Fast Startup (hybrid
//!   shutdown) when it is enabled, like the Start menu. Both need `SeShutdownPrivilege`,
//!   which is enabled for the process first.
//! - **Sign out**: `ExitWindowsEx(EWX_LOGOFF)`.
//! - **Recycle Bin**: `SHQueryRecycleBinW` and `SHEmptyRecycleBinW` over all drives; opened as
//!   the `shell:RecycleBinFolder` folder.
//! - **Appearance**: `AppsUseLightTheme` and `SystemUsesLightTheme` under
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`; both are written,
//!   then `WM_SETTINGCHANGE` with `ImmersiveColorSet` tells the shell and apps to update.
//! - **Eject**: removable drives and optical drives with media are locked, dismounted and
//!   ejected with the volume `IOCTL`s (`FSCTL_LOCK_VOLUME`, `FSCTL_DISMOUNT_VOLUME`,
//!   `IOCTL_STORAGE_EJECT_MEDIA`). A volume with open files is left alone. External disks that
//!   Windows reports as fixed drives (many USB hard disks) are not ejected: that needs the
//!   device's "safely remove" request, which has no per-volume API.

pub(super) mod automation;

use std::ffi::c_void;
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NOT_ALL_ASSIGNED, GENERIC_READ, GENERIC_WRITE,
    GetLastError, HANDLE, LPARAM, LUID, WPARAM,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_EJECT_MEDIA,
    IOCTL_STORAGE_MEDIA_REMOVAL, PREVENT_MEDIA_REMOVAL,
};
use windows::Win32::System::Power::{
    GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::System::Shutdown::{
    EWX_LOGOFF, ExitWindowsEx, InitiateShutdownW, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER, SHUTDOWN_FLAGS, SHUTDOWN_HYBRID,
    SHUTDOWN_POWEROFF, SHUTDOWN_RESTART,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::{DRIVE_CDROM, DRIVE_REMOVABLE};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION,
    SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SW_SHOWNORMAL,
    SendMessageTimeoutW, WM_SETTINGCHANGE, WM_SYSCOMMAND,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::{Appearance, SystemCommand, TrashInfo};
use crate::apps::ComGuard;
use crate::{Error, Result};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
const SYSTEM_POLICIES: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Policies\System");
const SESSION_POWER: PCWSTR = w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power");

/// How often and how long to retry locking a volume that is briefly in use.
const LOCK_ATTEMPTS: u32 = 10;
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(200);

pub(super) fn available() -> Vec<SystemCommand> {
    let lock_disabled = read_dword(
        HKEY_CURRENT_USER,
        SYSTEM_POLICIES,
        w!("DisableLockWorkstation"),
    )
    .is_some_and(|value| value != 0);
    let caps = power_capabilities();
    let can_sleep = caps
        .as_ref()
        .is_none_or(|caps| caps.SystemS1 || caps.SystemS2 || caps.SystemS3 || caps.AoAc);
    SystemCommand::ALL
        .into_iter()
        .filter(|command| match command {
            SystemCommand::LockScreen => !lock_disabled,
            SystemCommand::Sleep => can_sleep,
            _ => true,
        })
        .collect()
}

pub(super) fn run(command: SystemCommand) -> Result<()> {
    match command {
        SystemCommand::LockScreen => {
            // SAFETY: no preconditions; fails if the session cannot be locked.
            unsafe { LockWorkStation() }.map_err(|err| Error::os("LockWorkStation", err))
        }
        SystemCommand::Sleep => sleep(),
        SystemCommand::Restart => shut_down(SHUTDOWN_RESTART),
        SystemCommand::ShutDown => shut_down(SHUTDOWN_POWEROFF),
        SystemCommand::LogOut => {
            // SAFETY: no pointers involved; logging off needs no privilege.
            unsafe { ExitWindowsEx(EWX_LOGOFF, shutdown_reason()) }
                .map_err(|err| Error::os("ExitWindowsEx", err))
        }
        SystemCommand::EmptyTrash => empty_recycle_bin(),
        SystemCommand::OpenTrash => open_recycle_bin(),
        SystemCommand::ToggleAppearance => super::toggle_appearance(),
        SystemCommand::EjectAll => eject_all(),
    }
}

pub(super) fn trash_info() -> Result<TrashInfo> {
    let info = query_recycle_bin()?;
    Ok(TrashInfo {
        items: u64::try_from(info.i64NumItems).unwrap_or(0),
        bytes: u64::try_from(info.i64Size).ok(),
    })
}

#[expect(clippy::unnecessary_wraps, reason = "same signature on every platform")]
pub(super) fn appearance() -> Result<Appearance> {
    // The value is absent on fresh profiles, which use the light appearance.
    Ok(
        match read_dword(HKEY_CURRENT_USER, PERSONALIZE, w!("AppsUseLightTheme")) {
            Some(0) => Appearance::Dark,
            _ => Appearance::Light,
        },
    )
}

pub(super) fn set_appearance(appearance: Appearance) -> Result<()> {
    let light = u32::from(appearance == Appearance::Light);
    for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        write_dword(HKEY_CURRENT_USER, PERSONALIZE, name, light)?;
    }
    let area = w!("ImmersiveColorSet");
    // SAFETY: `area` is a static NUL-terminated string; the call does not keep it.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(area.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
    }
    Ok(())
}

fn shutdown_reason() -> windows::Win32::System::Shutdown::SHUTDOWN_REASON {
    SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED
}

fn power_capabilities() -> Option<SYSTEM_POWER_CAPABILITIES> {
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: `caps` is a valid out structure.
    unsafe { GetPwrCapabilities(&raw mut caps) }.then_some(caps)
}

fn sleep() -> Result<()> {
    let caps = power_capabilities();
    let classic = caps
        .as_ref()
        .is_none_or(|caps| caps.SystemS1 || caps.SystemS2 || caps.SystemS3);
    if !classic {
        if caps.as_ref().is_some_and(|caps| caps.AoAc) {
            return turn_displays_off();
        }
        return Err(Error::unsupported("sleep on this computer"));
    }
    enable_shutdown_privilege()?;
    // SAFETY: plain call; returns after the computer wakes up again.
    if unsafe { SetSuspendState(false, false, false) } {
        Ok(())
    } else {
        Err(Error::os(
            "SetSuspendState",
            windows::core::Error::from_thread(),
        ))
    }
}

/// Asks every top-level window's default handler to turn the displays off.
fn turn_displays_off() -> Result<()> {
    // SAFETY: posting a system command with no pointers involved.
    unsafe {
        PostMessageW(
            Some(HWND_BROADCAST),
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        )
    }
    .map_err(|err| Error::os("SC_MONITORPOWER", err))
}

fn shut_down(kind: SHUTDOWN_FLAGS) -> Result<()> {
    enable_shutdown_privilege()?;
    let hybrid = kind == SHUTDOWN_POWEROFF && fast_startup_enabled();
    let initiate = |flags: SHUTDOWN_FLAGS| {
        // SAFETY: null machine name and message; no grace period, so no warning dialog.
        unsafe { InitiateShutdownW(PCWSTR::null(), PCWSTR::null(), 0, flags, shutdown_reason()) }
    };
    let mut status = initiate(if hybrid { kind | SHUTDOWN_HYBRID } else { kind });
    if status != 0 && hybrid {
        log::debug!("hybrid shutdown failed with {status}, shutting down fully");
        status = initiate(kind);
    }
    if status == 0 {
        Ok(())
    } else {
        Err(Error::os(
            "InitiateShutdownW",
            windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(status)),
        ))
    }
}

/// Fast Startup is on when it is enabled and a hibernation file exists.
fn fast_startup_enabled() -> bool {
    let enabled = read_dword(HKEY_LOCAL_MACHINE, SESSION_POWER, w!("HiberbootEnabled")) == Some(1);
    enabled && power_capabilities().is_some_and(|caps| caps.HiberFilePresent)
}

/// Enables `SeShutdownPrivilege` in the process token; users have it, but it is disabled by
/// default.
fn enable_shutdown_privilege() -> Result<()> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle of the current process needs no closing; `token` is closed by
    // the guard.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &raw mut token,
        )
    }
    .map_err(|err| Error::os("OpenProcessToken", err))?;
    let token = HandleGuard(token);

    let mut luid = LUID::default();
    // SAFETY: valid name and out pointer.
    unsafe { LookupPrivilegeValueW(PCWSTR::null(), SE_SHUTDOWN_NAME, &raw mut luid) }
        .map_err(|err| Error::os("LookupPrivilegeValueW", err))?;
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: `privileges` is fully initialized; no previous state is requested.
    unsafe { AdjustTokenPrivileges(token.0, false, Some(&raw const privileges), 0, None, None) }
        .map_err(|err| Error::os("AdjustTokenPrivileges", err))?;
    // It succeeds without enabling anything when the user lacks the privilege.
    // SAFETY: reads the calling thread's last error.
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err(Error::os(
            "AdjustTokenPrivileges",
            "this user may not shut down the computer",
        ));
    }
    Ok(())
}

fn query_recycle_bin() -> Result<SHQUERYRBINFO> {
    let mut info = SHQUERYRBINFO {
        cbSize: u32::try_from(size_of::<SHQUERYRBINFO>()).unwrap_or(u32::MAX),
        ..Default::default()
    };
    // SAFETY: a null root path queries all drives; `info` has its size set.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &raw mut info) }
        .map_err(|err| Error::os("SHQueryRecycleBinW", err))?;
    Ok(info)
}

fn empty_recycle_bin() -> Result<()> {
    let _com = ComGuard::new();
    // Emptying an empty Recycle Bin is reported as an error.
    if query_recycle_bin()?.i64NumItems == 0 {
        return Ok(());
    }
    // SAFETY: a null root path empties the Recycle Bins of all drives. Spellbar has asked for
    // confirmation; Explorer's progress window and sound remain.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION) }
        .map_err(|err| Error::os("SHEmptyRecycleBinW", err))
}

pub(super) fn move_to_trash(path: &std::path::Path) -> Result<()> {
    let _com = ComGuard::new();
    let recycle = || -> windows::core::Result<bool> {
        // SAFETY: COM is initialised on this thread; every interface is released on drop.
        unsafe {
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            // No questions or progress, except Windows' own warning when an item cannot be
            // recycled and would be deleted for good.
            operation.SetOperationFlags(
                FOF_ALLOWUNDO
                    | FOF_NOCONFIRMATION
                    | FOF_SILENT
                    | FOF_NOERRORUI
                    | FOF_WANTNUKEWARNING
                    | FOFX_RECYCLEONDELETE,
            )?;
            let item: IShellItem =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
            operation.DeleteItem(&item, None)?;
            operation.PerformOperations()?;
            Ok(operation.GetAnyOperationsAborted()?.as_bool())
        }
    };
    match recycle() {
        Ok(false) => Ok(()),
        Ok(true) => Err(Error::os(
            "IFileOperation",
            format!("moving {} to the Recycle Bin was cancelled", path.display()),
        )),
        Err(err) => Err(Error::os("IFileOperation", err)),
    }
}

fn open_recycle_bin() -> Result<()> {
    let _com = ComGuard::new();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(u32::MAX),
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: w!("shell:RecycleBinFolder"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` is fully initialized and its string is static.
    unsafe { ShellExecuteExW(&raw mut info) }
        .map_err(|err| Error::launch("shell:RecycleBinFolder", err))
}

fn read_dword(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = u32::try_from(size_of::<u32>()).unwrap_or(4);
    // SAFETY: the buffer and its size describe `value`.
    let status = unsafe {
        RegGetValueW(
            root,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    if status.is_ok() {
        Some(value)
    } else {
        if status != ERROR_FILE_NOT_FOUND {
            log::debug!("cannot read a registry value: {status:?}");
        }
        None
    }
}

fn write_dword(root: HKEY, key: PCWSTR, name: PCWSTR, value: u32) -> Result<()> {
    let size = u32::try_from(size_of::<u32>()).unwrap_or(4);
    // SAFETY: the data pointer and size describe `value`; the key is created if missing.
    let status = unsafe {
        RegSetKeyValueW(
            root,
            key,
            name,
            REG_DWORD.0,
            Some((&raw const value).cast::<c_void>()),
            size,
        )
    };
    status.ok().map_err(|err| Error::os("RegSetKeyValueW", err))
}

/// Closes a handle when dropped.
struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn eject_all() -> Result<()> {
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .and_then(|drive| drive.bytes().next())
        .map(|letter| letter.to_ascii_uppercase());
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    let mut failures = Vec::new();
    for letter in b'A'..=b'Z' {
        if mask & (1 << (letter - b'A')) == 0 || Some(letter) == system_drive {
            continue;
        }
        let letter = char::from(letter);
        let root = HSTRING::from(format!(r"{letter}:\"));
        // SAFETY: `root` is a valid NUL-terminated path.
        let kind = unsafe { GetDriveTypeW(&root) };
        if kind != DRIVE_REMOVABLE && kind != DRIVE_CDROM {
            continue;
        }
        // An empty card reader or optical drive has no volume to eject.
        // SAFETY: all optional outputs are omitted.
        if unsafe { GetVolumeInformationW(&root, None, None, None, None, None) }.is_err() {
            continue;
        }
        if let Err(err) = eject_volume(letter, kind == DRIVE_CDROM) {
            log::warn!("cannot eject {letter}: {err}");
            failures.push(format!("{letter}: {err}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(Error::os("eject", failures.join("; ")))
    }
}

fn eject_volume(letter: char, optical: bool) -> windows::core::Result<()> {
    let access = if optical {
        GENERIC_READ.0
    } else {
        GENERIC_READ.0 | GENERIC_WRITE.0
    };
    // SAFETY: opening the volume device by its DOS name; closed by the guard.
    let handle = unsafe {
        CreateFileW(
            &HSTRING::from(format!(r"\\.\{letter}:")),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }?;
    let volume = HandleGuard(handle);
    let control = |code: u32, input: Option<(*const c_void, u32)>| {
        let mut returned = 0u32;
        // SAFETY: the input buffer, if any, is valid for its size; there is no output buffer.
        unsafe {
            DeviceIoControl(
                volume.0,
                code,
                input.map(|(ptr, _)| ptr),
                input.map_or(0, |(_, len)| len),
                None,
                0,
                Some(&raw mut returned),
                None,
            )
        }
    };

    // Locking fails while files are open; a short wait covers indexers and antivirus scans.
    let mut locked = control(FSCTL_LOCK_VOLUME, None);
    for _ in 1..LOCK_ATTEMPTS {
        if locked.is_ok() {
            break;
        }
        std::thread::sleep(LOCK_RETRY_DELAY);
        locked = control(FSCTL_LOCK_VOLUME, None);
    }
    locked?;
    control(FSCTL_DISMOUNT_VOLUME, None)?;
    let allow = PREVENT_MEDIA_REMOVAL {
        PreventMediaRemoval: false,
    };
    let size = u32::try_from(size_of::<PREVENT_MEDIA_REMOVAL>()).unwrap_or(1);
    control(
        IOCTL_STORAGE_MEDIA_REMOVAL,
        Some(((&raw const allow).cast::<c_void>(), size)),
    )?;
    control(IOCTL_STORAGE_EJECT_MEDIA, None)
}
