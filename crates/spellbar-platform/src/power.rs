//! Whether the computer runs on battery, so background work such as indexing file contents
//! can wait for a charger.
//!
//! | System | How |
//! | --- | --- |
//! | macOS | `IOPSGetProvidingPowerSourceType` (IOKit) |
//! | Windows | `GetSystemPowerStatus`: the AC line is offline |
//! | Linux | `/sys/class/power_supply`: a battery is discharging and no mains supply is online |

/// Whether the computer draws its power from a battery now. `false` for desktops and when
/// the system does not say.
pub fn on_battery() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::on_battery(std::path::Path::new("/sys/class/power_supply"))
    }
    #[cfg(target_os = "macos")]
    {
        macos::on_battery()
    }
    #[cfg(windows)]
    {
        windows::on_battery()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

#[cfg(any(target_os = "linux", test))]
mod linux {
    use std::path::Path;

    /// From the supplies below `dir`: a mains or USB supply online means no; otherwise a
    /// system battery (not a mouse's) that is discharging means yes.
    pub(super) fn on_battery(dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        let read = |path: &Path, name: &str| {
            std::fs::read_to_string(path.join(name))
                .map(|text| text.trim().to_owned())
                .unwrap_or_default()
        };
        let mut discharging = false;
        for entry in entries.flatten() {
            let path = entry.path();
            match read(&path, "type").as_str() {
                "Mains" | "USB" => {
                    if read(&path, "online") == "1" {
                        return false;
                    }
                }
                "Battery" => {
                    // Peripheral batteries (mice, headsets) say "Device".
                    let system = read(&path, "scope");
                    if system.is_empty() || system == "System" {
                        discharging |= read(&path, "status") == "Discharging";
                    }
                }
                _ => {}
            }
        }
        discharging
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2_core_foundation::{CFRetained, CFString, CFType};

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *mut CFType;
        fn IOPSGetProvidingPowerSourceType(snapshot: *const CFType) -> *const CFString;
    }

    /// `kIOPSBatteryPowerValue`.
    const BATTERY_POWER: &str = "Battery Power";

    pub(super) fn on_battery() -> bool {
        // SAFETY: the function follows the Create rule; a null result means no information.
        let snapshot = unsafe { IOPSCopyPowerSourcesInfo() };
        let Some(snapshot) = std::ptr::NonNull::new(snapshot) else {
            return false;
        };
        // SAFETY: the snapshot was created for us and is released when dropped.
        let snapshot: CFRetained<CFType> = unsafe { CFRetained::from_raw(snapshot) };
        // SAFETY: the snapshot is valid; the result follows the Get rule and lives as long as
        // the snapshot, which outlives its use here.
        let kind = unsafe { IOPSGetProvidingPowerSourceType(&raw const *snapshot) };
        // SAFETY: a non-null result is a valid CFString owned by the snapshot.
        unsafe { kind.as_ref() }.is_some_and(|kind| kind.to_string() == BATTERY_POWER)
    }
}

#[cfg(windows)]
mod windows {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    pub(super) fn on_battery() -> bool {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: the function fills the structure it is given.
        if unsafe { GetSystemPowerStatus(&raw mut status) }.is_err() {
            return false;
        }
        // 0: offline, 1: online, 255: unknown.
        status.ACLineStatus == 0
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::linux::on_battery;

    fn supply(dir: &Path, name: &str, files: &[(&str, &str)]) {
        let path = dir.join(name);
        fs::create_dir_all(&path).expect("mkdir");
        for (file, text) in files {
            fs::write(path.join(file), format!("{text}\n")).expect("write");
        }
    }

    #[test]
    fn reads_the_power_supplies() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!on_battery(&dir.path().join("missing")));
        supply(
            dir.path(),
            "BAT0",
            &[("type", "Battery"), ("status", "Discharging")],
        );
        supply(
            dir.path(),
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert!(on_battery(dir.path()));
        supply(dir.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        assert!(!on_battery(dir.path()));

        let desktop = tempfile::tempdir().expect("tempdir");
        supply(
            desktop.path(),
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert!(
            !on_battery(desktop.path()),
            "a mouse's battery does not count"
        );
    }
}
