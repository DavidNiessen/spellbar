//! System commands (SYS-1): lock, sleep, restart, shut down, log out, empty and open the
//! trash, toggle dark mode, eject disks. Commands with consequences ask first.

use glinto_core::providers::{Command, CommandsProvider};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Icon, ItemKind, Outcome, SectionKind,
    ToastStyle,
};
use glinto_platform::system::{self, Appearance, SystemCommand, SystemCommandInfo};

/// The commands this machine and session support.
pub fn commands() -> CommandsProvider {
    let commands = system::available().iter().map(command).collect();
    CommandsProvider::new("system", SectionKind::SystemCommands, commands)
}

fn command(info: &SystemCommandInfo) -> Command {
    let target = info.command;
    let trash_name = trash_name(info);
    Command::new(
        info.id,
        info.title,
        move |_: &str, context: &ActionContext| run(target, trash_name, context),
    )
    .with_subtitle(info.subtitle)
    .with_icon(Icon::Glyph {
        name: info.icon.into(),
    })
    .with_keywords(info.keywords)
    .with_kind(ItemKind::SystemCommand)
}

/// "Trash" or "Recycle Bin", as the platform calls it in the command's title.
fn trash_name(info: &SystemCommandInfo) -> &'static str {
    if info.title.contains("Recycle Bin") {
        "Recycle Bin"
    } else {
        "Trash"
    }
}

fn run(
    command: SystemCommand,
    trash: &'static str,
    context: &ActionContext,
) -> Result<Outcome, ActionError> {
    if command.needs_confirmation() && !context.confirmed {
        return question(command, trash);
    }
    system::run(command)?;
    let outcome = match command {
        SystemCommand::EmptyTrash => ActionOutcome::Hud {
            message: format!("{trash} Emptied"),
        },
        SystemCommand::ToggleAppearance => ActionOutcome::Hud {
            message: match system::appearance() {
                Ok(Appearance::Dark) => "Dark Mode On".into(),
                Ok(Appearance::Light) => "Light Mode On".into(),
                Err(_) => "Appearance Changed".into(),
            },
        },
        SystemCommand::EjectAll => ActionOutcome::Hud {
            message: "Disks Ejected".into(),
        },
        _ => ActionOutcome::Close,
    };
    Ok(outcome.into())
}

/// The confirmation for a command that needs one, or a toast when there is nothing to do.
fn question(command: SystemCommand, trash: &'static str) -> Result<Outcome, ActionError> {
    let ask = |title: &str, message: &str, confirm: &str| {
        Ok(ActionOutcome::Confirm {
            confirmation: Confirmation {
                title: title.into(),
                message: Some(message.into()),
                confirm_title: confirm.into(),
                destructive: true,
            },
        }
        .into())
    };
    match command {
        SystemCommand::Restart => ask(
            "Restart your computer?",
            "Apps that are open may ask to save your work first.",
            "Restart",
        ),
        SystemCommand::ShutDown => ask(
            "Shut down your computer?",
            "Apps that are open may ask to save your work first.",
            "Shut Down",
        ),
        SystemCommand::LogOut => {
            let title = command.info().title;
            ask(
                &format!("{title}?"),
                "All apps will quit. Apps that are open may ask to save your work first.",
                title,
            )
        }
        SystemCommand::EmptyTrash => {
            let info = system::trash_info()?;
            if info.items == 0 {
                return Ok(ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: format!("The {trash} is already empty"),
                }
                .into());
            }
            let size = info
                .bytes
                .map(|b| format!(" ({})", format_bytes(b)))
                .unwrap_or_default();
            let items = if info.items == 1 {
                "The item".to_owned()
            } else {
                format!("The {} items", info.items)
            };
            ask(
                &format!("Empty the {trash}?"),
                &format!(
                    "{items} in the {trash}{size} will be deleted permanently. This can't be undone."
                ),
                &format!("Empty {trash}"),
            )
        }
        _ => Err(ActionError::Failed(format!(
            "{command} needs no confirmation"
        ))),
    }
}

/// A size in bytes for people: "1.2 GB", "340 KB", "12 bytes".
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".into()
        } else {
            format!("{bytes} bytes")
        };
    }
    #[allow(clippy::cast_precision_loss, reason = "sizes are shown rounded")]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes_for_people() {
        assert_eq!(format_bytes(0), "0 bytes");
        assert_eq!(format_bytes(1), "1 byte");
        assert_eq!(format_bytes(999), "999 bytes");
        assert_eq!(format_bytes(1_000), "1.0 KB");
        assert_eq!(format_bytes(340_000), "340 KB");
        assert_eq!(format_bytes(1_260_000_000), "1.3 GB");
        assert_eq!(format_bytes(u64::MAX), "18447 PB");
    }

    #[test]
    fn commands_with_consequences_ask_first() {
        for command in [
            SystemCommand::Restart,
            SystemCommand::ShutDown,
            SystemCommand::LogOut,
        ] {
            let outcome = run(command, "Trash", &ActionContext::default())
                .expect("ask")
                .into_action();
            assert!(
                matches!(&outcome, Some(ActionOutcome::Confirm { confirmation }) if confirmation.destructive),
                "{command}: {outcome:?}"
            );
        }
    }

    #[test]
    fn every_available_command_becomes_an_item() {
        let provider = commands();
        let items = glinto_core::Provider::items(&provider);
        assert_eq!(items.len(), system::available().len());
        for item in items.iter() {
            assert_eq!(item.id.provider(), "system");
            assert_eq!(item.kind, ItemKind::SystemCommand);
            assert!(
                SystemCommand::from_id(item.id.key()).is_some(),
                "{}",
                item.id
            );
        }
    }
}
