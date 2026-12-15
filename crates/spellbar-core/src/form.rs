//! Checking the values a form view submits.
//!
//! The bar checks required fields before it submits, but the values come over IPC (and
//! later from plugins' views), so the [`ViewHost`](crate::ViewHost) checks them again
//! against the form it last rendered. Controllers can then rely on the shape of
//! [`ActionContext::form`](crate::ActionContext::form) and only check what is specific to
//! them.

use std::path::{Component, Path};

use spellbar_protocol::{DateKind, FormErrors, FormField, FormValue, FormValues, FormView, Hotkey};

/// Shown for a value of the wrong kind, which only a faulty client sends.
const INVALID_VALUE: &str = "This value is not valid";
/// Shown for a dropdown value that is not one of its options.
const UNKNOWN_OPTION: &str = "Choose one of the options";
/// Shown for a tag that is not one of the options.
const UNKNOWN_TAG: &str = "Choose tags from the list";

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
        (FormField::TagPicker(picker), FormValue::List(tags)) => {
            if submit && picker.required && tags.is_empty() {
                return Some(required_message(&picker.title));
            }
            let unknown = tags.iter().any(|tag| !picker.has_option(tag));
            let repeated = tags
                .iter()
                .enumerate()
                .any(|(index, tag)| tags[..index].contains(tag));
            (unknown || repeated).then(|| UNKNOWN_TAG.to_owned())
        }
        (FormField::FilePicker(picker), FormValue::List(paths)) => {
            if submit && picker.required && paths.is_empty() {
                return Some(required_message(&picker.title));
            }
            if paths.len() > 1 && !picker.multiple {
                return Some("Choose one only".to_owned());
            }
            paths
                .iter()
                .any(|path| !is_plain_absolute(path))
                .then(|| "Choose files with the file picker".to_owned())
        }
        (field, FormValue::Text(text))
            if !matches!(
                field,
                FormField::Checkbox(_) | FormField::TagPicker(_) | FormField::FilePicker(_)
            ) =>
        {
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
                FormField::DatePicker(picker) if !text.is_empty() => (!is_date(text, picker.kind))
                    .then(|| match picker.kind {
                        DateKind::Date => "Enter a date such as 2026-12-24".to_owned(),
                        DateKind::DateTime => {
                            "Enter a date and time such as 2026-12-24T18:30".to_owned()
                        }
                    }),
                _ => None,
            }
        }
        _ => Some(INVALID_VALUE.to_owned()),
    }
}

/// An absolute path without `..`.
fn is_plain_absolute(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute()
        && !path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
}

/// `YYYY-MM-DD` for a date, `YYYY-MM-DDTHH:MM` for a date and time, with a day that exists.
fn is_date(text: &str, kind: DateKind) -> bool {
    let (date, time) = match (kind, text.split_once('T')) {
        (DateKind::Date, None) => (text, None),
        (DateKind::DateTime, Some((date, time))) => (date, Some(time)),
        _ => return false,
    };
    let number = |part: &str, digits: usize| -> Option<u32> {
        (part.len() == digits && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let mut parts = date.split('-');
    let (Some(year), Some(month), Some(day), None) = (
        parts.next().and_then(|p| number(p, 4)),
        parts.next().and_then(|p| number(p, 2)),
        parts.next().and_then(|p| number(p, 2)),
        parts.next(),
    ) else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    if !(1..=days).contains(&day) {
        return false;
    }
    time.is_none_or(|time| {
        let Some((hours, minutes)) = time.split_once(':') else {
            return false;
        };
        number(hours, 2).is_some_and(|h| h < 24) && number(minutes, 2).is_some_and(|m| m < 60)
    })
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
    use spellbar_protocol::{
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
    #[test]
    fn pickers_take_lists_and_dates() {
        use spellbar_protocol::{DatePicker, FilePicker, TagPicker};
        let form = FormView::new(
            vec![
                DatePicker::new("day", "Day", DateKind::Date)
                    .required()
                    .into(),
                DatePicker::new("at", "At", DateKind::DateTime).into(),
                TagPicker::new(
                    "tags",
                    "Tags",
                    vec![DropdownOption::new("a", "A"), DropdownOption::new("b", "B")],
                )
                .into(),
                FilePicker::new("file", "File").required().into(),
            ],
            vec![ActionSpec::new("save", "Save")],
        );
        // Absolute where the tests run: Windows paths start with a drive.
        let file = if cfg!(windows) {
            r"C:\Users\ada\notes.md"
        } else {
            "/home/ada/notes.md"
        };
        let good = FormValues::new()
            .with("day", "2028-02-29")
            .with("at", "2026-12-24T18:30")
            .with("tags", vec!["b".to_owned(), "a".to_owned()])
            .with("file", vec![file.to_owned()]);
        let values = check(&form, Some(&good), "save").expect("valid");
        assert_eq!(
            values.list("tags"),
            Some(&["b".to_owned(), "a".to_owned()][..])
        );

        let bad = FormValues::new()
            .with("day", "2026-02-29")
            .with("at", "2026-12-24")
            .with("tags", vec!["a".to_owned(), "a".to_owned()])
            .with("file", vec!["/a".to_owned(), "/b".to_owned()]);
        let errors = check(&form, Some(&bad), "save").expect_err("invalid");
        assert_eq!(errors.field("day"), Some("Enter a date such as 2026-12-24"));
        assert_eq!(
            errors.field("at"),
            Some("Enter a date and time such as 2026-12-24T18:30")
        );
        assert_eq!(errors.field("tags"), Some(UNKNOWN_TAG));
        assert_eq!(errors.field("file"), Some("Choose one only"));

        let empty = check(&form, None, "save").expect_err("required");
        assert_eq!(empty.field("day"), Some("Day is required"));
        assert_eq!(empty.field("file"), Some("File is required"));
        assert_eq!(empty.field("tags"), None);
        let relative = FormValues::new()
            .with("day", "2026-01-31")
            .with("file", vec!["../secret".to_owned()]);
        assert_eq!(
            check(&form, Some(&relative), "save")
                .expect_err("relative")
                .field("file"),
            Some("Choose files with the file picker")
        );
        let wrong_kind = FormValues::new().with("tags", "a");
        assert_eq!(
            check(&form, Some(&wrong_kind), "other")
                .expect_err("kind")
                .field("tags"),
            Some(INVALID_VALUE)
        );
        assert!(!is_date("2026-13-01", DateKind::Date));
        assert!(!is_date("2026-12-24T24:00", DateKind::DateTime));
        assert!(is_date("2000-02-29", DateKind::Date));
        assert!(!is_date("1900-02-29", DateKind::Date));
    }
}
