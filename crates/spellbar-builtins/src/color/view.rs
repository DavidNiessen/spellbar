//! The color views: one color in every format with its contrast, and the history grid.

use std::sync::Arc;

use spellbar_core::protocol::{
    ActionSpec as Action, EmptyView, GridContent, GridItem, GridSection, GridView, Icon,
    ItemDetail, ListItem, ListSection, ListView, Metadata, SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, ViewController,
};

use super::model::{Color, Format};
use super::{Colors, copy_actions, copy_text};

const PASTE: &str = "paste";
const COPY: &str = "copy";
const SAVE: &str = "save";
const DETAILS: &str = "details";
const DELETE: &str = "delete";
const CLEAR: &str = "clear";
const PICK: &str = "pick";
/// Tile ID of “Pick Color” in the history.
const PICK_TILE: &str = "pick";

/// WCAG 2 rating of a contrast ratio for normal text.
fn rating(ratio: f64) -> &'static str {
    if ratio >= 7.0 {
        "AAA"
    } else if ratio >= 4.5 {
        "AA"
    } else if ratio >= 3.0 {
        "AA Large"
    } else {
        "Fails"
    }
}

/// The swatch, name and contrast of a color as a detail pane.
fn detail(color: Color) -> ItemDetail {
    let hex = color.hex();
    let swatch = hex.trim_start_matches('#');
    let white = color.contrast(Color::rgb(255, 255, 255));
    let black = color.contrast(Color::rgb(0, 0, 0));
    let mut metadata = Vec::new();
    if let Some(name) = color.name() {
        metadata.push(Metadata::Label {
            title: "CSS Name".into(),
            text: name.into(),
        });
    }
    metadata.extend([
        Metadata::Label {
            title: "Contrast on White".into(),
            text: format!("{white:.2}:1 · {}", rating(white)),
        },
        Metadata::Label {
            title: "Contrast on Black".into(),
            text: format!("{black:.2}:1 · {}", rating(black)),
        },
        Metadata::Label {
            title: "Text on It".into(),
            text: if white >= black { "White" } else { "Black" }.into(),
        },
    ]);
    ItemDetail {
        markdown: Some(format!("![{hex}](media:color/{swatch})")),
        metadata,
    }
}

/// One color in every format.
#[derive(Debug)]
pub struct ColorView {
    colors: Arc<Colors>,
    color: Color,
}

impl ColorView {
    /// The formats of `color`.
    pub fn new(colors: Arc<Colors>, color: Color) -> Self {
        Self { colors, color }
    }
}

impl ViewController for ColorView {
    fn title(&self) -> String {
        self.color.hex()
    }

    fn render(&mut self, _query: &str) -> View {
        let detail = detail(self.color);
        let swatch = Icon::Color {
            color: self.color.hex(),
        };
        let items = Format::ALL
            .into_iter()
            .map(|format| {
                ListItem::new(format.id(), self.color.format(format))
                    .with_subtitle(format.title())
                    .with_icon(swatch.clone())
                    .with_keywords([format.title()])
                    .with_action(Action::new(COPY, "Copy").with_shortcut("Enter"))
                    .with_action(Action::new(PASTE, "Paste").with_shortcut("mod+Enter"))
                    .with_action(Action::new(SAVE, "Add to Color History").with_shortcut("mod+s"))
                    .with_detail(detail.clone())
            })
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search formats…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection {
                title: Some("Formats".into()),
                items,
            }],
            empty: None,
            show_detail: true,
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id == SAVE {
            self.colors.history.add(self.color, crate::format::now_ms());
            return Ok(ActionOutcome::Toast {
                style: spellbar_core::ToastStyle::Success,
                message: "Added to Color History".into(),
            }
            .into());
        }
        let format =
            Format::from_id(item_id).ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        let text = self.color.format(format);
        match action_id {
            COPY => Ok(ActionOutcome::CopyText { text }.into()),
            PASTE => Ok(ActionOutcome::PasteText { text }.into()),
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }
}

/// The picked colors as swatches.
#[derive(Debug)]
pub struct ColorHistoryView {
    colors: Arc<Colors>,
}

impl ColorHistoryView {
    /// The history of `colors`.
    pub fn new(colors: Arc<Colors>) -> Self {
        Self { colors }
    }
}

impl ViewController for ColorHistoryView {
    fn title(&self) -> String {
        "Color History".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let now = crate::format::now_ms();
        let pick = GridItem {
            id: PICK_TILE.into(),
            content: GridContent::Icon {
                icon: Icon::Glyph {
                    name: "pipette".into(),
                },
            },
            title: "Pick Color".into(),
            subtitle: Some("From the screen".into()),
            keywords: vec!["new".into(), "eyedropper".into()],
            actions: vec![Action::new(PICK, "Pick Color").with_shortcut("Enter")],
        };
        let tiles: Vec<GridItem> = self
            .colors
            .history
            .entries()
            .into_iter()
            .filter_map(|entry| {
                let color = entry.color()?;
                let mut actions = copy_actions(Format::Hex);
                actions.extend([
                    Action::new(PASTE, "Paste HEX").with_shortcut("mod+shift+v"),
                    Action::new(DETAILS, "Show Formats & Contrast").with_shortcut("mod+d"),
                    Action::new(DELETE, "Delete Color")
                        .with_shortcut("ctrl+x")
                        .destructive(),
                    Action::new(CLEAR, "Clear Color History")
                        .with_shortcut("ctrl+shift+x")
                        .destructive(),
                ]);
                let mut keywords: Vec<String> = Format::ALL
                    .iter()
                    .skip(1)
                    .take(3)
                    .map(|format| color.format(*format))
                    .collect();
                keywords.extend(color.name().map(str::to_owned));
                Some(GridItem {
                    id: entry.hex.clone(),
                    content: GridContent::Color {
                        color: entry.hex.clone(),
                    },
                    title: entry.hex,
                    subtitle: Some(crate::format::relative_time(entry.picked_at_ms, now)),
                    keywords,
                    actions,
                })
            })
            .collect();
        let empty = tiles.is_empty();
        let mut sections = vec![GridSection {
            title: None,
            items: vec![pick],
        }];
        if !empty {
            sections.push(GridSection {
                title: Some("Picked".into()),
                items: tiles,
            });
        }
        GridView {
            search: SearchBar {
                placeholder: Some("Search colors…".into()),
                filtering: true,
                dropdown: None,
            },
            columns: 6,
            sections,
            empty: Some(EmptyView {
                title: "No Colors Found".into(),
                description: None,
                icon: Icon::Glyph {
                    name: "palette".into(),
                },
            }),
            loading: false,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id == PICK {
            return self.colors.pick();
        }
        if action_id == CLEAR {
            if !context.confirmed {
                return Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: "Clear the color history?".into(),
                        message: Some("Every picked color is forgotten.".into()),
                        confirm_title: "Clear History".into(),
                        destructive: true,
                    },
                }
                .into());
            }
            self.colors.history.clear();
            return Ok(Outcome::Refresh);
        }
        let color = Color::parse_notation(item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        match action_id {
            DETAILS => Ok(Outcome::Push(Box::new(ColorView::new(
                Arc::clone(&self.colors),
                color,
            )))),
            PASTE => Ok(ActionOutcome::PasteText { text: color.hex() }.into()),
            DELETE => {
                if self.colors.history.remove(item_id) {
                    Ok(Outcome::Refresh)
                } else {
                    Err(ActionError::ItemNotFound(item_id.into()))
                }
            }
            other => {
                let text = copy_text(color, other).ok_or_else(|| ActionError::Unsupported {
                    item: item_id.into(),
                    action: other.into(),
                })?;
                Ok(ActionOutcome::CopyText { text }.into())
            }
        }
    }
}
