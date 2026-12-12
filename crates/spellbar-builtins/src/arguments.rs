//! The `{argument}` placeholders of a template, answered in the search bar or in a form.
//! Snippets and quicklinks share this: up to [`InlineArgument::MAX_PER_COMMAND`] arguments
//! are asked inline next to the search field, more in an [`ArgumentsForm`].

use spellbar_core::protocol::{
    ActionSpec as Action, ArgumentKind, ArgumentSpec as InlineArgument, Dropdown, FormField,
    FormView, TextField, View,
};
use spellbar_core::{ActionContext, ActionError, DropdownOption, Outcome, ViewController};
use spellbar_placeholders::{ArgumentId, ArgumentSpec, Arguments};

const SUBMIT: &str = "submit";

/// The inline arguments for a template's arguments, or none when there are too many for the
/// search bar and a form asks for them instead.
pub(crate) fn inline_arguments(specs: &[ArgumentSpec]) -> Vec<InlineArgument> {
    if specs.len() > InlineArgument::MAX_PER_COMMAND {
        return Vec::new();
    }
    specs.iter().map(inline_argument).collect()
}

/// Whether the arguments must be asked in a form: there are more than the search bar holds
/// and none were answered there.
pub(crate) fn needs_form(specs: &[ArgumentSpec], values: &[String]) -> bool {
    specs.len() > InlineArgument::MAX_PER_COMMAND && values.is_empty()
}

/// How a template argument is asked for in the search bar.
fn inline_argument(spec: &ArgumentSpec) -> InlineArgument {
    let placeholder = argument_title(&spec.id);
    let mut argument = InlineArgument::text(placeholder.clone(), placeholder);
    if !spec.options.is_empty() {
        argument = argument.with_kind(ArgumentKind::Dropdown {
            options: spec
                .options
                .iter()
                .map(|option| DropdownOption::new(option.clone(), option.clone()))
                .collect(),
        });
    }
    if spec.default.is_some() {
        argument = argument.optional();
    }
    argument
}

/// What an argument is called where the user answers it.
pub(crate) fn argument_title(id: &ArgumentId) -> String {
    match id {
        ArgumentId::Named(name) => name.clone(),
        ArgumentId::Positional(number) => format!("Argument {number}"),
    }
}

/// The answers by position, as [`Arguments`]. Empty answers fall back to defaults.
pub(crate) fn answers(specs: &[ArgumentSpec], values: &[String]) -> Arguments {
    let mut arguments = Arguments::new();
    for (spec, value) in specs.iter().zip(values) {
        if !value.is_empty() {
            arguments.set(spec.id.clone(), value.clone());
        }
    }
    arguments
}

/// A form label for an argument name: `due-date` and `due_date` become `Due date`.
fn field_label(name: &str) -> String {
    let words = name.replace(['-', '_'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// What a form does with the answers.
type Submit = Box<dyn FnMut(Arguments) -> Result<Outcome, ActionError> + Send>;

/// Asks for a template's arguments, then hands the answers on.
pub struct ArgumentsForm {
    title: String,
    submit_title: String,
    specs: Vec<ArgumentSpec>,
    submit: Submit,
}

impl std::fmt::Debug for ArgumentsForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArgumentsForm")
            .field("title", &self.title)
            .field("specs", &self.specs)
            .finish_non_exhaustive()
    }
}

impl ArgumentsForm {
    /// A form titled `title` for `specs`, whose button `submit_title` calls `submit`.
    pub(crate) fn new(
        title: impl Into<String>,
        submit_title: impl Into<String>,
        specs: Vec<ArgumentSpec>,
        submit: impl FnMut(Arguments) -> Result<Outcome, ActionError> + Send + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            submit_title: submit_title.into(),
            specs,
            submit: Box::new(submit),
        }
    }

    fn field_id(index: usize) -> String {
        format!("argument-{index}")
    }
}

impl ViewController for ArgumentsForm {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        let fields = self
            .specs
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
        FormView::new(
            fields,
            vec![Action::new(SUBMIT, self.submit_title.clone()).with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SUBMIT {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let mut arguments = Arguments::new();
        if let Some(values) = &context.form {
            for (index, spec) in self.specs.iter().enumerate() {
                if let Some(value) = values
                    .text(&Self::field_id(index))
                    .filter(|v| !v.is_empty())
                {
                    arguments.set(spec.id.clone(), value.to_owned());
                }
            }
        }
        (self.submit)(arguments)
    }
}

#[cfg(test)]
mod tests {
    use spellbar_core::protocol::FormValues;
    use spellbar_core::{ActionOutcome, Outcome};
    use spellbar_placeholders::Template;

    use super::*;

    #[test]
    fn inline_arguments_follow_the_template() {
        let template = Template::parse(
            "{argument name=\"To\"} {argument name=\"Tone\" options=\"warm,dry\" default=\"warm\"} {argument}",
        );
        let specs = template.arguments();
        let inline = inline_arguments(&specs);
        assert_eq!(inline[0].name, "To");
        assert!(inline[0].required);
        assert!(!inline[1].required);
        assert!(matches!(inline[1].kind, ArgumentKind::Dropdown { .. }));
        assert_eq!(inline[2].name, "Argument 1");
        let arguments = answers(&specs, &["Ann".into(), String::new(), "x".into()]);
        assert_eq!(arguments.get(&ArgumentId::from("To")), Some("Ann"));
        assert_eq!(arguments.get(&ArgumentId::from("Tone")), None);
        assert_eq!(arguments.get(&ArgumentId::Positional(1)), Some("x"));
        assert!(!needs_form(&specs, &[]));
    }

    #[test]
    fn many_arguments_go_to_a_form() {
        let template = Template::parse(
            "{argument name=a}{argument name=b}{argument name=c}{argument name=d default=x}",
        );
        let specs = template.arguments();
        assert!(inline_arguments(&specs).is_empty());
        assert!(needs_form(&specs, &[]));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&seen);
        let mut form = ArgumentsForm::new("T", "Go", specs, move |arguments| {
            *sink.lock().expect("unpoisoned") = Some(arguments);
            Ok(ActionOutcome::Close.into())
        });
        let context = ActionContext {
            form: Some(
                FormValues::new()
                    .with("argument-0", "1")
                    .with("argument-1", "")
                    .with("argument-2", "3"),
            ),
            ..ActionContext::default()
        };
        assert!(matches!(
            form.perform("", SUBMIT, &context),
            Ok(Outcome::Action(ActionOutcome::Close))
        ));
        let arguments = seen.lock().expect("unpoisoned").take().expect("submitted");
        assert_eq!(arguments.get(&ArgumentId::from("a")), Some("1"));
        assert_eq!(arguments.get(&ArgumentId::from("b")), None);
        assert_eq!(arguments.get(&ArgumentId::from("c")), Some("3"));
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
