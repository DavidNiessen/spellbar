//! Checking the values a form view submits.
//!
//! The bar checks required fields before it submits, but the values come over IPC (and
//! later from plugins' views), so the [`ViewHost`](crate::ViewHost) checks them again
//! against the form it last rendered. Controllers can then rely on the shape of
//! [`ActionContext::form`](crate::ActionContext::form) and only check what is specific to
//! them.

use glinto_protocol::{FormErrors, FormField, FormValue, FormValues, FormView, Hotkey};

/// Shown for a value of the wrong kind, which only a faulty client sends.
const INVALID_VALUE: &str = "This value is not valid";
/// Shown for a dropdown value that is not one of its options.
const UNKNOWN_OPTION: &str = "Choose one of the options";

/// Checks the values submitted with `action_id` against `form`.
///
/// Returns one value per input field: the submitted one, or the field's default when the
/// client left it out. Values of unknown fields are dropped. The form's submit action also
/// needs every required field filled; its other actions get the values as they are, so that
/// an action such as "Delete" works on a half-filled form.
pub(crate) fn check(
    form: &FormView,
    submitted: Option<&FormValues>,
    action_id: &str,
) -> Result<FormValues, FormErrors> {
    let submit = form
        .submit_action()
        .is_some_and(|action| action.id == action_id);
    let mut values = FormValues::new();
    let mut errors = FormErrors::new();
    for field in form.inputs() {
        let (Some(id), Some(default)) = (field.id(), field.default_value()) else {
            continue;
        };
        let value = submitted
            .and_then(|values| values.get(id))
            .cloned()
            .unwrap_or(default);
        if let Some(message) = problem(field, &value, submit) {
            errors.push(id, message);
        }
        values.insert(id, value);
    }
    if errors.is_empty() {
        Ok(values)
    } else {
        Err(errors)
    }
}

/// What is wrong with the value of one field, if anything.
fn problem(field: &FormField, value: &FormValue, submit: bool) -> Option<String> {
    match (field, value) {
        (FormField::Checkbox(_), FormValue::Bool(_)) => None,
        (FormField::Checkbox(_), _) => Some(INVALID_VALUE.to_owned()),
        (_, FormValue::Text(text)) => {
            if submit && field.is_required() && text.trim().is_empty() {
                return Some(required_message(field.title()));
            }
            match field {
                FormField::Dropdown(dropdown) => {
                    let may_be_empty =
                        dropdown.placeholder.is_some() || dropdown.options().next().is_none();
                    let allowed = dropdown.has_option(text) || (text.is_empty() && may_be_empty);
                    (!allowed).then(|| UNKNOWN_OPTION.to_owned())
                }
                FormField::HotkeyField(_) if !text.is_empty() => {
                    text.parse::<Hotkey>().err().map(|error| error.to_string())
                }
                _ => None,
            }
        }
        _ => Some(INVALID_VALUE.to_owned()),
    }
}

/// The message for an empty required field. The bar words its own check the same way.
fn required_message(title: &str) -> String {
    if title.trim().is_empty() {
        "This field is required".to_owned()
    } else {
        format!("{title} is required")
    }
}

#[cfg(test)]
mod tests {
    use glinto_protocol::{
        ActionSpec, Checkbox, Dropdown, DropdownOption, HotkeyError, HotkeyField, TextArea,
        TextField,
    };

    use super::*;

    fn form() -> FormView {
        FormView::new(
            vec![
                TextField::new("name", "Name").required().text(),
                TextField::new("keyword", "Keyword")
                    .with_value("sig")
                    .text(),
                TextArea::new("text", "Snippet")
                    .required()
                    .monospace()
                    .into(),
                FormField::Separator,
                Checkbox::new("expand", "", "Expand while typing").into(),
                Dropdown::new(
                    "folder",
                    "Folder",
                    vec![
                        DropdownOption::new("mail", "Mail"),
                        DropdownOption::new("code", "Code"),
                    ],
                )
                .into(),
                Dropdown::new("tag", "Tag", vec![DropdownOption::new("work", "Work")])
                    .with_placeholder("None")
                    .into(),
            ],
            vec![
                ActionSpec::new("save", "Create Snippet"),
                ActionSpec::new("discard", "Discard"),
            ],
        )
    }

    #[test]
    fn missing_values_take_the_defaults_and_unknown_ones_are_dropped() {
        let submitted = FormValues::new()
            .with("name", "Signature")
            .with("text", "Best regards")
            .with("bogus", "x");
        let values = check(&form(), Some(&submitted), "save").expect("valid");
        assert_eq!(
            values,
            FormValues::new()
                .with("name", "Signature")
                .with("keyword", "sig")
                .with("text", "Best regards")
                .with("expand", false)
                .with("folder", "mail")
                .with("tag", "")
        );
    }

    #[test]
    fn submitting_needs_the_required_fields() {
        let submitted = FormValues::new().with("name", "  ");
        let errors = check(&form(), Some(&submitted), "save").expect_err("required");
        assert_eq!(errors.field("name"), Some("Name is required"));
        assert_eq!(errors.field("text"), Some("Snippet is required"));
        assert_eq!(errors.fields.len(), 2);
        assert_eq!(errors.message, None);

        // Other actions get the half-filled form.
        let values = check(&form(), None, "discard").expect("not a submission");
        assert_eq!(values.text("name"), Some(""));
    }

    #[test]
    fn values_must_fit_their_fields() {
        let submitted = FormValues::new()
            .with("name", true)
            .with("text", "x")
            .with("expand", "yes")
            .with("folder", "music")
            .with("tag", "");
        let errors = check(&form(), Some(&submitted), "discard").expect_err("invalid");
        assert_eq!(errors.field("name"), Some(INVALID_VALUE));
        assert_eq!(errors.field("expand"), Some(INVALID_VALUE));
        assert_eq!(errors.field("folder"), Some(UNKNOWN_OPTION));
        // A dropdown with a placeholder may stay empty; one without may not.
        assert_eq!(errors.field("tag"), None);
        let submitted = FormValues::new().with("folder", "");
        let errors = check(&form(), Some(&submitted), "discard").expect_err("empty");
        assert_eq!(errors.field("folder"), Some(UNKNOWN_OPTION));
    }

    #[test]
    fn hotkeys_must_parse() {
        let form = FormView::new(
            vec![HotkeyField::new("hotkey", "Hotkey").into()],
            vec![ActionSpec::new("save", "Save")],
        );
        let values = |text: &str| FormValues::new().with("hotkey", text);
        assert!(check(&form, Some(&values("")), "save").is_ok());
        assert!(check(&form, Some(&values("Ctrl+Alt+T")), "save").is_ok());
        let errors = check(&form, Some(&values("T")), "save").expect_err("no modifier");
        assert_eq!(
            errors.field("hotkey"),
            Some(HotkeyError::NeedsModifier.to_string().as_str())
        );
    }

    #[test]
    fn untitled_required_fields_get_a_generic_message() {
        let form = FormView::new(
            vec![TextField::new("q", "").required().text()],
            vec![ActionSpec::new("go", "Go")],
        );
        let errors = check(&form, None, "go").expect_err("required");
        assert_eq!(errors.field("q"), Some("This field is required"));
    }
}
