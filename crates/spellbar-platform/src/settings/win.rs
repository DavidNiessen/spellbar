//! Opening Settings pages, Control Panel items and Windows Tools on Windows.

use std::ffi::OsStr;

use super::{SettingsPage, SettingsPageInfo, SettingsPlatform, Target, info};
use crate::apps::shell_execute;
use crate::{Error, Result};

pub(super) fn available(platform: SettingsPlatform) -> Vec<SettingsPageInfo> {
    platform
        .catalogs()
        .iter()
        .flat_map(|catalog| catalog.pages.iter().map(|page| info(page, catalog.app)))
        .collect()
}

pub(super) fn open(page: &SettingsPage) -> Result<()> {
    match page.target {
        Target::MsSettings(name) => crate::shell::open_url(&format!("ms-settings:{name}")),
        Target::WindowsTool { program, args } => shell_execute(
            page.title,
            OsStr::new(program),
            Some("open"),
            &args.join(" "),
            None,
        ),
        _ => Err(Error::unsupported(format!(
            "{} is not a Windows settings page",
            page.title
        ))),
    }
}
