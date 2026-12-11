//! Forms: creating and editing a snippet, and answering a snippet's arguments when there are
//! too many for the search bar.

use std::sync::Arc;

use glinto_core::protocol::{
    ActionSpec as Action, Dropdown, FormErrors, FormField, FormView, TextArea, TextField, View,
};
use glinto_core::{
    ActionContext, ActionError, ActionOutcome, DropdownOption, Outcome, ViewController,
};
use glinto_placeholders::{Arguments, Template};

use super::file::{EditError, SnippetFields};
use super::store::StoreError;
use super::{Snippet, Snippets, argument_title};

const SAVE: &str = "save";
const NAME: &str = "name";
const TEXT: &str = "text";
const KEYWORD: &str = "keyword";

/// Shown under the text field.
const PLACEHOLDER_HELP: &str = "Placeholders: {clipboard}, {selection}, {date}, {time}, \
{cursor}, {argument name=\"…\"}, {snippet name=\"…\"}, {uuid}, {random}. Add modifiers \
with |, such as {clipboard | trim}.";

#[derive(Debug, Clone)]
enum Mode {
    Create,
    Edit(String),
}

/// Creates or edits a snippet.
#[derive(Debug)]
pub struct SnippetForm {
    snippets: Arc<Snippets>,
    mode: Mode,
    initial: SnippetFields,
}

impl SnippetForm {
    /// An empty form for a new snippet.
    pub fn create(snippets: Arc<Snippets>) -> Self {
        Self {
            snippets,
            mode: Mode::Create,
            initial: SnippetFields {
                name: String::new(),
                keyword: String::new(),
                text: String::new(),
            },
        }
    }

    /// A form to change `snippet`.
    pub fn edit(snippets: Arc<Snippets>, snippet: &Snippet) -> Self {
        Self {
            snippets,
            mode: Mode::Edit(snippet.id.clone()),
            initial: fields_of(snippet),
        }
    }

    /// A form for a new snippet that starts as a copy of `snippet`, without its keyword.
    pub fn duplicate(snippets: Arc<Snippets>, snippet: &Snippet) -> Self {
        let mut initial = fields_of(snippet);
        initial.name = format!("{} Copy", snippet.name);
        initial.keyword = String::new();
        Self {
            snippets,
            mode: Mode::Create,
            initial,
        }
    }
}

fn fields_of(snippet: &Snippet) -> SnippetFields {
    SnippetFields {
        name: snippet.name.clone(),
        keyword: snippet.keyword.clone().unwrap_or_default(),
        text: snippet.text.clone(),
    }
}

impl ViewController for SnippetForm {
    fn title(&self) -> String {
        match self.mode {
            Mode::Create => "Create Snippet".into(),
            Mode::Edit(_) => "Edit Snippet".into(),
        }
    }

    fn render(&mut self, _query: &str) -> View {
        let submit = match self.mode {
            Mode::Create => "Create Snippet",
            Mode::Edit(_) => "Save Snippet",
        };
        FormView::new(
            vec![
                TextField::new(NAME, "Name")
                    .with_placeholder("Signature")
                    .with_value(self.initial.name.clone())
                    .required()
                    .text(),
                TextArea::new(TEXT, "Snippet")
                    .with_placeholder("Best regards,\n{argument name=\"Name\"}")
                    .with_value(self.initial.text.clone())
                    .with_info(PLACEHOLDER_HELP)
                    .required()
                    .monospace()
                    .into(),
                TextField::new(KEYWORD, "Keyword")
                    .with_placeholder(";sig")
                    .with_value(self.initial.keyword.clone())
                    .with_info("Type it in any app to insert the snippet.")
                    .text(),
            ],
            vec![Action::new(SAVE, submit).with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SAVE {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let values = context
            .form
            .as_ref()
            .ok_or_else(|| ActionError::Failed("The form sent no values".into()))?;
        let fields = SnippetFields {
            name: values.text(NAME).unwrap_or_default().to_owned(),
            keyword: values.text(KEYWORD).unwrap_or_default().to_owned(),
            text: values.text(TEXT).unwrap_or_default().to_owned(),
        };
        // Keep what was typed if the view renders again, for example after an error.
        self.initial = fields.clone();
        if let Some(errors) = template_errors(&fields.text) {
            return Ok(ActionOutcome::Invalid { errors }.into());
        }
        let store = self.snippets.store();
        let saved = match &self.mode {
            Mode::Create => store.add(&fields),
            Mode::Edit(id) => store.update(id, &fields),
        };
        match saved {
            Ok(snippet) => Ok(match self.mode {
                Mode::Create => ActionOutcome::Hud {
                    message: format!("Created “{}”", snippet.name),
                },
                Mode::Edit(_) => ActionOutcome::Pop,
            }
            .into()),
            Err(StoreError::Edit(EditError::Field(field, message))) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_field(field, message),
            }
            .into()),
            Err(error) => Ok(ActionOutcome::Invalid {
                errors: FormErrors::new().with_message(error.to_string()),
            }
            .into()),
        }
    }
}

/// Errors in the placeholders of a snippet's text, for the form.
fn template_errors(text: &str) -> Option<FormErrors> {
    let template = Template::parse(text);
    let messages: Vec<String> = template
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.severity == glinto_placeholders::Severity::Error)
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    (!messages.is_empty()).then(|| FormErrors::new().with_field(TEXT, messages.join("; ")))
}

/// What happens with a snippet once its arguments are answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// Paste it into the frontmost application.
    Paste,
    /// Put it on the clipboard.
    Copy,
}

/// Asks for a snippet's arguments, then pastes or copies it.
#[derive(Debug)]
pub struct ArgumentsForm {
    snippets: Arc<Snippets>,
    snippet: Snippet,
    delivery: Delivery,
}

impl ArgumentsForm {
    pub(crate) fn new(snippets: Arc<Snippets>, snippet: Snippet, delivery: Delivery) -> Self {
        Self {
            snippets,
            snippet,
            delivery,
        }
    }

    fn field_id(index: usize) -> String {
        format!("argument-{index}")
    }
}

impl ViewController for ArgumentsForm {
    fn title(&self) -> String {
        self.snippet.name.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        let specs = self
            .snippets
            .template(&self.snippet)
            .map(|template| template.arguments())
            .unwrap_or_default();
        let fields = specs
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let title = field_label(&argument_title(&spec.id));
                let id = Self::field_id(index);
                if spec.options.is_empty() {
                    let field = TextField::new(id, title)
                        .with_value(spec.default.clone().unwrap_or_default());
                    if spec.default.is_some() {
                        field
                    } else {
                        field.required()
                    }
                    .text()
                } else {
                    let options = spec
                        .options
                        .iter()
                        .map(|option| DropdownOption::new(option.clone(), option.clone()))
                        .collect();
                    let mut dropdown = Dropdown::new(id, title, options);
                    if let Some(default) = &spec.default {
                        dropdown = dropdown.with_value(default.clone());
                    }
                    FormField::from(dropdown)
                }
            })
            .collect();
        let submit = match self.delivery {
            Delivery::Paste => "Paste Snippet",
            Delivery::Copy => "Copy Snippet",
        };
        FormView::new(
            fields,
            vec![Action::new(SAVE, submit).with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SAVE {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let template = self
            .snippets
            .template(&self.snippet)
            .map_err(ActionError::Failed)?;
        let specs = template.arguments();
        let mut arguments = Arguments::new();
        if let Some(values) = &context.form {
            for (index, spec) in specs.iter().enumerate() {
                if let Some(value) = values
                    .text(&Self::field_id(index))
                    .filter(|v| !v.is_empty())
                {
                    arguments.set(spec.id.clone(), value.to_owned());
                }
            }
        }
        match self.delivery {
            Delivery::Paste => {
                self.snippets.insert(template, arguments)?;
                Ok(ActionOutcome::Close.into())
            }
            Delivery::Copy => Ok(self.snippets.copy(template, arguments)?.into()),
        }
    }
}

/// A form label for an argument name: `due-date` and `due_date` become `Due date`.
fn field_label(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use glinto_core::protocol::FormValues;
    use glinto_core::{ActionContext, ActionOutcome, Outcome, ViewController};

    use super::{SAVE, SnippetForm, field_label};
    use crate::snippets::testing::{FakeHost, snippets_with};

    fn submit(form: &mut SnippetForm, name: &str, keyword: &str, text: &str) -> ActionOutcome {
        let context = ActionContext {
            form: Some(
                FormValues::new()
                    .with("name", name)
                    .with("keyword", keyword)
                    .with("text", text),
            ),
            ..ActionContext::default()
        };
        match form
            .perform("", SAVE, &context)
            .expect("the form saves or explains")
        {
            Outcome::Action(outcome) => outcome,
            _ => panic!("forms answer with an action outcome"),
        }
    }

    #[test]
    fn creating_and_editing() {
        let (snippets, _host, _dir) =
            snippets_with("form", FakeHost::default(), &[("Sig", ";sig", "Bye")]);
        let mut create = SnippetForm::create(std::sync::Arc::clone(&snippets));
        let ActionOutcome::Invalid { errors } = submit(&mut create, "Addr", ";sig", "Street")
        else {
            panic!("a taken keyword is refused");
        };
        assert_eq!(errors.fields[0].field, "keyword");
        let ActionOutcome::Invalid { errors } = submit(&mut create, "Addr", "", "{date format=%Y}")
        else {
            panic!("a broken placeholder is refused");
        };
        assert_eq!(errors.fields[0].field, "text");
        assert!(matches!(
            submit(&mut create, "Addr", ";addr", "Street"),
            ActionOutcome::Hud { .. }
        ));
        let created = snippets.store().find("Addr").expect("saved");
        assert_eq!(created.keyword.as_deref(), Some(";addr"));

        let mut edit = SnippetForm::edit(std::sync::Arc::clone(&snippets), &created);
        assert!(matches!(
            submit(&mut edit, "Address", ";addr", "Main Street"),
            ActionOutcome::Pop
        ));
        let edited = snippets.store().get(&created.id).expect("same id");
        assert_eq!(
            (edited.name.as_str(), edited.text.as_str()),
            ("Address", "Main Street")
        );
    }

    #[test]
    fn labels_read_like_titles() {
        assert_eq!(field_label("person"), "Person");
        assert_eq!(field_label("due-date"), "Due date");
        assert_eq!(field_label("ünit_size"), "Ünit size");
        assert_eq!(field_label("Argument 2"), "Argument 2");
        assert_eq!(field_label(""), "");
    }
}
