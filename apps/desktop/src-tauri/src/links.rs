//! Deep links (SET-6): the `spellbar://` URL grammar, the links Spellbar hands out, and what a
//! link may do without asking.
//!
//! ```text
//! spellbar://                                   show the bar
//! spellbar://show | spellbar://hide | spellbar://toggle
//! spellbar://search?q=<text>                    show the bar searching for <text>
//! spellbar://commands/<provider>/<key>[?…]      run the root item <provider>:<key>
//! spellbar://settings[/<page>]                  open the settings window
//! spellbar://onboarding                         run the first-run setup again
//! spellbar://store[/<marketplace>[/<plugin>]]   open the store, at a marketplace or a plugin
//! spellbar://extensions/<publisher>/<plugin>/<command>[?…]  run a plugin command
//! spellbar://extensions/<plugin-id>/<command>[?…]          the same, by the plugin's ID
//! ```
//!
//! Path segments and parameter values are percent-encoded (`+` is a space in values). The
//! item key is everything after the provider, so keys that contain `/` work either encoded
//! (`%2F`, as copied links have them) or not. Parameters of a command link fill its
//! arguments: by name (`?query=hello`) or by position (`argument1` to `argument3`).
//!
//! Everything here is pure: parsing, building and planning take no app state, so they are
//! tested without a window. [`crate::route`] carries requests out.

use std::fmt;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use spellbar_core::{
    ActionStyle, ArgumentKind, ArgumentSpec, Confirmation, Item, ItemId, ItemKind, SectionKind,
    brand,
};

/// The URL scheme, without `:`. Comes from `brand.json` through `pnpm rename-brand`, like
/// every other spelling of the product's name; `tauri.conf.json` registers the same scheme,
/// and the schemes of earlier names in [`brand::LINK_ALIASES`], which links may still use.
pub const SCHEME: &str = "spellbar";

/// Whether `scheme` is [`SCHEME`] or an alias of an earlier name, case-insensitively.
fn is_scheme(scheme: &str) -> bool {
    std::iter::once(SCHEME)
        .chain(brand::LINK_ALIASES.iter().copied())
        .any(|known| scheme.eq_ignore_ascii_case(known))
}

/// `item` with the provider of built-in commands renamed: their provider is named after the
/// product, so links and IDs made under an earlier name name an earlier provider.
pub fn current_item(item: ItemId) -> ItemId {
    if brand::PREVIOUS
        .iter()
        .any(|previous| previous.slug == item.provider())
    {
        ItemId::new(brand::CURRENT.slug, item.key())
    } else {
        item
    }
}

/// Longest link accepted, in bytes. Real links are far shorter; this bounds the work a
/// hostile page can cause.
pub const MAX_LINK_LEN: usize = 16 * 1024;

/// Characters encoded in path segments and values of links Spellbar builds: all but RFC 3986
/// unreserved characters, so a link survives every app it is pasted into.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Parameter names that set an argument by position: `argument1` is the first.
const POSITIONAL_PREFIX: &str = "argument";

/// Provider of script commands, which run code and so ask before a link runs them.
const SCRIPTS_PROVIDER: &str = spellbar_builtins::scripts::PROVIDER;

/// Provider of plugin commands, which run a third party's code and so ask too.
pub const PLUGINS_PROVIDER: &str = spellbar_builtins::plugins::PROVIDER_ID;

/// Something a link or the command line asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    /// Show the bar where the user left it.
    Show,
    /// Hide the bar.
    Hide,
    /// Show the bar, or hide it when it is in front.
    Toggle,
    /// Show the bar at root search with `query` typed.
    Search {
        /// The search text; empty for the empty state.
        query: String,
    },
    /// Run a root item's primary action.
    Run {
        /// The item.
        item: ItemId,
        /// Values for its arguments.
        arguments: Vec<ArgumentValue>,
    },
    /// Open the settings window, at a page.
    Settings {
        /// One of the window's pages, such as `clipboard`; `None` for the one it showed last.
        page: Option<String>,
    },
    /// Open the onboarding window (SET-2) at its first step.
    Onboarding,
    /// A link that could not be understood. The app reports why, so a link that a browser
    /// handed over never fails without a word.
    Invalid {
        /// What is wrong, for the user.
        reason: String,
    },
    /// Run a plugin command: the root item `plugins:<publisher>.<plugin>/<command>`.
    Extension {
        /// The plugin's publisher: its ID up to the last dot, such as `acme`.
        publisher: String,
        /// The plugin: the last part of its ID.
        plugin: String,
        /// The command within the plugin.
        command: String,
        /// Values for its arguments.
        arguments: Vec<ArgumentValue>,
    },
    /// Open a plugin's settings (preferences, permissions, its commands) in Settings ›
    /// Extensions.
    PluginSettings {
        /// The plugin's ID, such as `acme.weather`.
        plugin: String,
    },
    /// Open the store (EXT-7) in Settings, at a marketplace's tab or a plugin's page.
    Store {
        /// The marketplace's name, such as `spellbar`.
        marketplace: Option<String>,
        /// The plugin's ID.
        plugin: Option<String>,
    },
}

/// A value for one argument of an item, by name or by position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArgumentValue {
    /// Which argument.
    pub key: ArgumentKey,
    /// The value.
    pub value: String,
}

impl ArgumentValue {
    /// The value of the argument at `index` (from 0).
    pub fn at(index: usize, value: impl Into<String>) -> Self {
        Self {
            key: ArgumentKey::Position(index),
            value: value.into(),
        }
    }

    /// The value of the argument called `name`.
    pub fn named(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: ArgumentKey::Name(name.into()),
            value: value.into(),
        }
    }
}

/// How an [`ArgumentValue`] names its argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArgumentKey {
    /// By the argument's name.
    Name(String),
    /// By position, from 0.
    Position(usize),
}

impl fmt::Display for ArgumentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => write!(f, "“{name}”"),
            Self::Position(index) => write!(f, "{}", index + 1),
        }
    }
}

/// Where a request came from, which decides what it may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// A `spellbar://` link, which any web page or app can open: commands that run code or
    /// destroy something ask first.
    Link,
    /// The `spellbar` command line, which only programs the user runs can use.
    CommandLine,
}

/// Why a link or request cannot be carried out. The message is for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// Not a `spellbar:` URL at all.
    #[error("Not a {SCHEME}:// link")]
    NotALink,
    /// Longer than [`MAX_LINK_LEN`].
    #[error("The link is too long")]
    TooLong,
    /// The first path part names nothing.
    #[error("Unknown link “{0}”")]
    UnknownRoute(String),
    /// A route got path parts it does not take.
    #[error("The link has too many parts")]
    ExtraPath,
    /// A command link without provider or key.
    #[error("The link names no command")]
    MissingItem,
    /// An extension link without a plugin ID, or without a command after publisher and
    /// plugin.
    #[error(
        "The link names no plugin: use extensions/<publisher>.<plugin>, with /<command> to run one"
    )]
    MissingExtension,
    /// A parameter the route does not take.
    #[error("Unknown link parameter “{0}”")]
    UnknownParameter(String),
    /// The same parameter or argument twice.
    #[error("The value of {0} is given twice")]
    Duplicate(String),
    /// A part that does not decode as UTF-8.
    #[error("The link is not valid UTF-8")]
    Encoding,
    /// An argument the item does not have.
    #[error("“{item}” has no argument {key}")]
    UnknownArgument {
        /// The item's title.
        item: String,
        /// The argument as given.
        key: String,
    },
    /// A dropdown value that is not one of the options.
    #[error("“{value}” is not a choice of “{argument}”")]
    InvalidChoice {
        /// The argument's name.
        argument: String,
        /// The value given.
        value: String,
    },
    /// A settings link to a page the window does not have.
    #[error("Settings have no page “{0}”")]
    UnknownSettingsPage(String),
    /// A store link with a name that cannot be a marketplace or a plugin ID.
    #[error("“{0}” is not a marketplace or plugin name")]
    InvalidStoreName(String),
}

/// Whether `text` looks like one of Spellbar's links, case-insensitively, so the command line
/// can tell links from item IDs.
pub fn is_link(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(scheme, _)| is_scheme(scheme))
}

/// Parses a `spellbar:` link.
pub fn parse(link: &str) -> Result<Request, LinkError> {
    if link.len() > MAX_LINK_LEN {
        return Err(LinkError::TooLong);
    }
    let rest = link
        .split_once(':')
        .filter(|(scheme, _)| is_scheme(scheme))
        .map(|(_, rest)| rest)
        .ok_or(LinkError::NotALink)?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?;
    let parameters = parameters(query)?;

    let Some((route, tail)) = segments.split_first() else {
        no_parameters(&parameters)?;
        return Ok(Request::Show);
    };
    let simple = |request: Request| {
        if !tail.is_empty() {
            return Err(LinkError::ExtraPath);
        }
        no_parameters(&parameters)?;
        Ok(request)
    };
    match route.to_ascii_lowercase().as_str() {
        "show" => simple(Request::Show),
        "hide" => simple(Request::Hide),
        "toggle" => simple(Request::Toggle),
        "search" => {
            if !tail.is_empty() {
                return Err(LinkError::ExtraPath);
            }
            let mut query = String::new();
            for (name, value) in parameters {
                if name == "q" || name == "query" {
                    query = value;
                } else {
                    return Err(LinkError::UnknownParameter(name));
                }
            }
            Ok(Request::Search { query })
        }
        "commands" => {
            let [provider, key @ ..] = tail else {
                return Err(LinkError::MissingItem);
            };
            let key = key.join("/");
            if provider.is_empty() || key.is_empty() {
                return Err(LinkError::MissingItem);
            }
            Ok(Request::Run {
                item: current_item(ItemId::new(provider, &key)),
                arguments: arguments(parameters),
            })
        }
        "settings" => {
            no_parameters(&parameters)?;
            match tail {
                [] => Ok(Request::Settings { page: None }),
                [page] => settings_page(page).map(|page| Request::Settings { page: Some(page) }),
                _ => Err(LinkError::ExtraPath),
            }
        }
        "onboarding" => {
            no_parameters(&parameters)?;
            if tail.is_empty() {
                Ok(Request::Onboarding)
            } else {
                Err(LinkError::ExtraPath)
            }
        }
        "extensions" => extension_request(tail, parameters),
        "store" => {
            no_parameters(&parameters)?;
            store_request(tail)
        }
        other => Err(LinkError::UnknownRoute(other.to_owned())),
    }
}

/// Parameters of a command link as argument values: by position (`argument1`) or by name.
fn arguments(parameters: Vec<(String, String)>) -> Vec<ArgumentValue> {
    parameters
        .into_iter()
        .map(|(name, value)| match positional(&name) {
            Some(index) => ArgumentValue::at(index, value),
            None => ArgumentValue::named(name, value),
        })
        .collect()
}

/// `extensions/<publisher>/<plugin>/<command>` or `extensions/<plugin-id>/<command>` runs a
/// command; `extensions/<plugin-id>` opens the plugin's settings.
fn extension_request(
    tail: &[String],
    parameters: Vec<(String, String)>,
) -> Result<Request, LinkError> {
    if let [id] = tail {
        no_parameters(&parameters)?;
        return match id.rsplit_once('.') {
            Some((publisher, plugin)) if !publisher.is_empty() && !plugin.is_empty() => {
                Ok(Request::PluginSettings { plugin: id.clone() })
            }
            _ => Err(LinkError::MissingExtension),
        };
    }
    let (publisher, plugin, command) = match tail {
        [publisher, plugin, command] => (publisher.clone(), plugin.clone(), command),
        // `<plugin-id>/<command>`: the publisher is the ID up to its last dot.
        [id, command] => match id.rsplit_once('.') {
            Some((publisher, plugin)) if !publisher.is_empty() && !plugin.is_empty() => {
                (publisher.to_owned(), plugin.to_owned(), command)
            }
            _ => return Err(LinkError::MissingExtension),
        },
        [_, _, _, ..] => return Err(LinkError::ExtraPath),
        _ => return Err(LinkError::MissingExtension),
    };
    if publisher.is_empty() || plugin.is_empty() || command.is_empty() {
        return Err(LinkError::MissingExtension);
    }
    Ok(Request::Extension {
        publisher,
        plugin,
        command: command.clone(),
        arguments: arguments(parameters),
    })
}

/// `store[/<marketplace>[/<plugin>]]`.
fn store_request(tail: &[String]) -> Result<Request, LinkError> {
    let name = |text: &String| {
        if text.len() <= 64
            && !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-.".contains(c))
        {
            Ok(text.clone())
        } else {
            Err(LinkError::InvalidStoreName(text.clone()))
        }
    };
    match tail {
        [] => Ok(Request::Store {
            marketplace: None,
            plugin: None,
        }),
        [marketplace] => Ok(Request::Store {
            marketplace: Some(name(marketplace)?),
            plugin: None,
        }),
        [marketplace, plugin] => Ok(Request::Store {
            marketplace: Some(name(marketplace)?),
            plugin: Some(name(plugin)?),
        }),
        _ => Err(LinkError::ExtraPath),
    }
}

/// A settings page by name, ignoring case.
pub fn settings_page(name: &str) -> Result<String, LinkError> {
    let page = name.to_ascii_lowercase();
    if crate::settings::PAGES.contains(&page.as_str()) {
        Ok(page)
    } else {
        Err(LinkError::UnknownSettingsPage(name.to_owned()))
    }
}

fn decode(text: &str) -> Result<String, LinkError> {
    percent_decode_str(text)
        .decode_utf8()
        .map(std::borrow::Cow::into_owned)
        .map_err(|_| LinkError::Encoding)
}

/// The query's `name=value` pairs, decoded, each name at most once.
fn parameters(query: &str) -> Result<Vec<(String, String)>, LinkError> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(&name.replace('+', " "))?;
        let value = decode(&value.replace('+', " "))?;
        if pairs.iter().any(|(seen, _)| *seen == name) {
            return Err(LinkError::Duplicate(format!("“{name}”")));
        }
        pairs.push((name, value));
    }
    Ok(pairs)
}

fn no_parameters(parameters: &[(String, String)]) -> Result<(), LinkError> {
    match parameters.first() {
        Some((name, _)) => Err(LinkError::UnknownParameter(name.clone())),
        None => Ok(()),
    }
}

/// `argument1` → 0, up to the most arguments a command may have.
fn positional(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix(POSITIONAL_PREFIX)?.parse().ok()?;
    (1..=ArgumentSpec::MAX_PER_COMMAND)
        .contains(&number)
        .then(|| number - 1)
}

/// The link that runs `item`, with values for some of its arguments by name. `None` for
/// IDs without a key, which no link can name.
pub fn link_to(item: &ItemId, arguments: &[(&str, &str)]) -> Option<String> {
    if item.provider().is_empty() || item.key().is_empty() {
        return None;
    }
    let mut link = format!(
        "{SCHEME}://commands/{}/{}",
        utf8_percent_encode(item.provider(), COMPONENT),
        utf8_percent_encode(item.key(), COMPONENT),
    );
    let mut separator = '?';
    for (name, value) in arguments {
        link.push(separator);
        link.extend(utf8_percent_encode(name, COMPONENT));
        link.push('=');
        link.extend(utf8_percent_encode(value, COMPONENT));
        separator = '&';
    }
    Some(link)
}

/// The link to `item` with the values the user typed into its arguments, leaving out empty
/// values and passwords.
pub fn link_with_values(item: &Item, values: &[String]) -> Option<String> {
    let named: Vec<(&str, &str)> = item
        .arguments
        .iter()
        .zip(values)
        .filter(|(spec, value)| spec.kind != ArgumentKind::Password && !value.is_empty())
        .map(|(spec, value)| (spec.name.as_str(), value.as_str()))
        .collect();
    link_to(&item.id, &named)
}

/// Whether root search offers "Copy Deep Link" for an item. Answers change with every query,
/// and files come and go with the index, so links to them would break.
pub fn offers_link(item: &Item, section: SectionKind) -> bool {
    !matches!(
        item.kind,
        ItemKind::Answer | ItemKind::File | ItemKind::Folder
    ) && section != SectionKind::Answer
        && !item.actions.is_empty()
        && !item.id.key().is_empty()
}

/// Whether a link must ask before running `item`: it runs code (script and plugin commands), changes the
/// system (system commands), types into another app (snippets), opens a file (which may be a
/// program), or its primary action is destructive. A command's own confirmations come on top.
pub fn asks_before_running(item: &Item) -> bool {
    matches!(
        item.kind,
        ItemKind::SystemCommand | ItemKind::File | ItemKind::Snippet
    ) || item.id.provider() == SCRIPTS_PROVIDER
        || item.id.provider() == PLUGINS_PROVIDER
        || item
            .primary_action()
            .is_some_and(|action| action.style == ActionStyle::Destructive)
}

/// The question a link's request to run `item` asks first.
pub fn confirmation(item: &Item) -> Confirmation {
    let consequence = if item.id.provider() == SCRIPTS_PROVIDER {
        "Script commands run code on your computer."
    } else if item.id.provider() == PLUGINS_PROVIDER {
        "Plugin commands run the plugin's code with what you allowed it to do."
    } else if item.kind == ItemKind::Snippet {
        "The snippet is typed into the app in front."
    } else {
        "This command changes things on your computer."
    };
    Confirmation {
        title: format!("Run “{}” from a link?", item.title),
        message: Some(format!(
            "A link asked to run this. {consequence} Only continue if you trust where the link \
             came from."
        )),
        confirm_title: "Run".into(),
        destructive: false,
    }
}

/// What to do with a request to run an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Run the primary action now with these values, one per argument.
    Run {
        /// The values.
        arguments: Vec<String>,
    },
    /// Show the item alone in the bar with its argument fields filled, and let the user run
    /// it.
    Present {
        /// The field values, one per argument.
        arguments: Vec<String>,
        /// The first required argument without a value, to focus.
        missing: Option<usize>,
        /// Ask [`confirmation`] before running; only when nothing is missing, since the user
        /// then has to act in the bar anyway.
        confirm: bool,
    },
}

/// Decides how to run `item` for a request with `values`. `remembered` are the values its
/// arguments last ran with, which only prefill fields the request left empty when the bar
/// opens: a command never runs with values the request did not state, and never with a
/// required argument blank.
pub fn plan(
    item: &Item,
    values: &[ArgumentValue],
    origin: Origin,
    remembered: &[String],
) -> Result<Plan, LinkError> {
    let mut given: Vec<Option<String>> = vec![None; item.arguments.len()];
    for value in values {
        let index = match &value.key {
            ArgumentKey::Name(name) => item.arguments.iter().position(|spec| spec.name == *name),
            ArgumentKey::Position(index) => (*index < item.arguments.len()).then_some(*index),
        }
        .ok_or_else(|| LinkError::UnknownArgument {
            item: item.title.clone(),
            key: value.key.to_string(),
        })?;
        let spec = &item.arguments[index];
        if given[index].is_some() {
            return Err(LinkError::Duplicate(format!("“{}”", spec.name)));
        }
        if let ArgumentKind::Dropdown { options } = &spec.kind
            && !value.value.is_empty()
            && !options.iter().any(|option| option.value == value.value)
        {
            return Err(LinkError::InvalidChoice {
                argument: spec.name.clone(),
                value: value.value.clone(),
            });
        }
        given[index] = Some(value.value.clone());
    }

    let missing = item
        .arguments
        .iter()
        .zip(&given)
        .position(|(spec, value)| spec.required && value.as_deref().is_none_or(str::is_empty));
    if missing.is_some() {
        let arguments = given
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                value
                    .filter(|value| !value.is_empty())
                    .or_else(|| remembered.get(index).cloned())
                    .unwrap_or_default()
            })
            .collect();
        return Ok(Plan::Present {
            arguments,
            missing,
            confirm: false,
        });
    }
    let arguments: Vec<String> = given.into_iter().map(Option::unwrap_or_default).collect();
    if origin == Origin::Link && asks_before_running(item) {
        return Ok(Plan::Present {
            arguments,
            missing: None,
            confirm: true,
        });
    }
    Ok(Plan::Run { arguments })
}

#[cfg(test)]
mod tests {
    use spellbar_core::{ActionSpec, DropdownOption};

    use super::*;

    fn run(item: &str, arguments: Vec<ArgumentValue>) -> Request {
        Request::Run {
            item: ItemId::from(item),
            arguments,
        }
    }

    fn command(id: &str, title: &str) -> Item {
        Item::new(id, title)
            .with_kind(ItemKind::Command)
            .with_action(ActionSpec::new("run", "Run Command"))
    }

    fn search_command() -> Item {
        command("web:search", "Search the Web")
            .with_argument(ArgumentSpec::text("query", "Search"))
            .with_argument(ArgumentSpec {
                name: "engine".into(),
                placeholder: "Engine".into(),
                kind: ArgumentKind::Dropdown {
                    options: vec![
                        DropdownOption::new("ddg", "DuckDuckGo"),
                        DropdownOption::new("wiki", "Wikipedia"),
                    ],
                },
                required: false,
            })
    }

    #[test]
    fn simple_routes() {
        assert_eq!(parse("spellbar://"), Ok(Request::Show));
        assert_eq!(parse("spellbar:"), Ok(Request::Show));
        assert_eq!(parse("spellbar://show"), Ok(Request::Show));
        assert_eq!(parse("spellbar://hide/"), Ok(Request::Hide));
        assert_eq!(parse("SPELLBAR://Toggle"), Ok(Request::Toggle));
        assert_eq!(parse("spellbar:toggle"), Ok(Request::Toggle));
        assert_eq!(parse("spellbar://toggle#ignored"), Ok(Request::Toggle));
        assert_eq!(parse("spellbar://toggle/now"), Err(LinkError::ExtraPath));
        assert_eq!(
            parse("spellbar://show?x=1"),
            Err(LinkError::UnknownParameter("x".into()))
        );
    }

    #[test]
    fn links_of_earlier_names_still_work() {
        for alias in brand::LINK_ALIASES {
            assert!(is_link(&format!("{alias}://toggle")));
            assert_eq!(parse(&format!("{alias}://toggle")), Ok(Request::Toggle));
            assert_eq!(
                parse(&format!("{}://search?q=x", alias.to_uppercase())),
                Ok(Request::Search { query: "x".into() })
            );
        }
        for previous in brand::PREVIOUS {
            assert_eq!(
                parse(&format!("{SCHEME}://commands/{}/emoji", previous.slug)),
                Ok(run(&format!("{}:emoji", brand::CURRENT.slug), vec![]))
            );
        }
        assert!(!is_link("other://toggle"));
    }

    #[test]
    fn settings_links() {
        assert_eq!(
            parse("spellbar://settings"),
            Ok(Request::Settings { page: None })
        );
        assert_eq!(
            parse("spellbar://settings/Clipboard/"),
            Ok(Request::Settings {
                page: Some("clipboard".into())
            })
        );
        assert_eq!(
            parse("spellbar://settings/window-management"),
            Ok(Request::Settings {
                page: Some("window-management".into())
            })
        );
        assert_eq!(
            parse("spellbar://settings/colors"),
            Err(LinkError::UnknownSettingsPage("colors".into()))
        );
        assert_eq!(
            parse("spellbar://settings/general/more"),
            Err(LinkError::ExtraPath)
        );
        assert_eq!(
            parse("spellbar://settings?page=general"),
            Err(LinkError::UnknownParameter("page".into()))
        );
    }

    #[test]
    fn onboarding_links() {
        assert_eq!(parse("spellbar://onboarding"), Ok(Request::Onboarding));
        assert_eq!(parse("spellbar://Onboarding/"), Ok(Request::Onboarding));
        assert_eq!(
            parse("spellbar://onboarding/hotkey"),
            Err(LinkError::ExtraPath)
        );
        assert_eq!(
            parse("spellbar://onboarding?step=2"),
            Err(LinkError::UnknownParameter("step".into()))
        );
    }

    #[test]
    fn search_links() {
        assert_eq!(
            parse("spellbar://search?q=calc"),
            Ok(Request::Search {
                query: "calc".into()
            })
        );
        assert_eq!(
            parse("spellbar://search?query=1+%2B+2%20%E2%82%AC"),
            Ok(Request::Search {
                query: "1 + 2 €".into()
            })
        );
        assert_eq!(
            parse("spellbar://search"),
            Ok(Request::Search {
                query: String::new()
            })
        );
        assert_eq!(
            parse("spellbar://search?q=a&q=b"),
            Err(LinkError::Duplicate("“q”".into()))
        );
        assert_eq!(
            parse("spellbar://search?lang=en"),
            Err(LinkError::UnknownParameter("lang".into()))
        );
    }

    #[test]
    fn command_links() {
        assert_eq!(
            parse("spellbar://commands/apps/org.gnome.Terminal.desktop"),
            Ok(run("apps:org.gnome.Terminal.desktop", vec![]))
        );
        // Keys with slashes, encoded or not.
        assert_eq!(
            parse("spellbar://commands/scripts/%2Fhome%2Fme%2Fhi.sh"),
            Ok(run("scripts:/home/me/hi.sh", vec![]))
        );
        assert_eq!(
            parse("spellbar://commands/scripts/home/me/hi.sh"),
            Ok(run("scripts:home/me/hi.sh", vec![]))
        );
        assert_eq!(
            parse("spellbar://commands/web/search?query=rust+lang&argument2=wiki"),
            Ok(run(
                "web:search",
                vec![
                    ArgumentValue::named("query", "rust lang"),
                    ArgumentValue::at(1, "wiki"),
                ]
            ))
        );
        // Only argument1 to argument3 are positions; anything else is a name.
        assert_eq!(
            parse("spellbar://commands/a/b?argument4=x&argument0=y"),
            Ok(run(
                "a:b",
                vec![
                    ArgumentValue::named("argument4", "x"),
                    ArgumentValue::named("argument0", "y"),
                ]
            ))
        );
        assert_eq!(parse("spellbar://commands"), Err(LinkError::MissingItem));
        assert_eq!(
            parse("spellbar://commands/apps"),
            Err(LinkError::MissingItem)
        );
        assert_eq!(parse("spellbar://commands/a/%FF"), Err(LinkError::Encoding));
    }

    #[test]
    fn extension_links_run_plugin_commands() {
        assert_eq!(
            parse("spellbar://extensions/acme/github/my-issues?query=bug"),
            Ok(Request::Extension {
                publisher: "acme".into(),
                plugin: "github".into(),
                command: "my-issues".into(),
                arguments: vec![ArgumentValue::named("query", "bug")],
            })
        );
        assert_eq!(
            parse("spellbar://extensions/com.acme.github/my-issues"),
            Ok(Request::Extension {
                publisher: "com.acme".into(),
                plugin: "github".into(),
                command: "my-issues".into(),
                arguments: vec![],
            })
        );
        // Two parts read as plugin ID and command, as above.
        assert_eq!(
            parse("spellbar://extensions/acme/github"),
            Err(LinkError::MissingExtension)
        );
        // The plugin alone opens its settings.
        assert_eq!(
            parse("spellbar://extensions/acme.github"),
            Ok(Request::PluginSettings {
                plugin: "acme.github".into()
            })
        );
        assert_eq!(
            parse("spellbar://extensions/github"),
            Err(LinkError::MissingExtension)
        );
        assert_eq!(
            parse("spellbar://extensions/acme.github?x=1"),
            Err(LinkError::UnknownParameter("x".into()))
        );
        assert_eq!(
            parse("spellbar://extensions/a/b/c/d"),
            Err(LinkError::ExtraPath)
        );
    }

    #[test]
    fn store_links_open_the_store() {
        assert_eq!(
            parse("spellbar://store"),
            Ok(Request::Store {
                marketplace: None,
                plugin: None,
            })
        );
        assert_eq!(
            parse("spellbar://store/spellbar/acme.github"),
            Ok(Request::Store {
                marketplace: Some("spellbar".into()),
                plugin: Some("acme.github".into()),
            })
        );
        assert_eq!(
            parse("spellbar://store/Team%20Tools"),
            Err(LinkError::InvalidStoreName("Team Tools".into()))
        );
        assert_eq!(parse("spellbar://store/a/b/c"), Err(LinkError::ExtraPath));
    }

    #[test]
    fn rejects_other_links() {
        assert_eq!(parse("https://example.com"), Err(LinkError::NotALink));
        assert_eq!(parse("spellbarx://show"), Err(LinkError::NotALink));
        assert_eq!(parse("toggle"), Err(LinkError::NotALink));
        assert_eq!(
            parse("spellbar://preferences"),
            Err(LinkError::UnknownRoute("preferences".into()))
        );
        let long = format!("spellbar://search?q={}", "a".repeat(MAX_LINK_LEN));
        assert_eq!(parse(&long), Err(LinkError::TooLong));
        assert!(is_link("Spellbar://x"));
        assert!(!is_link("apps:org.gnome.Terminal.desktop"));
    }

    #[test]
    fn built_links_round_trip() {
        for id in [
            "apps:org.gnome.Terminal.desktop",
            "scripts:/home/me/My Scripts/hello world.sh",
            r"scripts:C:\Users\me\hi.ps1",
            "quicklinks:Ünïcode & more?#",
        ] {
            let item = ItemId::from(id);
            let link = link_to(&item, &[("query", "a&b=c d")]).expect("link");
            assert!(link.is_ascii(), "{link}");
            assert_eq!(
                parse(&link),
                Ok(run(id, vec![ArgumentValue::named("query", "a&b=c d")]))
            );
        }
        assert_eq!(
            link_to(&ItemId::from("web:search"), &[]).as_deref(),
            Some("spellbar://commands/web/search")
        );
        assert_eq!(link_to(&ItemId::from("bare"), &[]), None);
    }

    #[test]
    fn links_with_typed_values_leave_out_passwords_and_blanks() {
        let item = command("x:login", "Log In")
            .with_argument(ArgumentSpec::text("user", "User"))
            .with_argument(ArgumentSpec {
                kind: ArgumentKind::Password,
                ..ArgumentSpec::text("password", "Password")
            })
            .with_argument(ArgumentSpec::text("note", "Note").optional());
        let values = ["me".to_owned(), "secret".to_owned(), String::new()];
        assert_eq!(
            link_with_values(&item, &values).as_deref(),
            Some("spellbar://commands/x/login?user=me")
        );
    }

    #[test]
    fn which_items_offer_links() {
        let app = Item::new("apps:term", "Terminal")
            .with_kind(ItemKind::Application)
            .with_action(ActionSpec::new("open", "Open"));
        assert!(offers_link(&app, SectionKind::Applications));
        assert!(!offers_link(
            &app.clone().with_kind(ItemKind::File),
            SectionKind::Files
        ));
        assert!(!offers_link(
            &command("calculator:1+1", "2"),
            SectionKind::Answer
        ));
        assert!(!offers_link(
            &Item::new("x:y", "Nothing"),
            SectionKind::Commands
        ));
    }

    #[test]
    fn links_ask_before_running_code() {
        let script = command("scripts:/s.sh", "Deploy");
        let system = command("system:restart", "Restart").with_kind(ItemKind::SystemCommand);
        let destructive = Item::new("clipboard:clear", "Clear")
            .with_action(ActionSpec::new("clear", "Clear").destructive());
        let app = Item::new("apps:term", "Terminal")
            .with_kind(ItemKind::Application)
            .with_action(ActionSpec::new("open", "Open"));
        for item in [&script, &system, &destructive] {
            assert!(asks_before_running(item), "{}", item.title);
            assert_eq!(
                plan(item, &[], Origin::Link, &[]),
                Ok(Plan::Present {
                    arguments: vec![],
                    missing: None,
                    confirm: true
                })
            );
            // The command line runs them; their own confirmations still apply.
            assert_eq!(
                plan(item, &[], Origin::CommandLine, &[]),
                Ok(Plan::Run { arguments: vec![] })
            );
        }
        assert!(!asks_before_running(&app));
        assert_eq!(
            plan(&app, &[], Origin::Link, &[]),
            Ok(Plan::Run { arguments: vec![] })
        );
        let question = confirmation(&script);
        assert_eq!(question.title, "Run “Deploy” from a link?");
        assert!(question.message.is_some_and(|m| m.contains("run code")));
    }

    #[test]
    fn plans_fill_arguments_by_name_and_position() {
        let item = search_command();
        assert_eq!(
            plan(
                &item,
                &[
                    ArgumentValue::named("query", "rust"),
                    ArgumentValue::at(1, "wiki")
                ],
                Origin::Link,
                &[],
            ),
            Ok(Plan::Run {
                arguments: vec!["rust".into(), "wiki".into()]
            })
        );
        // Optional arguments left out run empty, never with remembered values.
        assert_eq!(
            plan(
                &item,
                &[ArgumentValue::at(0, "rust")],
                Origin::Link,
                &["old".into(), "ddg".into()],
            ),
            Ok(Plan::Run {
                arguments: vec!["rust".into(), String::new()]
            })
        );
    }

    #[test]
    fn missing_required_values_open_the_bar() {
        let item = search_command();
        assert_eq!(
            plan(
                &item,
                &[ArgumentValue::named("engine", "wiki")],
                Origin::CommandLine,
                &["last time".into(), "ddg".into()],
            ),
            Ok(Plan::Present {
                arguments: vec!["last time".into(), "wiki".into()],
                missing: Some(0),
                confirm: false,
            })
        );
        // An empty value counts as missing.
        assert_eq!(
            plan(&item, &[ArgumentValue::at(0, "")], Origin::Link, &[]),
            Ok(Plan::Present {
                arguments: vec![String::new(), String::new()],
                missing: Some(0),
                confirm: false,
            })
        );
    }

    #[test]
    fn plans_reject_bad_values() {
        let item = search_command();
        assert_eq!(
            plan(
                &item,
                &[ArgumentValue::named("lang", "en")],
                Origin::Link,
                &[]
            ),
            Err(LinkError::UnknownArgument {
                item: "Search the Web".into(),
                key: "“lang”".into()
            })
        );
        assert_eq!(
            plan(&item, &[ArgumentValue::at(2, "x")], Origin::Link, &[]),
            Err(LinkError::UnknownArgument {
                item: "Search the Web".into(),
                key: "3".into()
            })
        );
        assert_eq!(
            plan(
                &item,
                &[
                    ArgumentValue::named("query", "a"),
                    ArgumentValue::at(0, "b")
                ],
                Origin::Link,
                &[],
            ),
            Err(LinkError::Duplicate("“query”".into()))
        );
        assert_eq!(
            plan(
                &item,
                &[
                    ArgumentValue::at(0, "a"),
                    ArgumentValue::named("engine", "bing")
                ],
                Origin::Link,
                &[],
            ),
            Err(LinkError::InvalidChoice {
                argument: "engine".into(),
                value: "bing".into()
            })
        );
        assert_eq!(
            LinkError::UnknownArgument {
                item: "Search the Web".into(),
                key: "“lang”".into()
            }
            .to_string(),
            "“Search the Web” has no argument “lang”"
        );
    }
}
