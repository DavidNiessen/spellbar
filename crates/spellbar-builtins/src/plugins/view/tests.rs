use serde_json::json;

use super::*;

#[expect(clippy::needless_pass_by_value, reason = "builds JSON literals")]
fn el(kind: &str, props: Value, children: Vec<Value>) -> Value {
    json!({ "type": kind, "props": props, "children": children })
}

fn slot(name: &str, children: Vec<Value>) -> Value {
    el("slot", json!({ "name": name }), children)
}

fn panel(actions: Vec<Value>) -> Value {
    slot("actions", vec![el("action-panel", json!({}), actions)])
}

fn parse(value: &Value) -> Result<PluginView> {
    parse_view(value, Path::new("/nonexistent/plugin"))
}

#[test]
#[expect(clippy::too_many_lines, reason = "one tree with every element")]
fn a_list_with_sections_detail_dropdown_and_actions() {
    let tree = el(
        "list",
        json!({ "navigationTitle": "Fruit", "searchBarPlaceholder": "Search", "isShowingDetail": true,
                "onSearchTextChange": 7, "onSelectionChange": 8, "hasMore": true, "onLoadMore": 10 }),
        vec![
            slot(
                "searchBarAccessory",
                vec![el(
                    "search-dropdown",
                    json!({ "tooltip": "Kind", "value": "b", "onChange": 9 }),
                    vec![
                        el(
                            "dropdown-item",
                            json!({ "value": "a", "title": "A" }),
                            vec![],
                        ),
                        el(
                            "dropdown-section",
                            json!({ "title": "More" }),
                            vec![el(
                                "dropdown-item",
                                json!({ "value": "b", "title": "B" }),
                                vec![],
                            )],
                        ),
                    ],
                )],
            ),
            el(
                "list-section",
                json!({ "title": "Red" }),
                vec![el(
                    "list-item",
                    json!({ "id": "apple", "title": "Apple", "icon": "🍎",
                            "accessories": [{ "tag": "new" }, { "text": "3" }] }),
                    vec![
                        panel(vec![
                            el(
                                "action",
                                json!({ "kind": "custom", "title": "Eat", "onAction": 4, "shortcut": "mod+e" }),
                                vec![],
                            ),
                            el(
                                "action-panel-section",
                                json!({}),
                                vec![
                                    el(
                                        "action",
                                        json!({ "kind": "copy", "title": "Copy", "content": "apple" }),
                                        vec![],
                                    ),
                                    el(
                                        "action",
                                        json!({ "kind": "openUrl", "title": "Wiki", "url": "https://example.com", "style": "destructive" }),
                                        vec![],
                                    ),
                                ],
                            ),
                        ]),
                        slot(
                            "detail",
                            vec![el(
                                "list-item-detail",
                                json!({ "markdown": "# Apple" }),
                                vec![slot(
                                    "metadata",
                                    vec![el(
                                        "metadata",
                                        json!({}),
                                        vec![
                                            el(
                                                "metadata-label",
                                                json!({ "title": "Color", "text": "Red" }),
                                                vec![],
                                            ),
                                            el(
                                                "metadata-tag-list",
                                                json!({ "title": "Tags" }),
                                                vec![el(
                                                    "metadata-tag",
                                                    json!({ "text": "sweet" }),
                                                    vec![],
                                                )],
                                            ),
                                            el("metadata-separator", json!({}), vec![]),
                                            el(
                                                "metadata-link",
                                                json!({ "title": "More", "text": "wiki", "url": "https://example.com" }),
                                                vec![],
                                            ),
                                        ],
                                    )],
                                )],
                            )],
                        ),
                    ],
                )],
            ),
            el("list-item", json!({ "title": "Loose" }), vec![]),
            el("empty-view", json!({ "title": "Nothing" }), vec![]),
        ],
    );
    let parsed = parse(&tree).expect("valid");
    assert_eq!(parsed.title.as_deref(), Some("Fruit"));
    assert_eq!(
        parsed.callbacks,
        Callbacks {
            search_text: Some(7),
            selection: Some(8),
            dropdown: Some(9),
            load_more: Some(10),
        }
    );
    let View::List(list) = &parsed.view else {
        panic!("a list")
    };
    assert_eq!(list.pagination, Some(Pagination { has_more: true }));
    assert!(
        !list.search.filtering,
        "a list that searches itself does not filter"
    );
    let dropdown = list.search.dropdown.as_ref().expect("dropdown");
    assert_eq!(dropdown.value, "b");
    assert_eq!(dropdown.options.len(), 2);
    assert_eq!(list.sections.len(), 2);
    let apple = &list.sections[0].items[0];
    assert_eq!(
        apple.accessories,
        [
            Accessory::Tag { text: "new".into() },
            Accessory::Text { text: "3".into() }
        ]
    );
    let ids: Vec<&str> = apple.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["h4", "a1", "a2"]);
    assert_eq!(apple.actions[0].shortcut.as_deref(), Some("mod+e"));
    let detail = apple.detail.as_ref().expect("detail");
    assert_eq!(detail.metadata.len(), 4);
    assert_eq!(
        parsed.actions[&("apple".into(), "h4".into())],
        RowAction::Handler(4)
    );
    assert_eq!(
        parsed.actions[&("apple".into(), "a1".into())],
        RowAction::Copy("apple".into())
    );
    assert_eq!(list.sections[1].items[0].id, "row-1");
    assert_eq!(
        list.empty.as_ref().map(|e| e.title.as_str()),
        Some("Nothing")
    );
}

#[test]
fn forms_details_and_grids() {
    let form = el(
        "form",
        json!({ "description": "New" }),
        vec![
            panel(vec![el(
                "action",
                json!({ "kind": "submit", "title": "Create", "onAction": 2 }),
                vec![],
            )]),
            el(
                "text-field",
                json!({ "id": "title", "title": "Title", "required": true }),
                vec![],
            ),
            el(
                "password-field",
                json!({ "id": "token", "title": "Token" }),
                vec![],
            ),
            el(
                "text-area",
                json!({ "id": "body", "title": "Body", "monospace": true }),
                vec![],
            ),
            el(
                "checkbox",
                json!({ "id": "done", "label": "Done", "defaultValue": true }),
                vec![],
            ),
            el(
                "dropdown",
                json!({ "id": "kind", "title": "Kind", "defaultValue": "b" }),
                vec![
                    el(
                        "dropdown-item",
                        json!({ "value": "a", "title": "A" }),
                        vec![],
                    ),
                    el(
                        "dropdown-item",
                        json!({ "value": "b", "title": "B" }),
                        vec![],
                    ),
                ],
            ),
            el("description", json!({ "text": "Hint" }), vec![]),
            el("separator", json!({}), vec![]),
        ],
    );
    let parsed = parse(&form).expect("valid form");
    let View::Form(form) = &parsed.view else {
        panic!("a form")
    };
    assert_eq!(form.fields.len(), 7);
    assert_eq!(form.submit_action().map(|a| a.id.as_str()), Some("h2"));
    assert_eq!(
        parsed.actions[&(String::new(), "h2".into())],
        RowAction::Handler(2)
    );

    let detail = parse(&el(
        "detail",
        json!({ "markdown": "# Hi", "isLoading": true }),
        vec![],
    ))
    .expect("detail");
    assert!(matches!(detail.view, View::Detail(ref d) if d.loading && d.markdown == "# Hi"));

    let grid = parse(&el(
        "grid",
        json!({ "columns": 4 }),
        vec![
            el(
                "grid-item",
                json!({ "title": "Red", "content": { "color": "#ff0000" } }),
                vec![],
            ),
            el(
                "grid-item",
                json!({ "title": "Smile", "content": "🙂" }),
                vec![],
            ),
        ],
    ))
    .expect("grid");
    let View::Grid(grid) = &grid.view else {
        panic!("a grid")
    };
    assert_eq!(grid.columns, 4);
    assert!(grid.search.filtering);
    assert_eq!(grid.sections[0].items.len(), 2);
}

#[test]
fn pickers_and_pages() {
    let form = el(
        "form",
        json!({}),
        vec![
            el(
                "date-picker",
                json!({ "id": "due", "title": "Due", "type": "dateTime", "defaultValue": "2026-12-24T18:00" }),
                vec![],
            ),
            el(
                "tag-picker",
                json!({ "id": "labels", "title": "Labels", "defaultValue": ["ui"], "placeholder": "None" }),
                vec![
                    el(
                        "dropdown-item",
                        json!({ "value": "bug", "title": "Bug" }),
                        vec![],
                    ),
                    el(
                        "dropdown-item",
                        json!({ "value": "ui", "title": "UI" }),
                        vec![],
                    ),
                ],
            ),
            el(
                "file-picker",
                json!({ "id": "files", "title": "Files", "allowMultipleSelection": true,
                        "canChooseDirectories": true, "required": true }),
                vec![],
            ),
        ],
    );
    let View::Form(parsed) = parse(&form).expect("valid").view else {
        panic!("a form")
    };
    let FormField::DatePicker(date) = &parsed.fields[0] else {
        panic!("a date picker")
    };
    assert_eq!(date.kind, DateKind::DateTime);
    assert_eq!(date.default_value, "2026-12-24T18:00");
    let FormField::TagPicker(tags) = &parsed.fields[1] else {
        panic!("a tag picker")
    };
    assert_eq!(tags.options.len(), 2);
    assert_eq!(tags.default_value, ["ui"]);
    assert_eq!(tags.placeholder.as_deref(), Some("None"));
    let FormField::FilePicker(files) = &parsed.fields[2] else {
        panic!("a file picker")
    };
    assert!(files.multiple && files.directories && files.required);
    let bad = el(
        "form",
        json!({}),
        vec![el(
            "date-picker",
            json!({ "id": "d", "type": "week" }),
            vec![],
        )],
    );
    assert_eq!(
        parse(&bad).expect_err("bad").to_string(),
        "form > date-picker[0].type: must be \"date\" or \"dateTime\""
    );
    // Without a handler there are no pages, whatever hasMore says.
    let grid = el("grid", json!({ "hasMore": true }), vec![]);
    let View::Grid(grid) = parse(&grid).expect("valid").view else {
        panic!("a grid")
    };
    assert_eq!(grid.pagination, None);
}

#[test]
fn problems_name_their_place() {
    let cases = [
        (
            el("table", json!({}), vec![]),
            "table: a view command must render",
        ),
        (
            el("list", json!({}), vec![el("list-item", json!({}), vec![])]),
            "list > list-item[0].title: must be a non-empty string",
        ),
        (
            el(
                "list",
                json!({}),
                vec![el(
                    "list-item",
                    json!({ "title": "x", "icon": "../secret.png" }),
                    vec![],
                )],
            ),
            "list > list-item[0].icon",
        ),
        (
            el(
                "detail",
                json!({}),
                vec![panel(vec![el(
                    "action",
                    json!({ "kind": "openUrl", "title": "x", "url": "file:///etc" }),
                    vec![],
                )])],
            ),
            "url: must be an http, https or mailto link",
        ),
        (
            el(
                "list",
                json!({}),
                vec![
                    el("list-item", json!({ "id": "a", "title": "x" }), vec![]),
                    el("list-item", json!({ "id": "a", "title": "y" }), vec![]),
                ],
            ),
            "another row already has the ID",
        ),
        (
            el("list", json!({}), vec![el("form", json!({}), vec![])]),
            "is not allowed here",
        ),
    ];
    for (tree, expected) in cases {
        let problem = parse(&tree).expect_err("invalid").to_string();
        assert!(
            problem.contains(expected),
            "{problem} should contain {expected}"
        );
    }
}

#[test]
fn reveal_actions_get_the_built_in_shortcut_unless_it_is_taken() {
    let reveal = |props: Value| el("action", props, vec![]);
    let row = |id: &str, actions: Vec<Value>| {
        el(
            "list-item",
            json!({ "id": id, "title": id }),
            vec![panel(actions)],
        )
    };
    let tree = el(
        "list",
        json!({}),
        vec![
            row(
                "plain",
                vec![reveal(
                    json!({ "kind": "reveal", "title": "Show", "path": "/tmp/a" }),
                )],
            ),
            row(
                "own",
                vec![reveal(
                    json!({ "kind": "reveal", "title": "Show", "path": "/tmp/a", "shortcut": "mod+r" }),
                )],
            ),
            row(
                "taken",
                vec![
                    reveal(json!({ "kind": "reveal", "title": "Show", "path": "/tmp/a" })),
                    el(
                        "action",
                        json!({ "kind": "custom", "title": "Find", "onAction": 3, "shortcut": "mod+shift+f" }),
                        vec![],
                    ),
                ],
            ),
        ],
    );
    let parsed = parse(&tree).expect("valid");
    let View::List(list) = &parsed.view else {
        panic!("a list")
    };
    let shortcuts: Vec<Option<&str>> = list.sections[0]
        .items
        .iter()
        .map(|item| item.actions[0].shortcut.as_deref())
        .collect();
    assert_eq!(shortcuts, [Some("mod+shift+f"), Some("mod+r"), None]);
}
