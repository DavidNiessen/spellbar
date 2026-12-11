//! Ejecting removable disks through `UDisks2`, as file managers do.
//!
//! For each removable or ejectable drive with something mounted or unlocked on it: unmount
//! its file systems, lock its encrypted containers, then eject optical media and power off
//! other drives that support it (which makes them safe to unplug), or eject them otherwise.
//! `UDisks2` asks for authentication through polkit where its policy requires it. Drives the
//! system uses (`HintSystem`) or hides (`HintIgnore`) are left alone.

use std::collections::{BTreeMap, HashMap};

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::session::connect;
use crate::{Error, Result};

const UDISKS: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
const NO_PATH: &str = "/";

/// Unmounting can wait for buffers to be written; ejecting can wait for authentication.
const TIMEOUT: std::time::Duration = std::time::Duration::from_mins(5);

/// The bus name to probe for availability.
pub(super) const SERVICE: &str = UDISKS;

/// A block device as `UDisks2` describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "mirrors D-Bus properties")]
pub(super) struct BlockDevice {
    pub path: String,
    /// The drive object, or `/` for devices without one (such as unlocked encrypted devices).
    pub drive: String,
    /// For an unlocked encrypted device, the encrypted block device it comes from, else `/`.
    pub crypto_backing: String,
    pub hint_system: bool,
    pub hint_ignore: bool,
    /// Whether it has a file system mounted.
    pub mounted: bool,
    /// Whether it is an encrypted container that is currently unlocked.
    pub unlocked: bool,
}

/// A drive as `UDisks2` describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "mirrors D-Bus properties")]
pub(super) struct Drive {
    pub path: String,
    pub removable: bool,
    pub ejectable: bool,
    pub can_power_off: bool,
    pub optical: bool,
}

/// How to detach a drive once its file systems are unmounted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Detach {
    Eject,
    PowerOff,
    /// Neither is supported; unmounting is all that can be done.
    None,
}

/// What to do with one drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DrivePlan {
    pub drive: String,
    /// File systems to unmount, unlocked (cleartext) devices first.
    pub unmount: Vec<String>,
    /// Encrypted containers to lock after unmounting.
    pub lock: Vec<String>,
    pub detach: Detach,
}

/// Decides what to unmount, lock and detach.
pub(super) fn plan(blocks: &[BlockDevice], drives: &[Drive]) -> Vec<DrivePlan> {
    let blocks_by_path: HashMap<&str, &BlockDevice> =
        blocks.iter().map(|b| (b.path.as_str(), b)).collect();
    let drive_of = |block: &BlockDevice| -> Option<String> {
        let mut current = block;
        // Unlocked devices have no drive; follow the chain to the encrypted partition.
        for _ in 0..8 {
            if current.drive != NO_PATH && !current.drive.is_empty() {
                return Some(current.drive.clone());
            }
            current = blocks_by_path.get(current.crypto_backing.as_str())?;
        }
        None
    };

    let mut plans: BTreeMap<String, DrivePlan> = BTreeMap::new();
    for block in blocks {
        if block.hint_system || block.hint_ignore || !(block.mounted || block.unlocked) {
            continue;
        }
        let Some(drive_path) = drive_of(block) else {
            continue;
        };
        let Some(drive) = drives.iter().find(|d| d.path == drive_path) else {
            continue;
        };
        if !(drive.removable || drive.ejectable) {
            continue;
        }
        let plan = plans
            .entry(drive_path.clone())
            .or_insert_with(|| DrivePlan {
                drive: drive_path,
                unmount: Vec::new(),
                lock: Vec::new(),
                detach: detach_for(drive),
            });
        if block.mounted {
            plan.unmount.push(block.path.clone());
        }
        if block.unlocked {
            plan.lock.push(block.path.clone());
        }
    }
    let mut plans: Vec<DrivePlan> = plans.into_values().collect();
    for plan in &mut plans {
        // Unmount devices inside encrypted containers before anything else.
        plan.unmount.sort_by_key(|path| {
            let is_cleartext = blocks_by_path
                .get(path.as_str())
                .is_some_and(|b| b.crypto_backing != NO_PATH && !b.crypto_backing.is_empty());
            (!is_cleartext, path.clone())
        });
        plan.lock.sort();
    }
    plans
}

fn detach_for(drive: &Drive) -> Detach {
    if drive.optical && drive.ejectable {
        Detach::Eject
    } else if drive.can_power_off {
        Detach::PowerOff
    } else if drive.ejectable {
        Detach::Eject
    } else {
        Detach::None
    }
}

type Interfaces = HashMap<String, HashMap<String, OwnedValue>>;

fn bool_prop(props: &HashMap<String, OwnedValue>, key: &str) -> bool {
    props
        .get(key)
        .and_then(|v| v.downcast_ref::<bool>().ok())
        .unwrap_or(false)
}

fn path_prop(props: &HashMap<String, OwnedValue>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| match &**v {
            Value::ObjectPath(path) => Some(path.to_string()),
            _ => None,
        })
        .unwrap_or_else(|| NO_PATH.to_owned())
}

fn has_entries(props: &HashMap<String, OwnedValue>, key: &str) -> bool {
    props.get(key).is_some_and(|v| match &**v {
        Value::Array(array) => !array.is_empty(),
        _ => false,
    })
}

/// Converts the `UDisks2` object tree into block devices and drives.
pub(super) fn parse_objects(
    objects: &HashMap<OwnedObjectPath, Interfaces>,
) -> (Vec<BlockDevice>, Vec<Drive>) {
    let mut blocks = Vec::new();
    let mut drives = Vec::new();
    for (path, interfaces) in objects {
        if let Some(block) = interfaces.get(BLOCK) {
            let unlocked = interfaces
                .get(ENCRYPTED)
                .is_some_and(|enc| path_prop(enc, "CleartextDevice") != NO_PATH);
            blocks.push(BlockDevice {
                path: path.to_string(),
                drive: path_prop(block, "Drive"),
                crypto_backing: path_prop(block, "CryptoBackingDevice"),
                hint_system: bool_prop(block, "HintSystem"),
                hint_ignore: bool_prop(block, "HintIgnore"),
                mounted: interfaces
                    .get(FILESYSTEM)
                    .is_some_and(|fs| has_entries(fs, "MountPoints")),
                unlocked,
            });
        }
        if let Some(drive) = interfaces.get(DRIVE) {
            drives.push(Drive {
                path: path.to_string(),
                removable: bool_prop(drive, "Removable") || bool_prop(drive, "MediaRemovable"),
                ejectable: bool_prop(drive, "Ejectable"),
                can_power_off: bool_prop(drive, "CanPowerOff"),
                optical: bool_prop(drive, "Optical"),
            });
        }
    }
    blocks.sort_by(|a, b| a.path.cmp(&b.path));
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    (blocks, drives)
}

pub(super) fn eject_all() -> Result<()> {
    let conn = connect(true, TIMEOUT).map_err(|err| Error::os("UDisks2", err))?;
    let reply = conn
        .call_method(
            Some(UDISKS),
            "/org/freedesktop/UDisks2",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .map_err(|err| Error::os("UDisks2", err))?;
    let objects: HashMap<OwnedObjectPath, Interfaces> = reply
        .body()
        .deserialize()
        .map_err(|err| Error::os("UDisks2", err))?;
    let (blocks, drives) = parse_objects(&objects);

    let mut failures = Vec::new();
    for plan in plan(&blocks, &drives) {
        if let Err(err) = execute(&conn, &plan) {
            log::warn!("cannot eject {}: {err}", plan.drive);
            failures.push(err.to_string());
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(Error::os("UDisks2", failures.join("; ")))
    }
}

fn execute(conn: &Connection, plan: &DrivePlan) -> zbus::Result<()> {
    let options: HashMap<&str, Value<'_>> = HashMap::new();
    let call = |path: &str, interface: &str, method: &str| {
        conn.call_method(Some(UDISKS), path, Some(interface), method, &(&options,))
            .map(drop)
    };
    for path in &plan.unmount {
        call(path, FILESYSTEM, "Unmount")?;
    }
    for path in &plan.lock {
        call(path, ENCRYPTED, "Lock")?;
    }
    match plan.detach {
        Detach::Eject => call(&plan.drive, DRIVE, "Eject"),
        Detach::PowerOff => call(&plan.drive, DRIVE, "PowerOff"),
        Detach::None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(path: &str, drive: &str) -> BlockDevice {
        BlockDevice {
            path: path.into(),
            drive: drive.into(),
            crypto_backing: NO_PATH.into(),
            ..BlockDevice::default()
        }
    }

    fn drive(path: &str) -> Drive {
        Drive {
            path: path.into(),
            ..Drive::default()
        }
    }

    #[test]
    fn plans_usb_sticks_optical_media_and_encrypted_disks() {
        let blocks = vec![
            // Internal disk: never touched.
            BlockDevice {
                mounted: true,
                hint_system: true,
                ..block("/b/nvme0n1p2", "/d/nvme")
            },
            // USB stick with one mounted partition and one that is not mounted.
            BlockDevice {
                mounted: true,
                ..block("/b/sdb1", "/d/stick")
            },
            block("/b/sdb2", "/d/stick"),
            // Optical disc.
            BlockDevice {
                mounted: true,
                ..block("/b/sr0", "/d/dvd")
            },
            // Encrypted USB disk: the container and the unlocked device inside it.
            BlockDevice {
                unlocked: true,
                ..block("/b/sdc1", "/d/usbdisk")
            },
            BlockDevice {
                mounted: true,
                crypto_backing: "/b/sdc1".into(),
                ..block("/b/dm_2d0", NO_PATH)
            },
            // Removable but nothing mounted: nothing to do.
            block("/b/mmcblk0p1", "/d/card"),
            // Ignored by the desktop.
            BlockDevice {
                mounted: true,
                hint_ignore: true,
                ..block("/b/sdd1", "/d/hidden")
            },
        ];
        let drives = vec![
            drive("/d/nvme"),
            Drive {
                removable: true,
                ejectable: true,
                can_power_off: true,
                ..drive("/d/stick")
            },
            Drive {
                removable: true,
                ejectable: true,
                optical: true,
                can_power_off: true,
                ..drive("/d/dvd")
            },
            Drive {
                removable: true,
                can_power_off: true,
                ..drive("/d/usbdisk")
            },
            Drive {
                removable: true,
                ejectable: true,
                ..drive("/d/card")
            },
            Drive {
                removable: true,
                ..drive("/d/hidden")
            },
        ];

        let plans = plan(&blocks, &drives);
        assert_eq!(
            plans,
            vec![
                DrivePlan {
                    drive: "/d/dvd".into(),
                    unmount: vec!["/b/sr0".into()],
                    lock: vec![],
                    detach: Detach::Eject,
                },
                DrivePlan {
                    drive: "/d/stick".into(),
                    unmount: vec!["/b/sdb1".into()],
                    lock: vec![],
                    detach: Detach::PowerOff,
                },
                DrivePlan {
                    drive: "/d/usbdisk".into(),
                    unmount: vec!["/b/dm_2d0".into()],
                    lock: vec!["/b/sdc1".into()],
                    detach: Detach::PowerOff,
                },
            ]
        );
    }

    #[test]
    fn picks_how_to_detach() {
        let d = |ejectable, can_power_off, optical| Drive {
            ejectable,
            can_power_off,
            optical,
            ..drive("/d")
        };
        assert_eq!(detach_for(&d(true, true, true)), Detach::Eject);
        assert_eq!(detach_for(&d(true, true, false)), Detach::PowerOff);
        assert_eq!(detach_for(&d(true, false, false)), Detach::Eject);
        assert_eq!(detach_for(&d(false, true, false)), Detach::PowerOff);
        assert_eq!(detach_for(&d(false, false, false)), Detach::None);
    }

    #[test]
    fn parses_the_udisks_object_tree() {
        let owned = |value: Value<'static>| OwnedValue::try_from(value).expect("owned");
        let path = |p: &'static str| {
            owned(Value::ObjectPath(
                zbus::zvariant::ObjectPath::try_from(p).expect("path"),
            ))
        };
        let props = |pairs: Vec<(&str, OwnedValue)>| -> HashMap<String, OwnedValue> {
            pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
        };
        let mount_points = vec![b"/run/media/u/STICK\0".to_vec()];

        let mut objects: HashMap<OwnedObjectPath, Interfaces> = HashMap::new();
        objects.insert(
            OwnedObjectPath::try_from("/org/freedesktop/UDisks2/block_devices/sdb1").expect("path"),
            [
                (
                    BLOCK.to_owned(),
                    props(vec![
                        ("Drive", path("/org/freedesktop/UDisks2/drives/Stick")),
                        ("CryptoBackingDevice", path("/")),
                        ("HintSystem", owned(Value::Bool(false))),
                    ]),
                ),
                (
                    FILESYSTEM.to_owned(),
                    props(vec![("MountPoints", owned(Value::from(mount_points)))]),
                ),
            ]
            .into_iter()
            .collect(),
        );
        objects.insert(
            OwnedObjectPath::try_from("/org/freedesktop/UDisks2/drives/Stick").expect("path"),
            [(
                DRIVE.to_owned(),
                props(vec![
                    ("MediaRemovable", owned(Value::Bool(true))),
                    ("Ejectable", owned(Value::Bool(true))),
                    ("CanPowerOff", owned(Value::Bool(true))),
                ]),
            )]
            .into_iter()
            .collect(),
        );

        let (blocks, drives) = parse_objects(&objects);
        assert_eq!(
            blocks,
            [BlockDevice {
                path: "/org/freedesktop/UDisks2/block_devices/sdb1".into(),
                drive: "/org/freedesktop/UDisks2/drives/Stick".into(),
                crypto_backing: "/".into(),
                mounted: true,
                ..BlockDevice::default()
            }]
        );
        assert_eq!(
            drives,
            [Drive {
                path: "/org/freedesktop/UDisks2/drives/Stick".into(),
                removable: true,
                ejectable: true,
                can_power_off: true,
                optical: false,
            }]
        );
    }
}
