//! The "Clipboard History" screen: a searchable list of clips with a preview of the selected
//! one, filterable by type.

use std::fmt::Write as _;
use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, Pagination, SearchBar, SearchDropdown, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, DropdownOption, Outcome, ToastStyle,
    ViewController, ViewId, ViewNotifier,
};
use spellbar_platform::clipboard::Contents;
use spellbar_store::ClipKind;

use super::{Clip, ClipboardService, content};
use crate::format::{absolute_time, format_bytes, now_ms, relative_time};

/// Rows per page: the bar asks for the next page as the user scrolls near the end.
const PAGE_ROWS: usize = 100;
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
const COPY_TEXT: &str = "copy-text";
const OPEN_CODE: &str = "open-code";
const COPY_CODE: &str = "copy-code";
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
    /// Pages shown for the current search and filter.
    pages: usize,
    /// The search the pages belong to; another one starts at the first page.
    query: String,
    /// This view, while it is attached: told when copied images were read.
    attached: Option<ViewId>,
}

impl ClipboardView {
    /// A view over `service`'s clips.
    pub fn new(service: Arc<ClipboardService>) -> Self {
        Self {
            service,
            filter: None,
            pages: 1,
            query: String::new(),
            attached: None,
        }
    }

    /// The rows of the pages shown, and whether more clips match.
    fn rows(&self, query: &str, now: i64) -> (Vec<ListItem>, Vec<ListItem>, bool) {
        let shown = self.pages * PAGE_ROWS;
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
            .take(shown + 1)
        {
            if pinned.len() + recent.len() == shown {
                return (pinned, recent, true);
            }
            let row = row(clip, now);
            if clip.meta.is_pinned() {
                pinned.push(row);
            } else {
                recent.push(row);
            }
        }
        (pinned, recent, false)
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
                "Spellbar cannot watch the clipboard on this system.".to_owned(),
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
        if query != self.query {
            query.clone_into(&mut self.query);
            self.pages = 1;
        }
        let (pinned, recent, more) = self.rows(query, now_ms());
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
            pagination: Some(Pagination { has_more: more }),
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
            COPY_TEXT | COPY_CODE | OPEN_CODE => self.image_action(id, item_id, action_id)?,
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
        self.pages = 1;
    }

    fn load_more(&mut self) {
        self.pages += 1;
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        if let Some(old) = self.attached.replace(notifier.id()) {
            self.service.detach_view(old);
        }
        self.service.attach_view(notifier);
    }
}

impl Drop for ClipboardView {
    fn drop(&mut self) {
        if let Some(id) = self.attached.take() {
            self.service.detach_view(id);
        }
    }
}

impl ClipboardView {
    /// The actions on what an image says: its text and its QR code.
    fn image_action(
        &self,
        id: i64,
        item_id: &str,
        action_id: &str,
    ) -> Result<ActionOutcome, ActionError> {
        let clip = self
            .service
            .clips()
            .iter()
            .find(|clip| clip.meta.id == id)
            .cloned()
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        let code = clip.codes.as_ref().and_then(|codes| codes.first()).cloned();
        Ok(match action_id {
            COPY_TEXT => {
                let text = clip
                    .recognized
                    .filter(|text| !text.trim().is_empty())
                    .ok_or_else(|| ActionError::Failed("No text was found in this image".into()))?;
                self.service.copy_text(&text)?;
                ActionOutcome::Hud {
                    message: "Copied Text".into(),
                }
            }
            COPY_CODE => {
                let code = code.ok_or_else(|| {
                    ActionError::Failed("No QR code was found in this image".into())
                })?;
                self.service.copy_text(&code)?;
                ActionOutcome::Hud {
                    message: "Copied QR Code Content".into(),
                }
            }
            _ => {
                let link = code.filter(|code| content::is_link(code)).ok_or_else(|| {
                    ActionError::Failed("The QR code in this image is not a link".into())
                })?;
                spellbar_platform::shell::open_url(&link)
                    .map_err(|err| ActionError::Failed(err.to_string()))?;
                ActionOutcome::Close
            }
        })
    }
}

/// Opens a link in the browser, or files with their default applications.
fn open(contents: &Contents) -> Result<(), ActionError> {
    let failed = |err: spellbar_platform::Error| ActionError::Failed(err.to_string());
    if !contents.files.is_empty() {
        for path in contents.files.iter().take(MAX_OPEN_FILES) {
            spellbar_platform::shell::open_path(path).map_err(failed)?;
        }
        return Ok(());
    }
    let link = contents
        .text
        .as_deref()
        .map(str::trim)
        .filter(|text| content::is_link(text))
        .ok_or_else(|| ActionError::Failed("This clip is not a link".into()))?;
    spellbar_platform::shell::open_url(link).map_err(failed)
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
        ClipKind::Image => {
            if clip
                .recognized
                .as_deref()
                .is_some_and(|text| !text.trim().is_empty())
            {
                actions.push(Action::new(COPY_TEXT, "Copy Text").with_shortcut("mod+shift+c"));
            }
            if let Some(code) = clip.codes.as_ref().and_then(|codes| codes.first()) {
                if content::is_link(code) {
                    actions
                        .push(Action::new(OPEN_CODE, "Open QR Code Link").with_shortcut("mod+o"));
                }
                actions.push(
                    Action::new(COPY_CODE, "Copy QR Code Content").with_shortcut("mod+shift+q"),
                );
            }
        }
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
        ClipKind::Image => {
            let mut preview = format!("![{}](media:clipboard/{})", clip.title, clip.meta.id);
            for code in clip.codes.iter().flatten() {
                let _ = write!(preview, "\n\n**QR code:** {}", inline_code(code));
            }
            if let Some(text) = clip
                .recognized
                .as_deref()
                .filter(|text| !text.trim().is_empty())
            {
                preview.push_str("\n\n**Text in this image**\n\n");
                preview.push_str(&code_block(text, false));
            }
            preview
        }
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

/// `text` on one line as inline code, with a fence no run of backticks in it can close.
fn inline_code(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let longest = line.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    format!("{fence} {line} {fence}")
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
            let words = clip
                .recognized
                .as_deref()
                .map_or(0, |text| text.split_whitespace().count());
            if words > 0 {
                entries.push(label("Recognized Words", words.to_string()));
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
