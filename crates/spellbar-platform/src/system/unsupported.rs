//! Fallback for platforms without system command support.

use super::{Appearance, SystemCommand, TrashInfo};
use crate::{Error, Result};

pub(super) fn available() -> Vec<SystemCommand> {
    Vec::new()
}

pub(super) fn run(command: SystemCommand) -> Result<()> {
    Err(Error::unsupported(format!(
        "the {command} system command on this platform"
    )))
}

pub(super) fn trash_info() -> Result<TrashInfo> {
    Err(Error::unsupported("the trash on this platform"))
}

pub(super) fn move_to_trash(_path: &std::path::Path) -> Result<()> {
    Err(Error::unsupported("the trash on this platform"))
}

pub(super) fn appearance() -> Result<Appearance> {
    Err(Error::unsupported("the system appearance on this platform"))
}

pub(super) fn set_appearance(_appearance: Appearance) -> Result<()> {
    Err(Error::unsupported("the system appearance on this platform"))
}

pub(super) mod automation {
    use crate::system::automation::Automation;
    use crate::{Error, Result};

    pub(crate) fn available() -> Vec<Automation> {
        Vec::new()
    }

    pub(crate) fn run(automation: Automation, _level: Option<u8>) -> Result<String> {
        Err(Error::unsupported(format!("{automation} on this platform")))
    }

    pub(crate) fn do_not_disturb() -> Result<bool> {
        Err(Error::unsupported("Do Not Disturb on this platform"))
    }

    pub(crate) fn set_do_not_disturb(_on: bool) -> Result<()> {
        Err(Error::unsupported("Do Not Disturb on this platform"))
    }
}
