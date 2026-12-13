//! The `spellbar` command line (SET-7).
//!
//! ```text
//! spellbar                          start Spellbar, or show the bar of the running one
//! spellbar <spellbar://link>        open a deep link (how the OS hands links over)
//! spellbar toggle | show | hide     the bar (`--toggle` still works)
//! spellbar run <item> [ARG…]        run a root item by ID or link, with argument values
//! spellbar search [QUERY…]          show the bar searching for QUERY
//! spellbar choose [-p PROMPT] [-m]  pick a line from standard input (dmenu-compatible)
//! ```
//!
//! Parsing is pure and separate from carrying out, so it is tested without the app.

use std::ffi::OsString;

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser, Subcommand};
use spellbar_core::ItemId;

use crate::links::{self, ArgumentValue, Origin, Request};

/// What one run of the binary is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    /// Start the app, or show the bar of the running one.
    Launch,
    /// Ask the running app to do something.
    Request {
        /// What to do.
        request: Request,
        /// Whether it came from a link or the command line.
        origin: Origin,
    },
    /// Let the user pick among the lines of standard input and print the choice.
    Choose(spellbar_builtins::choose::ChooseOptions),
}

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    /// What to do.
    pub invocation: Invocation,
    /// Do it in this process (becoming the app unless one runs already) instead of asking the
    /// running app over its control socket. Set on the copy the command line starts when no
    /// app answers; not for people.
    pub in_process: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "spellbar",
    bin_name = "spellbar",
    version,
    about = "A fast, local-first keyboard launcher.",
    long_about = "A fast, local-first keyboard launcher.\n\nWithout a command, starts Spellbar or \
                  shows the bar of the running one. Commands talk to the running app and start \
                  it when it is not running."
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// A spellbar:// link to open, as browsers and other apps pass it.
    #[arg(value_name = "LINK")]
    link: Option<String>,

    /// Same as `spellbar toggle`.
    #[arg(long, hide = true)]
    toggle: bool,

    #[arg(long, hide = true)]
    in_process: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show the bar, or hide it when it is in front. Bind it to a key where the global hotkey
    /// is not available (Wayland).
    Toggle,
    /// Show the bar.
    Show,
    /// Hide the bar.
    Hide,
    /// Run a root search item: an app, command, quicklink, snippet or script command.
    ///
    /// The item is its ID (provider:key) or a spellbar:// link, as "Copy Deep Link" in the
    /// action panel gives it. Values fill the item's arguments in order. When a required
    /// argument has no value, the bar opens with the item for you to fill it in.
    #[command(arg_required_else_help = true)]
    Run {
        /// Item ID or spellbar:// link.
        #[arg(value_name = "ITEM")]
        target: String,
        /// Values for the item's arguments, in order.
        #[arg(
            value_name = "ARGUMENT",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        arguments: Vec<String>,
    },
    /// Show the bar searching for a query.
    Search {
        /// The search text; several words are joined with spaces.
        #[arg(
            value_name = "QUERY",
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        query: Vec<String>,
    },
    /// Open the settings window, at a page.
    Settings {
        /// general, appearance, commands, fallbacks, clipboard, files, browsers, developer,
        /// contacts-calendar, window-management, notes, focus, snippets, quicklinks, scripts,
        /// workflows, ai, extensions, store, privacy, sync, advanced or about.
        #[arg(value_name = "PAGE")]
        page: Option<String>,
    },
    /// Run the first-run setup again: hotkey, permissions, file search, clipboard history and
    /// the on-device AI model.
    Onboarding,
    /// Show the lines of standard input in the bar and print the one chosen.
    ///
    /// Exits with 0 and the chosen line (one line per choice with --multi), 1 when the user
    /// cancelled or there was nothing to choose from, 2 on errors.
    #[command(visible_alias = "dmenu")]
    Choose {
        /// Title and search placeholder of the list.
        #[arg(short, long, value_name = "TEXT")]
        prompt: Option<String>,
        /// Let the user select several lines, then finish with Ctrl+Enter (⌘↵ on macOS).
        #[arg(short, long)]
        multi: bool,
    },
}

/// Parses the arguments the binary was started with, the program name first. Help, version
/// and mistakes come back as a [`clap::Error`]; `error.exit()` prints them with the right exit
/// code.
pub fn parse<I, T>(args: I) -> Result<CommandLine, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let args = Args::try_parse_from(args)?;
    let invocation = match (args.command, args.link, args.toggle) {
        (Some(_), Some(_), _) | (Some(_), _, true) | (None, Some(_), true) => {
            return Err(Args::command().error(
                ErrorKind::ArgumentConflict,
                "give either a command, a link or --toggle",
            ));
        }
        (None, None, true) => request(Request::Toggle, Origin::CommandLine),
        (None, None, false) => Invocation::Launch,
        (None, Some(link), false) if links::is_link(&link) => {
            // The app reports a broken link: whoever opened it may have no terminal.
            let parsed = links::parse(&link).unwrap_or_else(|error| Request::Invalid {
                reason: error.to_string(),
            });
            request(parsed, Origin::Link)
        }
        (None, Some(other), false) => {
            return Err(Args::command().error(
                ErrorKind::InvalidSubcommand,
                format!("unrecognized command “{other}”; see --help"),
            ));
        }
        (Some(command), None, false) => match command {
            Command::Toggle => request(Request::Toggle, Origin::CommandLine),
            Command::Show => request(Request::Show, Origin::CommandLine),
            Command::Hide => request(Request::Hide, Origin::CommandLine),
            Command::Search { query } => request(
                Request::Search {
                    query: query.join(" "),
                },
                Origin::CommandLine,
            ),
            Command::Run { target, arguments } => {
                request(run_request(&target, arguments)?, Origin::CommandLine)
            }
            Command::Settings { page } => {
                let page = page
                    .map(|page| {
                        links::settings_page(&page).map_err(|error| {
                            Args::command()
                                .error(ErrorKind::InvalidValue, format!("{error}; see --help"))
                        })
                    })
                    .transpose()?;
                request(Request::Settings { page }, Origin::CommandLine)
            }
            Command::Onboarding => request(Request::Onboarding, Origin::CommandLine),
            Command::Choose { prompt, multi } => {
                Invocation::Choose(spellbar_builtins::choose::ChooseOptions { prompt, multi })
            }
        },
    };
    Ok(CommandLine {
        invocation,
        in_process: args.in_process,
    })
}

fn request(request: Request, origin: Origin) -> Invocation {
    Invocation::Request { request, origin }
}

/// `spellbar run`: an item ID or a link, with values appended to the link's.
fn run_request(target: &str, values: Vec<String>) -> Result<Request, clap::Error> {
    if links::is_link(target) {
        let request = links::parse(target).map_err(|error| invalid(target, &error))?;
        return match request {
            Request::Run {
                item,
                mut arguments,
            } => {
                let taken = arguments
                    .iter()
                    .filter_map(|value| match value.key {
                        links::ArgumentKey::Position(index) => Some(index + 1),
                        links::ArgumentKey::Name(_) => None,
                    })
                    .max()
                    .unwrap_or(0);
                arguments.extend(
                    values
                        .into_iter()
                        .enumerate()
                        .map(|(index, value)| ArgumentValue::at(taken + index, value)),
                );
                Ok(Request::Run { item, arguments })
            }
            other if values.is_empty() => Ok(other),
            _ => Err(Args::command().error(
                ErrorKind::TooManyValues,
                "only links to commands take argument values",
            )),
        };
    }
    let item = ItemId::from(target);
    if item.provider().is_empty() || item.key().is_empty() || !target.contains(':') {
        return Err(Args::command().error(
            ErrorKind::InvalidValue,
            format!(
                "“{target}” is not an item ID (provider:key, such as \
                 apps:org.gnome.Terminal.desktop) or a {}:// link",
                links::SCHEME
            ),
        ));
    }
    Ok(Request::Run {
        item: links::current_item(item),
        arguments: values
            .into_iter()
            .enumerate()
            .map(|(index, value)| ArgumentValue::at(index, value))
            .collect(),
    })
}

fn invalid(link: &str, error: &links::LinkError) -> clap::Error {
    Args::command().error(ErrorKind::InvalidValue, format!("{link}: {error}"))
}

#[cfg(test)]
mod tests {
    use spellbar_builtins::choose::ChooseOptions;

    use super::*;

    fn invocation(args: &[&str]) -> Invocation {
        let mut command_line = vec!["spellbar"];
        command_line.extend_from_slice(args);
        parse(command_line).expect("parses").invocation
    }

    fn error(args: &[&str]) -> ErrorKind {
        let mut command_line = vec!["spellbar"];
        command_line.extend_from_slice(args);
        parse(command_line).expect_err("fails").kind()
    }

    fn cli(request: Request) -> Invocation {
        Invocation::Request {
            request,
            origin: Origin::CommandLine,
        }
    }

    #[test]
    fn without_arguments_launches() {
        assert_eq!(invocation(&[]), Invocation::Launch);
    }

    #[test]
    fn bar_commands() {
        assert_eq!(invocation(&["toggle"]), cli(Request::Toggle));
        assert_eq!(invocation(&["--toggle"]), cli(Request::Toggle));
        assert_eq!(invocation(&["show"]), cli(Request::Show));
        assert_eq!(invocation(&["hide"]), cli(Request::Hide));
    }

    #[test]
    fn settings_open_at_a_page() {
        assert_eq!(
            invocation(&["settings"]),
            cli(Request::Settings { page: None })
        );
        assert_eq!(
            invocation(&["settings", "Clipboard"]),
            cli(Request::Settings {
                page: Some("clipboard".into())
            })
        );
        assert_eq!(error(&["settings", "colors"]), ErrorKind::InvalidValue);
        assert_eq!(
            error(&["settings", "general", "more"]),
            ErrorKind::UnknownArgument
        );
    }

    #[test]
    fn onboarding_runs_again() {
        assert_eq!(invocation(&["onboarding"]), cli(Request::Onboarding));
        assert_eq!(error(&["onboarding", "now"]), ErrorKind::UnknownArgument);
    }

    #[test]
    fn links_come_from_outside() {
        assert_eq!(
            invocation(&["spellbar://search?q=calc"]),
            Invocation::Request {
                request: Request::Search {
                    query: "calc".into()
                },
                origin: Origin::Link,
            }
        );
        // Only one link, and nothing after it: a browser passes exactly one argument.
        assert_eq!(
            error(&["spellbar://show", "toggle"]),
            ErrorKind::ArgumentConflict
        );
        assert_eq!(error(&["--toggle", "show"]), ErrorKind::ArgumentConflict);
        assert_eq!(
            invocation(&["spellbar://nowhere"]),
            Invocation::Request {
                request: Request::Invalid {
                    reason: "Unknown link “nowhere”".into()
                },
                origin: Origin::Link,
            }
        );
        assert_eq!(error(&["tggle"]), ErrorKind::InvalidSubcommand);
    }

    #[test]
    fn search_joins_words() {
        assert_eq!(
            invocation(&["search", "1", "+", "-2"]),
            cli(Request::Search {
                query: "1 + -2".into()
            })
        );
        assert_eq!(
            invocation(&["search"]),
            cli(Request::Search {
                query: String::new()
            })
        );
    }

    #[test]
    fn run_by_id_with_values() {
        assert_eq!(
            invocation(&["run", "web:search", "rust lang", "--wiki"]),
            cli(Request::Run {
                item: ItemId::from("web:search"),
                arguments: vec![
                    ArgumentValue::at(0, "rust lang"),
                    ArgumentValue::at(1, "--wiki")
                ],
            })
        );
        assert_eq!(
            invocation(&["run", "scripts:/home/me/hi.sh"]),
            cli(Request::Run {
                item: ItemId::from("scripts:/home/me/hi.sh"),
                arguments: vec![],
            })
        );
        assert_eq!(error(&["run", "terminal"]), ErrorKind::InvalidValue);
        assert_eq!(error(&["run", ":key"]), ErrorKind::InvalidValue);
        assert_eq!(
            error(&["run"]),
            ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        );
    }

    #[test]
    fn run_by_link_is_trusted_and_appends_values() {
        assert_eq!(
            invocation(&[
                "run",
                "spellbar://commands/web/search?argument1=rust",
                "wiki"
            ]),
            cli(Request::Run {
                item: ItemId::from("web:search"),
                arguments: vec![ArgumentValue::at(0, "rust"), ArgumentValue::at(1, "wiki")],
            })
        );
        assert_eq!(
            invocation(&["run", "spellbar://toggle"]),
            cli(Request::Toggle)
        );
        assert_eq!(
            error(&["run", "spellbar://toggle", "x"]),
            ErrorKind::TooManyValues
        );
    }

    #[test]
    fn choose_options() {
        assert_eq!(
            invocation(&["choose"]),
            Invocation::Choose(ChooseOptions::default())
        );
        assert_eq!(
            invocation(&["dmenu", "-p", "Branch", "--multi"]),
            Invocation::Choose(ChooseOptions {
                prompt: Some("Branch".into()),
                multi: true,
            })
        );
    }

    #[test]
    fn in_process_is_a_hidden_flag_before_the_command() {
        let parsed = parse(["spellbar", "--in-process", "toggle"]).expect("parses");
        assert!(parsed.in_process);
        assert_eq!(parsed.invocation, cli(Request::Toggle));
        let parsed = parse(["spellbar", "search", "--in-process"]).expect("parses");
        // After the command, everything is part of its arguments.
        assert!(!parsed.in_process);
        assert_eq!(
            parsed.invocation,
            cli(Request::Search {
                query: "--in-process".into()
            })
        );
        assert!(!parse(["spellbar"]).expect("parses").in_process);
    }

    #[test]
    fn help_and_version() {
        assert_eq!(error(&["--help"]), ErrorKind::DisplayHelp);
        assert_eq!(error(&["--version"]), ErrorKind::DisplayVersion);
        assert_eq!(error(&["choose", "--bogus"]), ErrorKind::UnknownArgument);
    }
}
