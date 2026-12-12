//! Types that Spellbar's search core, its UI and (later) its plugin host exchange.
//!
//! - [`ui`]: icons, accessories, actions and command arguments, shared by search results and
//!   views.
//! - [`view`]: the List, Grid, Detail and Form screens a command pushes onto the bar.
//! - [`form`]: the fields of a Form view, the values it submits and the errors a command
//!   answers with.
//! - [`hotkey`]: key chords for global hotkeys, as a hotkey recorder field records them.
//! - [`widget`]: the templates widgets render in the bar's widget row, on the desktop and in
//!   the dock, and the catalogue and placements of widgets.
//!
//! Everything here is plain data that serialises to camelCase JSON. With the `specta` feature
//! every type also derives `specta::Type`, so the UI gets generated TypeScript bindings.

pub mod form;
pub mod hotkey;
pub mod ui;
pub mod view;
pub mod widget;

pub use form::{
    Checkbox, DateKind, DatePicker, Dropdown, DropdownSection, FieldError, FilePicker, FormErrors,
    FormField, FormValue, FormValues, FormView, HotkeyField, TagPicker, TextArea, TextField,
};
pub use hotkey::{Hotkey, HotkeyError};
pub use ui::{
    Accessory, ActionSpec, ActionStyle, ArgumentKind, ArgumentSpec, DropdownOption, Icon,
};
pub use view::{
    DetailView, EmptyView, GridContent, GridItem, GridSection, GridView, ItemDetail, ListItem,
    ListSection, ListView, Metadata, Pagination, SearchBar, SearchDropdown, TextRange, View,
};
pub use widget::{WidgetBody, WidgetContent, WidgetInfo, WidgetPlacement, WidgetSize};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn views_serialize_with_a_type_tag_and_camel_case() {
        let view = View::from(ListView {
            search: SearchBar {
                placeholder: Some("Search emoji".into()),
                filtering: true,
                dropdown: None,
            },
            sections: vec![ListSection {
                title: Some("Smileys".into()),
                items: vec![
                    ListItem::new("grin", "Grinning Face")
                        .with_icon(Icon::Emoji {
                            emoji: "😀".into()
                        })
                        .with_action(ActionSpec::new("paste", "Paste").with_shortcut("Enter")),
                ],
            }],
            show_detail: true,
            ..ListView::default()
        });
        let value = serde_json::to_value(&view).expect("serialize");
        assert_eq!(value["type"], "list");
        assert_eq!(value["search"]["filtering"], true);
        assert_eq!(value["showDetail"], true);
        let item = &value["sections"][0]["items"][0];
        assert_eq!(item["icon"], json!({ "type": "emoji", "emoji": "😀" }));
        assert_eq!(item["matchRanges"], json!([]));
        assert_eq!(item["actions"][0]["shortcut"], "Enter");
        let back: View = serde_json::from_value(value).expect("deserialize");
        assert_eq!(back, view);
    }

    #[test]
    fn grid_and_detail_round_trip() {
        let grid = View::from(GridView {
            columns: 8,
            sections: vec![GridSection {
                title: None,
                items: vec![GridItem {
                    id: "red".into(),
                    content: GridContent::Color {
                        color: "#ff0000".into(),
                    },
                    title: "Red".into(),
                    subtitle: None,
                    keywords: vec![],
                    actions: vec![],
                }],
            }],
            ..GridView::default()
        });
        let value = serde_json::to_value(&grid).expect("serialize");
        assert_eq!(value["sections"][0]["items"][0]["content"]["type"], "color");
        assert_eq!(
            serde_json::from_value::<View>(value).expect("deserialize"),
            grid
        );

        let detail = View::from(DetailView {
            markdown: "# Hello".into(),
            metadata: vec![
                Metadata::Label {
                    title: "Size".into(),
                    text: "2 KB".into(),
                },
                Metadata::Separator,
            ],
            ..DetailView::default()
        });
        let value = serde_json::to_value(&detail).expect("serialize");
        assert_eq!(value["metadata"][1], json!({ "type": "separator" }));
        assert!(detail.search().is_none());
    }

    fn snippet_form() -> FormView {
        FormView::new(
            vec![
                TextField::new("name", "Name")
                    .with_placeholder("Signature")
                    .required()
                    .text(),
                TextField::new("token", "Token").password(),
                TextArea::new("text", "Snippet")
                    .with_value("Best regards")
                    .monospace()
                    .required()
                    .into(),
                FormField::Separator,
                Checkbox::new("expand", "Options", "Expand while typing")
                    .checked(true)
                    .into(),
                Dropdown::new("folder", "Folder", vec![])
                    .with_sections(vec![DropdownSection {
                        title: Some("Personal".into()),
                        options: vec![
                            DropdownOption::new("mail", "Mail"),
                            DropdownOption::new("code", "Code"),
                        ],
                    }])
                    .with_info("Where the snippet is listed")
                    .into(),
                FormField::Description {
                    title: None,
                    text: "Snippets expand anywhere.".into(),
                },
            ],
            vec![ActionSpec::new("save", "Create Snippet")],
        )
        .with_description("Text you use often, one keyword away.")
    }

    #[test]
    fn forms_round_trip_with_tagged_fields() {
        let form = View::from(snippet_form());
        let value = serde_json::to_value(&form).expect("serialize");
        assert_eq!(value["type"], "form");
        assert_eq!(
            value["description"],
            "Text you use often, one keyword away."
        );
        let fields = &value["fields"];
        assert_eq!(
            fields[0],
            json!({
                "type": "textField",
                "id": "name",
                "title": "Name",
                "placeholder": "Signature",
                "info": null,
                "defaultValue": "",
                "required": true,
            })
        );
        assert_eq!(fields[1]["type"], "passwordField");
        assert_eq!(fields[2]["monospace"], true);
        assert_eq!(fields[3], json!({ "type": "separator" }));
        assert_eq!(fields[4]["label"], "Expand while typing");
        assert_eq!(fields[4]["defaultValue"], true);
        assert_eq!(fields[5]["sections"][0]["options"][1]["value"], "code");
        assert_eq!(
            fields[6],
            json!({ "type": "description", "title": null, "text": "Snippets expand anywhere." })
        );
        assert!(form.search().is_none());
        assert_eq!(
            serde_json::from_value::<View>(value).expect("deserialize"),
            form
        );
    }

    #[test]
    fn form_fields_know_their_ids_and_defaults() {
        let form = snippet_form();
        let ids: Vec<_> = form.inputs().filter_map(FormField::id).collect();
        assert_eq!(ids, ["name", "token", "text", "expand", "folder"]);
        assert_eq!(form.submit_action().map(|a| a.id.as_str()), Some("save"));
        let defaults: Vec<_> = form.inputs().filter_map(FormField::default_value).collect();
        assert_eq!(
            defaults,
            [
                FormValue::from(""),
                FormValue::from(""),
                FormValue::from("Best regards"),
                FormValue::from(true),
                FormValue::from("mail"),
            ]
        );
        assert!(form.fields[0].is_required());
        assert!(!form.fields[4].is_required());
    }

    #[test]
    fn dropdowns_start_with_a_known_option_or_the_placeholder() {
        let options = vec![DropdownOption::new("a", "A"), DropdownOption::new("b", "B")];
        let dropdown = Dropdown::new("pick", "Pick", options);
        assert_eq!(dropdown.initial_value(), "a");
        assert_eq!(dropdown.clone().with_value("b").initial_value(), "b");
        assert_eq!(dropdown.clone().with_value("zzz").initial_value(), "a");
        let empty = dropdown.with_placeholder("Choose…");
        assert_eq!(empty.initial_value(), "");
        assert_eq!(empty.clone().with_value("b").initial_value(), "b");
        assert!(empty.has_option("b") && !empty.has_option(""));
    }

    #[test]
    fn form_values_are_plain_json() {
        let values = FormValues::new()
            .with("name", "Signature")
            .with("expand", true);
        let value = serde_json::to_value(&values).expect("serialize");
        assert_eq!(value, json!({ "expand": true, "name": "Signature" }));
        let back: FormValues = serde_json::from_value(value).expect("deserialize");
        assert_eq!(back.text("name"), Some("Signature"));
        assert_eq!(back.bool("expand"), Some(true));
        assert_eq!(back.text("expand"), None);
        assert_eq!(back.len(), 2);
        assert!(serde_json::from_value::<FormValues>(json!({ "n": 1 })).is_err());

        let errors = FormErrors::new()
            .with_message("Could not save")
            .with_field("keyword", "Keywords can't contain spaces");
        let value = serde_json::to_value(&errors).expect("serialize");
        assert_eq!(
            value,
            json!({
                "message": "Could not save",
                "fields": [{ "field": "keyword", "message": "Keywords can't contain spaces" }],
            })
        );
        assert_eq!(
            errors.field("keyword"),
            Some("Keywords can't contain spaces")
        );
        assert!(!errors.is_empty() && FormErrors::new().is_empty());
    }

    #[test]
    fn pickers_serialize_and_take_list_values() {
        let form = FormView::new(
            vec![
                DatePicker::new("due", "Due", DateKind::DateTime)
                    .with_value("2026-12-24T18:00")
                    .into(),
                TagPicker::new(
                    "labels",
                    "Labels",
                    vec![
                        DropdownOption::new("bug", "Bug"),
                        DropdownOption::new("ui", "UI"),
                    ],
                )
                .with_value(vec!["ui".into()])
                .into(),
                FilePicker::new("files", "Files").multiple().into(),
            ],
            vec![ActionSpec::new("save", "Save")],
        );
        let value = serde_json::to_value(View::from(form.clone())).expect("serialize");
        assert_eq!(value["fields"][0]["type"], "datePicker");
        assert_eq!(value["fields"][0]["kind"], "dateTime");
        assert_eq!(value["fields"][1]["defaultValue"], json!(["ui"]));
        assert_eq!(value["fields"][2]["multiple"], true);
        let defaults: Vec<_> = form.inputs().filter_map(FormField::default_value).collect();
        assert_eq!(
            defaults,
            [
                FormValue::from("2026-12-24T18:00"),
                FormValue::from(vec!["ui".to_owned()]),
                FormValue::List(Vec::new()),
            ]
        );
        let values: FormValues =
            serde_json::from_value(json!({ "labels": ["bug"], "due": "" })).expect("values");
        assert_eq!(values.list("labels"), Some(&["bug".to_owned()][..]));
        assert_eq!(values.text("labels"), None);
        assert_eq!(values.list("due"), None);
    }

    #[test]
    fn lists_say_whether_they_have_more_pages() {
        let list = View::from(ListView {
            pagination: Some(Pagination { has_more: true }),
            ..ListView::default()
        });
        let value = serde_json::to_value(&list).expect("serialize");
        assert_eq!(value["pagination"], json!({ "hasMore": true }));
        // Views from before pagination still read.
        let mut old = value.clone();
        old.as_object_mut().expect("object").remove("pagination");
        let View::List(read) = serde_json::from_value::<View>(old).expect("deserialize") else {
            panic!("list")
        };
        assert_eq!(read.pagination, None);
    }

    #[test]
    fn arguments_serialize_their_kind() {
        let argument =
            ArgumentSpec::text("query", "Search for").with_kind(ArgumentKind::Dropdown {
                options: vec![DropdownOption::new("web", "Web")],
            });
        let value = serde_json::to_value(&argument).expect("serialize");
        assert_eq!(value["kind"]["type"], "dropdown");
        assert_eq!(value["kind"]["options"][0]["value"], "web");
        assert_eq!(value["required"], true);
        assert!(!ArgumentSpec::text("a", "b").optional().required);
    }
}

#[cfg(all(test, feature = "specta"))]
mod specta_tests {
    fn assert_type<T: specta::Type>() {}

    #[test]
    fn every_type_has_a_typescript_type() {
        assert_type::<super::View>();
        assert_type::<super::FormValues>();
        assert_type::<super::FormErrors>();
        assert_type::<super::ArgumentSpec>();
        assert_type::<super::ActionSpec>();
    }
}
