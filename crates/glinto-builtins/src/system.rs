//! System commands (SYS-1): lock, sleep, restart, shut down, log out, empty and open the
//! trash, toggle dark mode, eject disks. Commands with consequences ask first.
//!
//! OS automations (SYS-3) join them: volume, Do Not Disturb, the desktop, brightness, radios,
//! the clipboard and hidden files. Each reports what changed in the HUD; what the platform or
//! session cannot do is not listed.

use glinto_core::providers::{Command, CommandsProvider};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, ArgumentSpec, Confirmation, Icon, ItemKind, Outcome,
    SectionKind, ToastStyle,
};
use glinto_platform::system::automation::{self, Automation, AutomationInfo};
use glinto_platform::system::{self, Appearance, SystemCommand, SystemCommandInfo};

/// The commands and automations this machine and session support.
pub fn commands() -> CommandsProvider {
    let mut commands: Vec<Command> = system::available().iter().map(command).collect();
    commands.extend(automation::available().iter().map(automation_command));
    CommandsProvider::new("system", SectionKind::SystemCommands, commands)
}

fn automation_command(info: &AutomationInfo) -> Command {
    let target = info.automation;
    let command = Command::new(
        info.id,
        info.title,
        move |_: &str, context: &ActionContext| run_automation(target, &context.arguments),
    )
    .with_subtitle(info.subtitle)
    .with_icon(Icon::Glyph {
        name: info.icon.into(),
    })
    .with_keywords(info.keywords)
    .with_kind(ItemKind::SystemCommand);
    if info.takes_level {
        command.with_argument(ArgumentSpec::text("level", "Percent"))
    } else {
        command
    }
}

fn run_automation(automation: Automation, arguments: &[String]) -> Result<Outcome, ActionError> {
    let level = if automation.info().takes_level {
        let text = arguments.first().map_or("", String::as_str);
        match parse_level(text) {
            Some(level) => Some(level),
            None => {
                return Ok(ActionOutcome::Toast {
                    style: ToastStyle::Failure,
                    message: "Enter a volume from 0 to 100".into(),
                }
                .into());
            }
        }
    } else {
        None
    };
    let message = automation::run(automation, level)?;
    Ok(ActionOutcome::Hud { message }.into())
}

/// A level typed as "40", "40%" or " 40 % "; `None` unless it is a whole number up to 100.
fn parse_level(text: &str) -> Option<u8> {
    let text = text.trim();
    let digits = text.strip_suffix('%').unwrap_or(text).trim_end();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u8>().ok().filter(|level| *level <= 100)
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
        assert_eq!(
            items.len(),
            system::available().len() + automation::available().len()
        );
        for item in items.iter() {
            assert_eq!(item.id.provider(), "system");
            assert_eq!(item.kind, ItemKind::SystemCommand);
            let key = item.id.key();
            assert!(
                SystemCommand::from_id(key).is_some() ^ Automation::from_id(key).is_some(),
                "{}",
                item.id
            );
            let takes_level = Automation::from_id(key).is_some_and(|a| a.info().takes_level);
            assert_eq!(
                item.arguments.len(),
                usize::from(takes_level),
                "{}",
                item.id
            );
        }
    }

    #[test]
    fn automation_ids_differ_from_command_ids() {
        for automation in Automation::ALL {
            assert!(
                SystemCommand::from_id(automation.id()).is_none(),
                "{automation}"
            );
        }
    }

    #[test]
    fn reads_volume_levels() {
        assert_eq!(parse_level("40"), Some(40));
        assert_eq!(parse_level(" 40 % "), Some(40));
        assert_eq!(parse_level("0"), Some(0));
        assert_eq!(parse_level("100%"), Some(100));
        for bad in ["", "%", "101", "-5", "4.5", "loud", "300"] {
            assert_eq!(parse_level(bad), None, "{bad}");
        }
    }

    #[test]
    fn set_volume_refuses_bad_levels_without_touching_the_system() {
        let outcome = run_automation(Automation::SetVolume, &["loud".into()]).expect("a toast");
        assert!(matches!(
            outcome.into_action(),
            Some(ActionOutcome::Toast {
                style: ToastStyle::Failure,
                ..
            })
        ));
    }
}
