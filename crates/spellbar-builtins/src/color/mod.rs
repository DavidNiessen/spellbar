//! The color picker (COLOR-1): pick a color from anywhere on the screen, keep the picked
//! colors, convert between HEX, RGB, HSL, OKLCH, `SwiftUI` and CSS, and check contrast.
//!
//! “Pick Color” hides the bar and lets the user pick a pixel through the [`ColorHost`] (the
//! system's loupe where there is one, the app's own magnifier over a screen capture
//! elsewhere), copies it as HEX and adds it to the history. “Color History” shows the picked
//! colors as swatches to copy in any format; “Convert Color” and colors typed in root search
//! (`#ff8800`, `rgb(…)`, `hsl(…)`, `oklch(…)`, or `color teal` for a name) list every format
//! with the contrast against white and black (BAR-4).
//!
//! Colors are read and written by [`model`]; the clipboard history recognises colors with
//! the same parser.

pub mod history;
pub mod model;
#[cfg(test)]
mod tests;
mod view;

use std::sync::Arc;
use std::time::Duration;

use spellbar_config::UserFile;
use spellbar_core::protocol::{Accessory, ActionSpec as Action, ArgumentSpec, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind, ToastStyle,
};

pub use history::{Entry, History};
pub use model::{Color, Format};
pub use view::{ColorHistoryView, ColorView};

/// Provider ID of the color commands and answers.
pub const PROVIDER: &str = "colors";
/// ID of the inline answer item.
const ANSWER_ID: &str = "colors:answer";
/// How long to wait after hiding the bar before picking, so it is gone from the screen.
const HIDE_DELAY: Duration = Duration::from_millis(200);

/// What the color commands need from the app.
pub trait ColorHost: Send + Sync {
    /// Hides the bar.
    fn hide_bar(&self);
    /// Lets the user pick a color on the screen and waits: `Some` color, `None` when they
    /// cancelled. Call with the bar hidden, off the main thread.
    ///
    /// # Errors
    ///
    /// A message for the user when picking is not possible.
    fn pick(&self) -> Result<Option<Color>, String>;
    /// Puts `text` on the clipboard.
    ///
    /// # Errors
    ///
    /// A message for the user.
    fn copy(&self, text: &str) -> Result<(), String>;
    /// Shows a confirmation in the HUD.
    fn show_hud(&self, message: &str);
    /// Shows a failure in the HUD.
    fn show_failure(&self, message: &str);
}

/// Everything the color commands share.
pub struct Colors {
    host: Arc<dyn ColorHost>,
    history: History,
}

impl std::fmt::Debug for Colors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Colors")
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

impl Colors {
    /// The color commands, with the history kept in `file` (in memory only when `None`).
    pub fn new(host: Arc<dyn ColorHost>, file: Option<UserFile>) -> Arc<Self> {
        Arc::new(Self {
            host,
            history: History::open(file),
        })
    }

    /// The picked colors.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Pick Color: hides the bar, waits for the pick, then copies the color and keeps it.
    fn pick(self: &Arc<Self>) -> Result<Outcome, ActionError> {
        self.host.hide_bar();
        let colors = Arc::clone(self);
        std::thread::Builder::new()
            .name("color-pick".into())
            .spawn(move || {
                std::thread::sleep(HIDE_DELAY);
                match colors.host.pick() {
                    Ok(Some(color)) => colors.picked(color),
                    Ok(None) => {}
                    Err(error) => colors.host.show_failure(&error),
                }
            })
            .map_err(|error| ActionError::Failed(format!("Could not pick a color: {error}")))?;
        Ok(ActionOutcome::Close.into())
    }

    /// Keeps a picked color and copies it as HEX.
    pub fn picked(&self, color: Color) {
        self.history.add(color, crate::format::now_ms());
        let hex = color.hex();
        match self.host.copy(&hex) {
            Ok(()) => self.host.show_hud(&format!("Copied {hex}")),
            Err(error) => self.host.show_failure(&error),
        }
    }
}

/// The color commands and answers in root search.
pub struct ColorsProvider {
    colors: Arc<Colors>,
    commands: CommandsProvider,
}

impl std::fmt::Debug for ColorsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColorsProvider").finish_non_exhaustive()
    }
}

impl ColorsProvider {
    /// The commands over `colors`.
    pub fn new(colors: &Arc<Colors>) -> Self {
        Self {
            colors: Arc::clone(colors),
            commands: commands(colors),
        }
    }
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn commands(colors: &Arc<Colors>) -> CommandsProvider {
    let pick = {
        let colors = Arc::clone(colors);
        Command::new("pick", "Pick Color", move |_: &str, _: &ActionContext| {
            colors.pick()
        })
        .with_subtitle("Copy the color of any pixel on the screen")
        .with_icon(glyph("pipette"))
        .with_keywords(&["color picker", "eyedropper", "colour", "sample", "screen"])
    };
    let history = {
        let colors = Arc::clone(colors);
        Command::new(
            "history",
            "Color History",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(ColorHistoryView::new(Arc::clone(
                    &colors,
                )))))
            },
        )
        .with_subtitle("Colors you picked, in every format")
        .with_icon(glyph("palette"))
        .with_keywords(&["colors", "colour", "swatches", "picked"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    let convert = {
        let colors = Arc::clone(colors);
        Command::new(
            "convert",
            "Convert Color",
            move |_: &str, context: &ActionContext| {
                let text = context.arguments.first().map_or("", String::as_str);
                match Color::parse(text) {
                    Some(color) => Ok(Outcome::Push(Box::new(ColorView::new(
                        Arc::clone(&colors),
                        color,
                    )))),
                    None => Ok(ActionOutcome::Toast {
                        style: ToastStyle::Failure,
                        message: "Enter a color such as #ff8800, rgb(255 136 0) or teal".into(),
                    }
                    .into()),
                }
            },
        )
        .with_subtitle("HEX, RGB, HSL, OKLCH, `SwiftUI` and CSS, with contrast")
        .with_icon(glyph("contrast"))
        .with_keywords(&["colour", "hex", "rgb", "hsl", "oklch", "contrast", "wcag"])
        .with_argument(ArgumentSpec::text("color", "#ff8800"))
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    CommandsProvider::new(
        PROVIDER,
        SectionKind::Commands,
        vec![pick, history, convert],
    )
}

/// The color a root query names: any notation, or `color <name>`.
pub fn answer_color(query: &str) -> Option<Color> {
    let query = query.trim();
    if let Some(color) = Color::parse_notation(query) {
        return Some(color);
    }
    let lower = query.to_ascii_lowercase();
    let name = lower
        .strip_prefix("color ")
        .or_else(|| lower.strip_prefix("colour "))?;
    Color::parse(name)
}

/// The actions that copy a color in each format, `first` first; it runs on ↵.
pub(crate) fn copy_actions(first: Format) -> Vec<Action> {
    std::iter::once(first)
        .chain(Format::ALL.into_iter().filter(|format| *format != first))
        .enumerate()
        .map(|(i, format)| {
            let action = Action::new(
                format!("copy-{}", format.id()),
                format!("Copy {}", format.title()),
            );
            match i {
                0 => action.with_shortcut("Enter"),
                1 => action.with_shortcut("mod+Enter"),
                _ => action,
            }
        })
        .collect()
}

/// The text a `copy-<format>` action copies.
pub(crate) fn copy_text(color: Color, action: &str) -> Option<String> {
    let format = Format::from_id(action.strip_prefix("copy-")?)?;
    Some(color.format(format))
}

impl Provider for ColorsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Commands
    }

    fn items(&self) -> Arc<[Item]> {
        self.commands.items()
    }

    fn answer(&self, query: &str) -> Option<Item> {
        let color = answer_color(query)?;
        let hex = color.hex();
        // The question on the left, the answer on the right: a typed hex color answers with
        // RGB, anything else with HEX; ↵ copies the answer.
        let shown = if query.trim().starts_with('#') {
            Format::Rgb
        } else {
            Format::Hex
        };
        let mut item = Item::new(ItemId::from(ANSWER_ID), color.format(shown))
            .with_subtitle(query.trim())
            .with_kind(ItemKind::Answer)
            .with_icon(Icon::Color { color: hex.clone() });
        item.actions = copy_actions(shown);
        item.actions
            .push(Action::new("details", "Show Formats & Contrast").with_shortcut("mod+d"));
        item.accessories.push(Accessory::Tag {
            text: color.name().map_or_else(|| "Color".into(), str::to_owned),
        });
        item.payload = Some(hex.into());
        Some(item)
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item.id.as_str() != ANSWER_ID {
            return self.commands.perform(item, action_id, context);
        }
        let color = item
            .payload
            .as_deref()
            .and_then(Color::parse_notation)
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        if action_id == "details" {
            return Ok(Outcome::Push(Box::new(ColorView::new(
                Arc::clone(&self.colors),
                color,
            ))));
        }
        let text = copy_text(color, action_id).ok_or_else(|| ActionError::Unsupported {
            item: item.id.to_string(),
            action: action_id.into(),
        })?;
        Ok(ActionOutcome::CopyText { text }.into())
    }
}
