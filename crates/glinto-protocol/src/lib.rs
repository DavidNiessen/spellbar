//! Types that Glinto's search core, its UI and (later) its plugin host exchange.
//!
//! - [`ui`]: icons, accessories, actions and command arguments, shared by search results and
//!   views.
//! - [`view`]: the List, Grid and Detail screens a command pushes onto the bar.
//!
//! Everything here is plain data that serialises to camelCase JSON. With the `specta` feature
//! every type also derives `specta::Type`, so the UI gets generated TypeScript bindings.

pub mod ui;
pub mod view;

pub use ui::{
    Accessory, ActionSpec, ActionStyle, ArgumentKind, ArgumentSpec, DropdownOption, Icon,
};
pub use view::{
    DetailView, EmptyView, GridContent, GridItem, GridSection, GridView, ItemDetail, ListItem,
    ListSection, ListView, Metadata, SearchBar, SearchDropdown, TextRange, View,
};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn views_serialize_with_a_type_tag_and_camel_case() {
        let view = View::List(ListView {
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
        let grid = View::Grid(GridView {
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

        let detail = View::Detail(DetailView {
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
        assert_type::<super::ArgumentSpec>();
        assert_type::<super::ActionSpec>();
    }
}
