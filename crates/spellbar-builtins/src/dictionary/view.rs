//! The definition of a word, the words it may have been meant as, or the offer to download
//! the dictionary.

use std::fmt::Write as _;
use std::sync::Arc;

use spellbar_core::protocol::{
    ActionSpec as Action, DetailView, EmptyView, Icon, ListItem, ListSection, ListView, Metadata,
    SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::{Dictionary, Download, Lookup, pack};
use crate::format::format_bytes;

const COPY: &str = "copy";
const DOWNLOAD: &str = "download";
const DEFINE: &str = "define";

/// The definition of one word.
#[derive(Debug)]
pub struct DefinitionView {
    dictionary: Arc<Dictionary>,
    word: String,
    lookup: Option<Lookup>,
}

impl DefinitionView {
    /// The definition of `word` in `dictionary`.
    pub fn new(dictionary: Arc<Dictionary>, word: &str) -> Self {
        Self {
            dictionary,
            word: word.trim().to_owned(),
            lookup: None,
        }
    }

    fn lookup(&mut self) -> Lookup {
        // Looked up again while the dictionary downloads, so it shows once it is there.
        if self.lookup.is_none() || matches!(self.lookup, Some(Lookup::NoDictionary { .. })) {
            self.lookup = Some(self.dictionary.lookup(&self.word));
        }
        self.lookup.clone().unwrap_or(Lookup::NoDictionary {
            word: self.word.clone(),
        })
    }
}

/// Characters Markdown would read as formatting.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '#' | '<' | '>') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// The definition as Markdown.
pub(crate) fn markdown(lookup: &Lookup) -> String {
    match lookup {
        Lookup::System { word, text } => {
            let mut out = format!("# {}\n\n", escape(word));
            // The system's text separates headword, pronunciation and senses with bars.
            for part in text.split(" | ") {
                let _ = writeln!(out, "{}\n", escape(part.trim()));
            }
            out
        }
        Lookup::WordNet(definition) => {
            let mut out = format!("# {}\n", escape(&definition.word));
            let mut pos = None;
            let mut number = 0;
            for meaning in &definition.meanings {
                if pos != Some(meaning.pos) {
                    pos = Some(meaning.pos);
                    number = 0;
                    let _ = write!(out, "\n## {}\n\n", meaning.pos.name());
                }
                number += 1;
                // Each example and the synonyms go on lines of their own within the item: a
                // backslash at the end of a line breaks it in Markdown.
                let mut lines = vec![escape(&meaning.definition)];
                for example in &meaning.examples {
                    lines.push(format!("   *“{}”*", escape(example)));
                }
                if !meaning.synonyms.is_empty() {
                    lines.push(format!(
                        "   Synonyms: {}",
                        escape(&meaning.synonyms.join(", "))
                    ));
                }
                let _ = writeln!(out, "{number}. {}", lines.join("\\\n"));
            }
            out
        }
        Lookup::NotFound { word, .. } | Lookup::NoDictionary { word } => {
            format!("# {}\n", escape(word))
        }
    }
}

/// The definition as plain text, for the clipboard.
pub(crate) fn plain_text(lookup: &Lookup) -> String {
    match lookup {
        Lookup::System { text, .. } => text.clone(),
        Lookup::WordNet(definition) => {
            let mut out = definition.word.clone();
            for (at, meaning) in definition.meanings.iter().enumerate() {
                let _ = write!(
                    out,
                    "\n{}. ({}) {}",
                    at + 1,
                    meaning.pos.name(),
                    meaning.definition
                );
            }
            out
        }
        Lookup::NotFound { word, .. } | Lookup::NoDictionary { word } => word.clone(),
    }
}

impl ViewController for DefinitionView {
    fn title(&self) -> String {
        self.word.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        let lookup = self.lookup();
        match &lookup {
            Lookup::NotFound { word, suggestions } => ListView {
                search: SearchBar {
                    placeholder: Some("Did you mean…".into()),
                    filtering: true,
                    dropdown: None,
                },
                sections: if suggestions.is_empty() {
                    Vec::new()
                } else {
                    vec![ListSection {
                        title: Some("Did You Mean".into()),
                        items: suggestions
                            .iter()
                            .map(|suggestion| {
                                ListItem::new(suggestion.clone(), suggestion.clone())
                                    .with_icon(Icon::Glyph {
                                        name: "book".into(),
                                    })
                                    .with_action(
                                        Action::new(DEFINE, "Show Definition")
                                            .with_shortcut("Enter"),
                                    )
                            })
                            .collect(),
                    }]
                },
                empty: Some(EmptyView {
                    title: format!("No Definition for “{word}”"),
                    description: Some("Check the spelling, or try another word.".into()),
                    icon: Icon::Glyph {
                        name: "book".into(),
                    },
                }),
                show_detail: false,
                loading: false,
                selected: None,
                pagination: None,
            }
            .into(),
            Lookup::NoDictionary { word } => self.download_offer(word),
            Lookup::System { .. } | Lookup::WordNet(_) => {
                let source = if matches!(lookup, Lookup::System { .. }) {
                    "System Dictionary"
                } else {
                    pack::NAME
                };
                let mut metadata = vec![Metadata::Label {
                    title: "Source".into(),
                    text: source.into(),
                }];
                if let Lookup::WordNet(definition) = &lookup {
                    let mut synonyms: Vec<String> = Vec::new();
                    for meaning in &definition.meanings {
                        for synonym in &meaning.synonyms {
                            if !synonyms.contains(synonym) {
                                synonyms.push(synonym.clone());
                            }
                        }
                    }
                    metadata.push(licence());
                    if !synonyms.is_empty() {
                        synonyms.truncate(12);
                        metadata.insert(
                            0,
                            Metadata::Tags {
                                title: "Synonyms".into(),
                                tags: synonyms,
                            },
                        );
                    }
                }
                DetailView {
                    markdown: markdown(&lookup),
                    metadata,
                    actions: vec![Action::new(COPY, "Copy Definition").with_shortcut("Enter")],
                    loading: false,
                }
                .into()
            }
        }
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            COPY => Ok(ActionOutcome::CopyText {
                text: plain_text(&self.lookup()),
            }
            .into()),
            DOWNLOAD => {
                self.dictionary.download_in_background();
                Ok(Outcome::Refresh)
            }
            DEFINE => Ok(Outcome::Push(Box::new(Self::new(
                Arc::clone(&self.dictionary),
                item_id,
            )))),
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.dictionary.attach(notifier);
    }
}

impl DefinitionView {
    fn download_offer(&self, word: &str) -> View {
        let state = self.dictionary.download_state();
        let (status, loading) = match &state {
            Download::Idle => (String::new(), false),
            Download::Running(done, total) => (
                match total {
                    Some(total) if *total > 0 => format!(
                        "Downloading… {} of {}",
                        format_bytes(*done),
                        format_bytes(*total)
                    ),
                    _ => format!("Downloading… {}", format_bytes(*done)),
                },
                true,
            ),
            Download::Installing => ("Installing…".into(), true),
            Download::Failed(message) => (format!("The download failed: {message}"), false),
        };
        let mut markdown = format!(
            "# {}\n\nThis computer has no dictionary of its own. Spellbar can download {} ({}, \
             free under the CC BY 4.0 licence) once and then look words up without a \
             network connection.\n",
            escape(word),
            pack::NAME,
            format_bytes(pack::SIZE),
        );
        if !status.is_empty() {
            let _ = write!(markdown, "\n{}\n", escape(&status));
        }
        DetailView {
            markdown,
            metadata: vec![
                Metadata::Label {
                    title: "Dictionary".into(),
                    text: pack::NAME.into(),
                },
                licence(),
            ],
            actions: if loading {
                Vec::new()
            } else {
                vec![
                    Action::new(
                        DOWNLOAD,
                        format!("Download Dictionary ({})", format_bytes(pack::SIZE)),
                    )
                    .with_shortcut("Enter"),
                ]
            },
            loading,
        }
        .into()
    }
}

/// The downloaded dictionary's licence, which asks for credit wherever it is shown.
fn licence() -> Metadata {
    Metadata::Link {
        title: "Licence".into(),
        text: "CC BY 4.0".into(),
        url: "https://creativecommons.org/licenses/by/4.0/".into(),
    }
}
