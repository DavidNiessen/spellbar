//! The "Clipboard History" screen: a searchable list of clips with a preview of the selected
//! one, filterable by type.

use std::fmt::Write as _;
use std::sync::Arc;

use glinto_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, SearchDropdown, View,
};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, DropdownOption, Outcome, ToastStyle,
    ViewController,
};
use glinto_platform::clipboard::Contents;
use glinto_store::ClipKind;

use super::{Clip, ClipboardService, content};

/// Most rows rendered at once. The history keeps more; searching finds them.
const MAX_ROWS: usize = 250;
/// Characters of text shown in the preview.
const PREVIEW_CHARS: usize = 4000;
/// Files listed in the preview of a files clip.
const PREVIEW_FILES: usize = 20;
/// Files opened at most by one "Open" action.
const MAX_OPEN_FILES: usize = 10;

/// Prefix of row ids: `clip-<id>`.
const ROW_PREFIX: &str = "clip-";

const PASTE: &str = "paste";
const COPY: &str = "copy";
const PASTE_PLAIN: &str = "paste-plain";
const OPEN: &str = "open";
const PIN: &str = "pin";
const UNPIN: &str = "unpin";
const DELETE: &str = "delete";
const DELETE_ALL: &str = "delete-all";
const SEQUENCE: &str = "paste-sequentially";
const STOP_SEQUENCE: &str = "stop-sequence";
/// Row id of the row that shows a running paste sequence.
const SEQUENCE_ROW: &str = "sequence";

/// The types the dropdown filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    Text,
    Links,
    Colors,
    Images,
    Files,
}

impl Filter {
    const ALL: [Self; 5] = [
        Self::Text,
        Self::Links,
        Self::Colors,
        Self::Images,
        Self::Files,
    ];

    fn value(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Links => "links",
            Self::Colors => "colors",
            Self::Images => "images",
            Self::Files => "files",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Links => "Links",
            Self::Colors => "Colors",
            Self::Images => "Images",
            Self::Files => "Files",
        }
    }

    fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|filter| filter.value() == value)
    }

    fn accepts(self, kind: ClipKind) -> bool {
        match self {
            Self::Text => matches!(kind, ClipKind::Text | ClipKind::Html),
            Self::Links => kind == ClipKind::Link,
            Self::Colors => kind == ClipKind::Color,
            Self::Images => kind == ClipKind::Image,
            Self::Files => kind == ClipKind::Files,
        }
    }
}

/// Dropdown value for every type.
const ALL_TYPES: &str = "all";

/// The clipboard history screen.
#[derive(Debug)]
pub struct ClipboardView {
    service: Arc<ClipboardService>,
    filter: Option<Filter>,
}

impl ClipboardView {
    /// A view over `service`'s clips.
    pub fn new(service: Arc<ClipboardService>) -> Self {
        Self {
            service,
            filter: None,
        }
    }

    fn rows(&self, query: &str, now: i64) -> (Vec<ListItem>, Vec<ListItem>) {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let clips = self.service.clips();
        let mut pinned = Vec::new();
        let mut recent = Vec::new();
        for clip in clips
            .iter()
            .filter(|clip| {
                self.filter
                    .is_none_or(|filter| filter.accepts(clip.meta.kind))
            })
            .filter(|clip| {
                words
                    .iter()
                    .all(|word| clip.haystack.contains(word.as_str()))
            })
            .take(MAX_ROWS)
        {
            let row = row(clip, now);
            if clip.meta.is_pinned() {
                pinned.push(row);
            } else {
                recent.push(row);
            }
        }
        (pinned, recent)
    }

    fn empty(&self, query: &str) -> EmptyView {
        let (title, description) = if !query.trim().is_empty() || self.filter.is_some() {
            (
                "No Matching Clips",
                "Try other words, or show every type.".to_owned(),
            )
        } else if self.service.is_watching() {
            (
                "No Clipboard History",
                "Copy something and it shows up here.".to_owned(),
            )
        } else {
            (
                "Clipboard History Is Off",
                "Glinto cannot watch the clipboard on this system.".to_owned(),
            )
        };
        EmptyView {
            title: title.into(),
            description: Some(description),
            icon: Icon::Glyph {
                name: "clipboard".into(),
            },
        }
    }
}

impl ViewController for ClipboardView {
    fn title(&self) -> String {
        "Clipboard History".into()
    }

    fn render(&mut self, query: &str) -> View {
        let (pinned, recent) = self.rows(query, now_ms());
        let sequence = self
            .service
            .sequence_status()
            .filter(|_| query.trim().is_empty())
            .map(|status| ListSection {
                title: None,
                items: vec![sequence_row(status)],
            });
        let sections = sequence
            .into_iter()
            .chain(
                [("Pinned", pinned), ("Recent", recent)]
                    .into_iter()
                    .filter(|(_, items)| !items.is_empty())
                    .map(|(title, items)| ListSection {
                        title: Some(title.into()),
                        items,
                    }),
            )
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search clipboard history…".into()),
                filtering: false,
                dropdown: Some(SearchDropdown {
                    tooltip: "Type".into(),
                    options: std::iter::once(DropdownOption::new(ALL_TYPES, "All Types"))
                        .chain(
                            Filter::ALL
                                .into_iter()
                                .map(|filter| DropdownOption::new(filter.value(), filter.title())),
                        )
                        .collect(),
                    value: self.filter.map_or(ALL_TYPES, Filter::value).into(),
                }),
            },
            sections,
            empty: Some(self.empty(query)),
            show_detail: true,
            loading: false,
            selected: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item_id == SEQUENCE_ROW {
            return match action_id {
                STOP_SEQUENCE => {
                    self.service.stop_sequence();
                    Ok(Outcome::Refresh)
                }
                _ => Err(ActionError::Unsupported {
                    item: item_id.to_owned(),
                    action: action_id.to_owned(),
                }),
            };
        }
        let id = item_id
            .strip_prefix(ROW_PREFIX)
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let outcome = match action_id {
            PASTE => {
                let contents = self.service.contents(id)?;
                self.service.paste(id, &contents)?;
                ActionOutcome::Close
            }
            PASTE_PLAIN => {
                let text = self
                    .service
                    .contents(id)?
                    .text
                    .ok_or_else(|| ActionError::Failed("This clip has no plain text".into()))?;
                self.service.paste(id, &Contents::text(text))?;
                ActionOutcome::Close
            }
            SEQUENCE => ActionOutcome::Hud {
                message: match self.service.start_sequence(id)? {
                    1 => "Paste Sequence: 1 Clip".into(),
                    n => format!("Paste Sequence: {n} Clips"),
                },
            },
            COPY => {
                let contents = self.service.contents(id)?;
                self.service.copy(id, &contents)?;
                ActionOutcome::Hud {
                    message: "Copied to Clipboard".into(),
                }
            }
            OPEN => {
                open(&self.service.contents(id)?)?;
                ActionOutcome::Close
            }
            PIN | UNPIN => {
                self.service.set_pinned(id, action_id == PIN)?;
                return Ok(Outcome::Refresh);
            }
            DELETE => {
                self.service.delete(id)?;
                return Ok(Outcome::Refresh);
            }
            DELETE_ALL => {
                if !context.confirmed {
                    return Ok(ActionOutcome::Confirm {
                        confirmation: Confirmation {
                            title: "Delete All Clips?".into(),
                            message: Some(
                                "Everything you copied is deleted, except pinned clips. This \
                                 cannot be undone."
                                    .into(),
                            ),
                            confirm_title: "Delete All".into(),
                            destructive: true,
                        },
                    }
                    .into());
                }
                let deleted = self.service.clear(true)?;
                ActionOutcome::Toast {
                    style: ToastStyle::Success,
                    message: match deleted {
                        1 => "Deleted 1 clip".into(),
                        n => format!("Deleted {n} clips"),
                    },
                }
            }
            _ => {
                return Err(ActionError::Unsupported {
                    item: item_id.to_owned(),
                    action: action_id.to_owned(),
                });
            }
        };
        Ok(outcome.into())
    }

    fn set_dropdown(&mut self, value: &str) {
        self.filter = Filter::from_value(value);
    }
}

/// Opens a link in the browser, or files with their default applications.
fn open(contents: &Contents) -> Result<(), ActionError> {
    let failed = |err: glinto_platform::Error| ActionError::Failed(err.to_string());
    if !contents.files.is_empty() {
        for path in contents.files.iter().take(MAX_OPEN_FILES) {
            glinto_platform::shell::open_path(path).map_err(failed)?;
        }
        return Ok(());
    }
    let link = contents
        .text
        .as_deref()
        .map(str::trim)
        .filter(|text| content::is_link(text))
        .ok_or_else(|| ActionError::Failed("This clip is not a link".into()))?;
    glinto_platform::shell::open_url(link).map_err(failed)
}

fn row(clip: &Clip, now: i64) -> ListItem {
    let meta = &clip.meta;
    let mut item = ListItem::new(format!("{ROW_PREFIX}{}", meta.id), clip.title.clone())
        .with_icon(icon(clip))
        .with_accessory(Accessory::Text {
            text: relative_time(meta.last_copied_at, now),
        })
        .with_detail(detail(clip));
    for action in actions(clip) {
        item = item.with_action(action);
    }
    item
}

fn icon(clip: &Clip) -> Icon {
    if let Some(color) = &clip.color {
        return Icon::Color {
            color: color.clone(),
        };
    }
    let name = match clip.meta.kind {
        ClipKind::Text => "text-lines",
        ClipKind::Html => "rich-text",
        ClipKind::Link => "link",
        ClipKind::Color => "palette",
        ClipKind::Image => "image",
        ClipKind::Files if clip.files.len() == 1 => "file",
        ClipKind::Files => "files",
    };
    Icon::Glyph { name: name.into() }
}

/// The row at the top while a paste sequence runs.
fn sequence_row(status: super::SequenceStatus) -> ListItem {
    ListItem::new(
        SEQUENCE_ROW,
        format!("Pasting Clip {} of {}", status.current, status.total),
    )
    .with_icon(Icon::Glyph {
        name: "clipboard".into(),
    })
    .with_action(Action::new(STOP_SEQUENCE, "Stop Paste Sequence").with_shortcut("Enter"))
    .with_detail(ItemDetail {
        markdown: Some(
            "Each paste shortcut pastes the next clip, in the order they were copied. \
             Copying something else ends the sequence."
                .into(),
        ),
        metadata: Vec::new(),
    })
}

fn actions(clip: &Clip) -> Vec<Action> {
    let kind = clip.meta.kind;
    let mut actions = vec![
        Action::new(PASTE, "Paste to Active App").with_shortcut("Enter"),
        Action::new(COPY, "Copy to Clipboard").with_shortcut("mod+Enter"),
        Action::new(SEQUENCE, "Paste Sequentially From Here").with_shortcut("mod+shift+v"),
    ];
    if kind == ClipKind::Html {
        actions
            .push(Action::new(PASTE_PLAIN, "Paste as Plain Text").with_shortcut("mod+shift+Enter"));
    }
    match kind {
        ClipKind::Link => actions.push(Action::new(OPEN, "Open Link").with_shortcut("mod+o")),
        ClipKind::Files => actions.push(
            Action::new(
                OPEN,
                if clip.files.len() == 1 {
                    "Open File"
                } else {
                    "Open Files"
                },
            )
            .with_shortcut("mod+o"),
        ),
        _ => {}
    }
    actions.push(if clip.meta.is_pinned() {
        Action::new(UNPIN, "Unpin Clip").with_shortcut("mod+shift+p")
    } else {
        Action::new(PIN, "Pin Clip").with_shortcut("mod+shift+p")
    });
    actions.push(
        Action::new(DELETE, "Delete Clip")
            .with_shortcut("ctrl+x")
            .destructive(),
    );
    actions.push(
        Action::new(DELETE_ALL, "Delete All Clips…")
            .with_shortcut("ctrl+shift+x")
            .destructive(),
    );
    actions
}

fn detail(clip: &Clip) -> ItemDetail {
    ItemDetail {
        markdown: Some(preview(clip)),
        metadata: metadata(clip),
    }
}

/// The Markdown preview of a clip.
fn preview(clip: &Clip) -> String {
    let text = clip.text.as_deref().unwrap_or("");
    match clip.meta.kind {
        ClipKind::Image => format!("![{}](media:clipboard/{})", clip.title, clip.meta.id),
        ClipKind::Color => match &clip.color {
            Some(color) => format!(
                "![{color}](media:color/{})\n\n`{}`",
                color.trim_start_matches('#'),
                text.trim()
            ),
            None => code_block(text, false),
        },
        ClipKind::Link => {
            let link = text.trim();
            format!("[{}]({link})", escape_markdown(link))
        }
        ClipKind::Files => {
            let mut list = String::new();
            for path in clip.files.iter().take(PREVIEW_FILES) {
                let _ = writeln!(list, "- `{}`", path.display().to_string().replace('`', "'"));
            }
            if clip.files.len() > PREVIEW_FILES {
                let _ = writeln!(list, "- and {} more", clip.files.len() - PREVIEW_FILES);
            }
            list
        }
        ClipKind::Text | ClipKind::Html => code_block(text, clip.text_truncated),
    }
}

/// `text` as a fenced code block, so it shows exactly as copied, cut at [`PREVIEW_CHARS`].
fn code_block(text: &str, truncated: bool) -> String {
    let shown: String = text.chars().take(PREVIEW_CHARS).collect();
    let cut = truncated || text.chars().nth(PREVIEW_CHARS).is_some();
    // A fence longer than any run of backticks in the text, so the text cannot close it.
    let longest = shown.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let mut block = format!("{fence}text\n{shown}\n{fence}");
    if cut {
        block.push_str("\n\n*Preview shortened. Pasting uses the whole text.*");
    }
    block
}

/// Escapes characters Markdown would read as formatting in link text.
fn escape_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn metadata(clip: &Clip) -> Vec<Metadata> {
    let meta = &clip.meta;
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let mut entries = Vec::new();
    if let Some(app) = meta
        .source_app_name
        .as_deref()
        .filter(|name| !name.is_empty())
    {
        entries.push(label("Application", app.to_owned()));
    }
    entries.push(label("Content Type", content_type(meta.kind).into()));
    match meta.kind {
        ClipKind::Image => {
            if let Some((width, height)) = clip.image_size {
                entries.push(label("Dimensions", format!("{width}×{height}")));
            }
        }
        ClipKind::Files => entries.push(label("Files", clip.files.len().to_string())),
        _ => {
            if let Some(text) = clip.text.as_deref() {
                let more = if clip.text_truncated { "+" } else { "" };
                entries.push(label(
                    "Characters",
                    format!("{}{more}", text.chars().count()),
                ));
                entries.push(label(
                    "Words",
                    format!("{}{more}", text.split_whitespace().count()),
                ));
                entries.push(label(
                    "Lines",
                    format!("{}{more}", text.lines().count().max(1)),
                ));
            }
        }
    }
    entries.push(label("Size", format_bytes(meta.byte_size)));
    entries.push(label("Times Copied", meta.copy_count.to_string()));
    if meta.copy_count > 1 {
        entries.push(label("First Copied", absolute_time(meta.created_at)));
        entries.push(label("Last Copied", absolute_time(meta.last_copied_at)));
    } else {
        entries.push(label("Copied", absolute_time(meta.created_at)));
    }
    entries
}

fn content_type(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::Text => "Text",
        ClipKind::Html => "Rich Text",
        ClipKind::Link => "Link",
        ClipKind::Color => "Color",
        ClipKind::Image => "Image",
        ClipKind::Files => "Files",
    }
}

/// `"512 bytes"`, `"1.5 KB"`, `"12 MB"`.
#[allow(
    clippy::cast_precision_loss,
    reason = "sizes are shown with one decimal place at most"
)]
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".into()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut value = bytes as f64;
    let mut unit = "";
    for name in UNITS {
        value /= 1000.0;
        unit = name;
        if value < 1000.0 {
            break;
        }
    }
    if value < 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// `"Now"`, `"5m"`, `"3h"`, `"2d"`, then the date.
fn relative_time(then: i64, now: i64) -> String {
    let seconds = (now - then).max(0) / 1000;
    match seconds {
        0..60 => "Now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        86_400..604_800 => format!("{}d", seconds / 86_400),
        _ => local(then).map_or_else(String::new, |time| time.strftime("%b %-d").to_string()),
    }
}

/// The date and time in the local time zone, such as `"Dec 11, 2026 at 14:05"`.
fn absolute_time(ms: i64) -> String {
    local(ms).map_or_else(String::new, |time| {
        time.strftime("%b %-d, %Y at %H:%M").to_string()
    })
}

fn local(ms: i64) -> Option<jiff::ZonedDateTime> {
    let timestamp = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(timestamp.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_cannot_be_closed_by_the_text() {
        let block = code_block("a ``` b", false);
        assert!(block.starts_with("````text\n"));
        assert!(block.ends_with("\n````"));
        assert_eq!(code_block("plain", false), "```text\nplain\n```");
    }

    #[test]
    fn long_text_is_cut_with_a_note() {
        let long = "x".repeat(PREVIEW_CHARS + 10);
        let block = code_block(&long, false);
        assert!(block.contains(&"x".repeat(PREVIEW_CHARS)));
        assert!(!block.contains(&"x".repeat(PREVIEW_CHARS + 1)));
        assert!(block.ends_with("Pasting uses the whole text.*"));
        assert!(code_block("short", true).contains("Preview shortened"));
    }

    #[test]
    fn link_text_is_escaped() {
        assert_eq!(
            escape_markdown("https://a.example/x_[1]"),
            r"https://a.example/x\_\[1\]"
        );
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(format_bytes(1), "1 byte");
        assert_eq!(format_bytes(999), "999 bytes");
        assert_eq!(format_bytes(1500), "1.5 KB");
        assert_eq!(format_bytes(12_000_000), "12 MB");
        assert_eq!(format_bytes(2_500_000_000), "2.5 GB");
    }

    #[test]
    fn recent_times_are_relative() {
        let now = 1_800_000_000_000;
        assert_eq!(relative_time(now, now), "Now");
        assert_eq!(relative_time(now + 5000, now), "Now");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5m");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3h");
        assert_eq!(relative_time(now - 2 * 86_400_000, now), "2d");
        assert!(!relative_time(now - 30 * 86_400_000, now).is_empty());
    }

    #[test]
    fn filters_group_kinds() {
        assert!(Filter::Text.accepts(ClipKind::Html));
        assert!(Filter::Text.accepts(ClipKind::Text));
        assert!(!Filter::Text.accepts(ClipKind::Link));
        for filter in Filter::ALL {
            assert_eq!(Filter::from_value(filter.value()), Some(filter));
        }
        assert_eq!(Filter::from_value(ALL_TYPES), None);
    }
}
