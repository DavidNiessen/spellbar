//! OS automations on Windows (see [`crate::system::automation`]).
//!
//! The volume goes through the default output's `IAudioEndpointVolume`, showing the desktop and
//! minimizing all windows with the Win+D and Win+M shortcuts, hidden files through
//! Explorer's `Hidden` setting. Focus assist, brightness and the radios have no documented
//! desktop API that works without Windows Runtime capabilities or administrator rights, so they are left
//! out.

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_D, VK_LWIN, VK_M,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::w;

use super::{read_dword, write_dword};
use crate::apps::ComGuard;
use crate::system::automation::{Automation, switch_report, volume_report};
use crate::{Error, Result};

/// One step of the volume, in percent, as the volume keys take.
const STEP: u8 = 2;
const ADVANCED: windows::core::PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");

pub(crate) fn available() -> Vec<Automation> {
    vec![
        Automation::VolumeUp,
        Automation::VolumeDown,
        Automation::ToggleMute,
        Automation::SetVolume,
        Automation::ShowDesktop,
        Automation::HideAllApps,
        Automation::EmptyClipboard,
        Automation::ToggleHiddenFiles,
    ]
}

pub(crate) fn run(automation: Automation, level: Option<u8>) -> Result<String> {
    match automation {
        Automation::VolumeUp => change_volume(|volume| volume.saturating_add(STEP)),
        Automation::VolumeDown => change_volume(|volume| volume.saturating_sub(STEP)),
        Automation::SetVolume => {
            let level = level.ok_or_else(|| Error::unsupported("a volume without a level"))?;
            change_volume(|_| level)
        }
        Automation::ToggleMute => {
            let _com = ComGuard::new();
            let endpoint = endpoint()?;
            // SAFETY: plain COM calls on a live interface.
            let muted = unsafe { endpoint.GetMute() }
                .map_err(|err| Error::os("IAudioEndpointVolume::GetMute", err))?
                .as_bool();
            // SAFETY: as above; no event context.
            unsafe { endpoint.SetMute(!muted, std::ptr::null()) }
                .map_err(|err| Error::os("IAudioEndpointVolume::SetMute", err))?;
            let level = scalar(&endpoint)?;
            Ok(volume_report(level, !muted))
        }
        Automation::ShowDesktop => {
            press_with_windows_key(VK_D)?;
            Ok("Desktop".into())
        }
        Automation::HideAllApps => {
            press_with_windows_key(VK_M)?;
            Ok("Apps Hidden".into())
        }
        Automation::ToggleHiddenFiles => {
            // 1 shows hidden files, 2 hides them.
            let shown = read_dword(HKEY_CURRENT_USER, ADVANCED, w!("Hidden")) == Some(1);
            write_dword(
                HKEY_CURRENT_USER,
                ADVANCED,
                w!("Hidden"),
                if shown { 2 } else { 1 },
            )?;
            // SAFETY: a broadcast without items; open Explorer windows refresh their view.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
            Ok(switch_report("Hidden Files", !shown))
        }
        other => Err(Error::unsupported(format!("{other} on Windows"))),
    }
}

/// The default output device's volume control.
fn endpoint() -> Result<IAudioEndpointVolume> {
    // SAFETY: plain COM creation and calls; COM is initialized by the caller's guard.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|err| Error::os("MMDeviceEnumerator", err))?;
        let device = devices
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .map_err(|err| Error::os("GetDefaultAudioEndpoint", err))?;
        device
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .map_err(|err| Error::os("IMMDevice::Activate", err))
    }
}

fn scalar(endpoint: &IAudioEndpointVolume) -> Result<u8> {
    // SAFETY: a plain COM call on a live interface.
    let level = unsafe { endpoint.GetMasterVolumeLevelScalar() }
        .map_err(|err| Error::os("GetMasterVolumeLevelScalar", err))?;
    Ok(crate::system::automation::percent(f64::from(level) * 100.0))
}

/// Sets the volume to `change(current)` and unmutes, as the volume keys do.
fn change_volume(change: impl FnOnce(u8) -> u8) -> Result<String> {
    let _com = ComGuard::new();
    let endpoint = endpoint()?;
    let level = change(scalar(&endpoint)?).min(100);
    // SAFETY: plain COM calls on a live interface; no event context.
    unsafe {
        endpoint
            .SetMasterVolumeLevelScalar(f32::from(level) / 100.0, std::ptr::null())
            .map_err(|err| Error::os("SetMasterVolumeLevelScalar", err))?;
        endpoint
            .SetMute(false, std::ptr::null())
            .map_err(|err| Error::os("IAudioEndpointVolume::SetMute", err))?;
    }
    Ok(volume_report(level, false))
}

/// Presses Windows+`key`.
fn press_with_windows_key(key: VIRTUAL_KEY) -> Result<()> {
    let key_input = |vk: VIRTUAL_KEY, up: bool| {
        let mut flags = if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        if vk == VK_LWIN {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    };
    let inputs = [
        key_input(VK_LWIN, false),
        key_input(key, false),
        key_input(key, true),
        key_input(VK_LWIN, true),
    ];
    let size = i32::try_from(size_of::<INPUT>()).map_err(|err| Error::os("SendInput", err))?;
    // SAFETY: the inputs are fully initialized and `size` is the size of one.
    let sent = unsafe { SendInput(&inputs, size) };
    if usize::try_from(sent).is_ok_and(|sent| sent == inputs.len()) {
        Ok(())
    } else {
        Err(Error::os("SendInput", windows::core::Error::from_thread()))
    }
}

/// Whether notification banners are held back: Windows has no public API for Focus Assist or
/// Do Not Disturb.
pub(crate) fn do_not_disturb() -> Result<bool> {
    Err(Error::unsupported(
        "Do Not Disturb (Windows has no public API for it)",
    ))
}

pub(crate) fn set_do_not_disturb(_on: bool) -> Result<()> {
    Err(Error::unsupported(
        "Do Not Disturb (Windows has no public API for it)",
    ))
}
