//! The Transform Text list: every transform applied to one input, previewed beside the list.

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    SearchBar, View,
};
use spellbar_core::{ActionContext, ActionError, ActionOutcome, Outcome, ViewController};

use super::transforms::{Group, Transform};
use super::{Input, Source, group_glyph, stats, stats_metadata};
use crate::format::count;

const PASTE: &str = "paste";
const COPY: &str = "copy";
/// Row ID of the statistics row.
const STATS: &str = "stats";

/// Most characters of a result shown in the preview; the actions use all of it.
const PREVIEW_CHARS: usize = 20_000;
/// Most characters of a result shown as a row's subtitle.
const SUBTITLE_CHARS: usize = 60;

/// Transform Text: the transforms of one input.
#[derive(Debug)]
pub struct TransformView {
    input: Input,
    /// The results, computed on first rendering.
    results: Option<Vec<(Transform, Result<String, String>)>>,
}

impl TransformView {
    /// The transforms of `input`.
    pub fn new(input: Input) -> Self {
        Self {
            input,
            results: None,
        }
    }

    fn results(&mut self) -> &[(Transform, Result<String, String>)] {
        let input = &self.input.text;
        self.results.get_or_insert_with(|| {
            Transform::ALL
                .into_iter()
                .map(|transform| (transform, transform.apply(input)))
                .collect()
        })
    }
}

/// The start of `text`, cut at [`PREVIEW_CHARS`].
pub(crate) fn preview(text: &str) -> String {
    match text.char_indices().nth(PREVIEW_CHARS) {
        Some((end, _)) => format!("{}\n…", &text[..end]),
        None => text.to_owned(),
    }
}

/// `text` as a fenced code block whose fence no line of it can close.
pub(crate) fn code_block(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}

/// The first line of `text`, shortened, with `⏎` when more lines follow.
fn one_line(text: &str) -> String {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let first = lines.next().unwrap_or("").trim();
    let mut out: String = first.chars().take(SUBTITLE_CHARS).collect();
    if first.chars().count() > SUBTITLE_CHARS {
        out.push('…');
    }
    if lines.next().is_some() {
        out.push_str(" ⏎");
    }
    out
}

impl ViewController for TransformView {
    fn title(&self) -> String {
        "Transform Text".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let source = self.input.source;
        let paste_title = match source {
            Source::Selection => "Replace Selection",
            Source::Clipboard | Source::Typed => "Paste Result",
        };
        let counted = stats::count(&self.input.text);
        let statistics = ListItem::new(STATS, "Statistics")
            .with_subtitle(format!(
                "{} · {} · {}",
                count(counted.words, "word"),
                count(counted.characters, "character"),
                count(counted.lines, "line")
            ))
            .with_icon(Icon::Glyph {
                name: "text-lines".into(),
            })
            .with_keywords(["count", "words", "characters", "length", "reading time"])
            .with_accessory(Accessory::Tag {
                text: match source {
                    Source::Selection => "Selection",
                    Source::Clipboard => "Clipboard",
                    Source::Typed => "Typed",
                }
                .into(),
            })
            .with_action(Action::new("copy-words", "Copy Word Count").with_shortcut("Enter"))
            .with_action(
                Action::new("copy-characters", "Copy Character Count").with_shortcut("mod+Enter"),
            )
            .with_detail(ItemDetail {
                markdown: Some(code_block(&preview(&self.input.text))),
                metadata: stats_metadata(&self.input.text),
            });
        let mut sections = vec![ListSection {
            title: Some(format!("From {}", source.describe())),
            items: vec![statistics],
        }];
        let results = self.results().to_vec();
        for group in Group::ALL {
            let items = results
                .iter()
                .filter(|(transform, _)| transform.group() == group)
                .map(|(transform, result)| row(*transform, result, paste_title))
                .collect();
            sections.push(ListSection {
                title: Some(group.title().into()),
                items,
            });
        }
        ListView {
            search: SearchBar {
                placeholder: Some("Search transforms…".into()),
                filtering: true,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Transforms Found".into(),
                description: None,
                icon: Icon::Glyph {
                    name: "type".into(),
                },
            }),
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
        if item_id == STATS {
            let counted = stats::count(&self.input.text);
            let text = match action_id {
                "copy-words" => counted.words.to_string(),
                "copy-characters" => counted.characters.to_string(),
                other => return Err(unsupported(item_id, other)),
            };
            return Ok(ActionOutcome::CopyText { text }.into());
        }
        let transform =
            Transform::from_id(item_id).ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        let result = self
            .results()
            .iter()
            .find(|(t, _)| *t == transform)
            .map(|(_, result)| result.clone())
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        let text = result.map_err(ActionError::Failed)?;
        match action_id {
            PASTE => Ok(ActionOutcome::PasteText { text }.into()),
            COPY => Ok(ActionOutcome::CopyText { text }.into()),
            other => Err(unsupported(item_id, other)),
        }
    }
}

fn unsupported(item: &str, action: &str) -> ActionError {
    ActionError::Unsupported {
        item: item.into(),
        action: action.into(),
    }
}

fn row(transform: Transform, result: &Result<String, String>, paste_title: &str) -> ListItem {
    let item = ListItem::new(transform.id(), transform.title())
        .with_icon(Icon::Glyph {
            name: group_glyph(transform.group()).into(),
        })
        .with_keywords(transform.keywords().iter().copied());
    match result {
        Ok(text) => item
            .with_subtitle(one_line(text))
            .with_action(Action::new(PASTE, paste_title).with_shortcut("Enter"))
            .with_action(Action::new(COPY, "Copy Result").with_shortcut("mod+Enter"))
            .with_detail(ItemDetail {
                markdown: Some(code_block(&preview(text))),
                metadata: Vec::new(),
            }),
        Err(error) => item
            .with_subtitle(error.clone())
            .with_accessory(Accessory::Tag {
                text: "Not Applicable".into(),
            })
            .with_detail(ItemDetail {
                markdown: Some(format!(
                    "**{}** does not apply: {error}.",
                    transform.title()
                )),
                metadata: Vec::new(),
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fences_outlast_backticks_in_the_text() {
        assert_eq!(code_block("a"), "```text\na\n```");
        assert_eq!(code_block("x ```` y"), "`````text\nx ```` y\n`````");
    }

    #[test]
    fn subtitles_show_one_line() {
        assert_eq!(one_line("\n first \nsecond"), "first ⏎");
        assert_eq!(one_line(&"x".repeat(70)), format!("{}…", "x".repeat(60)));
    }
}
