use std::sync::LazyLock;

use serde_json::{Value, json};

use super::*;

/// The smallest valid manifest; cases change one thing in it.
fn base() -> Value {
    json!({
        "id": "acme.issues",
        "name": "Issues",
        "version": "1.2.0",
        "description": "Search and create issues.",
        "author": "acme",
        "engine": "^1.0.0",
        "commands": [{ "name": "search-issues", "title": "Search Issues", "mode": "view" }]
    })
}

fn with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut value = base();
    edit(&mut value);
    value
}

static SCHEMA: LazyLock<jsonschema::Validator> = LazyLock::new(|| {
    let text = include_str!("../../../schemas/plugin-manifest.v1.json");
    let schema: Value = serde_json::from_str(text).expect("schema is JSON");
    jsonschema::options()
        .should_validate_formats(true)
        .build(&schema)
        .expect("schema compiles")
});

fn errors(value: &Value) -> Vec<String> {
    match Manifest::parse(&value.to_string()) {
        Ok(_) => Vec::new(),
        Err(ManifestErrors(errors)) => errors.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn the_spec_example_is_valid() {
    let example = json!({
        "$schema": "https://davidniessen.github.io/spellbar/schemas/plugin-manifest.v1.json",
        "id": "acme.issues",
        "name": "Issues",
        "version": "1.2.0",
        "description": "Search and create issues.",
        "author": "acme",
        "license": "MIT",
        "icon": "assets/icon.png",
        "categories": ["developer-tools", "productivity"],
        "platforms": ["macos", "windows", "linux"],
        "engine": "^1.0.0",
        "capabilities": {
            "network": ["api.example.com"],
            "clipboard": ["write"],
            "notifications": true,
            "ai.tools": true
        },
        "preferences": [
            { "name": "token", "type": "password", "title": "API token", "required": true }
        ],
        "commands": [
            {
                "name": "search-issues",
                "title": "Search Issues",
                "mode": "view",
                "keywords": ["bug", "ticket"],
                "arguments": [{ "name": "query", "type": "text", "placeholder": "Filter" }]
            },
            { "name": "sync", "title": "Sync Issues", "mode": "background", "interval": "15m" },
            { "name": "open-count", "title": "Open Issues", "mode": "tray", "interval": "5m" }
        ],
        "widgets": [
            { "name": "status", "title": "Issue Status", "sizes": ["small", "medium"], "interval": "5m",
              "preferences": [{ "name": "board", "type": "text", "title": "Board" }] },
            { "name": "burndown", "title": "Burndown", "sizes": ["large"], "kind": "canvas",
              "entry": "assets/burndown/index.html" }
        ],
        "tools": [{
            "name": "create-issue",
            "title": "Create issue",
            "description": "Creates an issue in the tracker.",
            "input": {
                "type": "object",
                "properties": { "title": { "type": "string" }, "body": { "type": "string" } },
                "required": ["title"]
            },
            "capabilities": ["network"],
            "approval": "ask"
        }]
    });
    assert_eq!(errors(&example), Vec::<String>::new());
    assert!(SCHEMA.is_valid(&example));
    let manifest = Manifest::parse(&example.to_string()).expect("valid");
    assert_eq!(
        manifest.commands[1].interval.map(Interval::duration),
        Some(Duration::from_mins(15))
    );
    assert_eq!(manifest.manifest_version, 1);
    assert!(manifest.supports_api());
    // Serialising and reading again gives the same manifest.
    let again =
        Manifest::parse(&serde_json::to_string(&manifest).expect("serialize")).expect("valid");
    assert_eq!(again, manifest);
}

#[test]
fn defaults_fill_left_out_fields() {
    let manifest = Manifest::parse(&base().to_string()).expect("valid");
    assert_eq!(manifest.platforms, Platform::all());
    assert!(manifest.capabilities.is_empty());
    assert!(manifest.supports_current_platform());
}

/// A case: a manifest, the errors the app reports, and whether the JSON Schema rejects it
/// too (some rules only the app can check).
struct Case {
    name: &'static str,
    manifest: Value,
    expected: &'static [&'static str],
    schema_rejects: bool,
}

#[expect(clippy::too_many_lines, reason = "a table of cases")]
fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "missing id",
            manifest: with(|m| {
                m.as_object_mut().expect("object").remove("id");
            }),
            expected: &["missing field `id`"],
            schema_rejects: true,
        },
        Case {
            name: "unknown top-level key",
            manifest: with(|m| m["homepage"] = json!("https://example.com")),
            expected: &[
                "homepage: unknown field `homepage`, expected one of `$schema`, `manifestVersion`, `id`, `name`, `version`, `description`, `author`, `license`, `icon`, `categories`, `platforms`, `engine`, `capabilities`, `preferences`, `commands`, `widgets`, `tools`",
            ],
            schema_rejects: true,
        },
        Case {
            name: "id not reverse-DNS",
            manifest: with(|m| m["id"] = json!("Issues")),
            expected: &[
                "id: plugin ID \"Issues\" must be reverse-DNS style: two or more dot-separated parts of lowercase letters, digits and inner hyphens, such as \"acme.issues\"",
            ],
            schema_rejects: true,
        },
        Case {
            name: "bad version",
            manifest: with(|m| m["version"] = json!("1.2")),
            expected: &["version: unexpected end of input while parsing minor version number"],
            schema_rejects: true,
        },
        Case {
            name: "bad engine range",
            manifest: with(|m| m["engine"] = json!("latest")),
            expected: &["engine: unexpected character 'l' while parsing major version number"],
            schema_rejects: false,
        },
        Case {
            name: "future manifest version",
            manifest: with(|m| m["manifestVersion"] = json!(2)),
            expected: &[
                "manifestVersion: manifest version 2 is not supported; this app reads version 1",
            ],
            schema_rejects: true,
        },
        Case {
            name: "unknown mode",
            manifest: with(|m| m["commands"][0]["mode"] = json!("viw")),
            expected: &[
                "commands[0].mode: unknown variant `viw`, expected one of `view`, `no-view`, `background`, `tray`",
            ],
            schema_rejects: true,
        },
        Case {
            name: "wrong type",
            manifest: with(|m| m["commands"][0]["keywords"] = json!("bug")),
            expected: &["commands[0].keywords: invalid type: string \"bug\", expected a sequence"],
            schema_rejects: true,
        },
        Case {
            name: "duplicate command names and bad name",
            manifest: with(|m| {
                m["commands"] = json!([
                    { "name": "search", "title": "Search", "mode": "view" },
                    { "name": "search", "title": "Search again", "mode": "no-view" },
                    { "name": "Bad_Name", "title": "Bad", "mode": "no-view" }
                ]);
            }),
            expected: &[
                "commands[1].name: another command is already named \"search\"",
                "commands[2].name: \"Bad_Name\" must be lowercase letters and digits with single hyphens between them, such as \"search-issues\"",
            ],
            schema_rejects: true,
        },
        Case {
            name: "canvas widget without entry",
            manifest: with(|m| {
                m["widgets"] = json!([
                    { "name": "art", "title": "Art", "sizes": ["small"], "kind": "canvas" }
                ]);
            }),
            expected: &[
                "widgets[0].entry: a canvas widget needs an HTML entry, such as \"assets/clock/index.html\"",
            ],
            schema_rejects: true,
        },
        Case {
            name: "canvas entry outside the plugin or not HTML",
            manifest: with(|m| {
                m["widgets"] = json!([
                    { "name": "a", "title": "A", "sizes": ["small"], "kind": "canvas", "entry": "../x.html" },
                    { "name": "b", "title": "B", "sizes": ["small"], "kind": "canvas", "entry": "assets/b.js" }
                ]);
            }),
            expected: &[
                "widgets[0].entry: \"../x.html\" must be a relative path inside the plugin folder",
                "widgets[1].entry: \"assets/b.js\" must be an HTML file",
            ],
            schema_rejects: true,
        },
        Case {
            name: "template widget with an entry, duplicate sizes and a shadowing preference",
            manifest: with(|m| {
                m["preferences"] = json!([{ "name": "city", "type": "text", "title": "City" }]);
                m["widgets"] = json!([{
                    "name": "status", "title": "Status", "sizes": ["small", "small"],
                    "entry": "assets/status.html",
                    "preferences": [{ "name": "city", "type": "text", "title": "City" }]
                }]);
            }),
            expected: &[
                "widgets[0].sizes[1]: \"small\" is listed twice",
                "widgets[0].entry: only canvas widgets have an entry; template widgets run dist/widgets/<name>.js",
                "widgets[0].preferences[0].name: another preference is already named \"city\"",
            ],
            schema_rejects: true,
        },
        Case {
            name: "unknown widget size",
            manifest: with(|m| {
                m["widgets"] = json!([{ "name": "status", "title": "Status", "sizes": ["huge"] }]);
            }),
            expected: &[
                "widgets[0].sizes[0]: unknown variant `huge`, expected one of `small`, `medium`, `large`",
            ],
            schema_rejects: true,
        },
        Case {
            name: "nothing to run",
            manifest: with(|m| m["commands"] = json!([])),
            expected: &["commands: a plugin needs at least one command, widget or tool"],
            schema_rejects: false,
        },
        Case {
            name: "interval on a view command",
            manifest: with(|m| m["commands"][0]["interval"] = json!("5m")),
            expected: &[
                "commands[0].interval: only background and tray commands run on an interval, not view commands",
            ],
            schema_rejects: true,
        },
        Case {
            name: "interval below a minute",
            manifest: with(|m| {
                m["commands"][0] = json!({ "name": "sync", "title": "Sync", "mode": "background", "interval": "30s" });
            }),
            expected: &["commands[0].interval: interval \"30s\" is shorter than one minute"],
            schema_rejects: false,
        },
        Case {
            name: "interval without unit",
            manifest: with(|m| {
                m["commands"][0] =
                    json!({ "name": "sync", "title": "Sync", "mode": "tray", "interval": "15" });
            }),
            expected: &[
                "commands[0].interval: interval \"15\" must be a whole number followed by s, m, h or d, such as \"15m\"",
            ],
            schema_rejects: true,
        },
        Case {
            name: "too many arguments",
            manifest: with(|m| {
                m["commands"][0]["arguments"] = json!([
                    { "name": "a", "type": "text" }, { "name": "b", "type": "text" },
                    { "name": "c", "type": "text" }, { "name": "d", "type": "text" }
                ]);
            }),
            expected: &["commands[0].arguments: a command takes at most 3 arguments"],
            schema_rejects: true,
        },
        Case {
            name: "dropdown argument without options",
            manifest: with(|m| {
                m["commands"][0]["arguments"] = json!([{ "name": "kind", "type": "dropdown" }]);
            }),
            expected: &["commands[0].arguments[0].options: a dropdown needs at least one option"],
            schema_rejects: false,
        },
        Case {
            name: "preference defaults of the wrong type",
            manifest: with(|m| {
                m["preferences"] = json!([
                    { "name": "verbose", "type": "checkbox", "title": "Verbose", "default": "yes" },
                    { "name": "count", "type": "number", "title": "Count", "default": "3" },
                    { "name": "token", "type": "password", "title": "Token", "default": "x" },
                    { "name": "unit", "type": "dropdown", "title": "Unit", "default": "km",
                      "options": [{ "value": "mi", "title": "Miles" }] }
                ]);
            }),
            expected: &[
                "preferences[0].default: must be true or false",
                "preferences[1].default: must be a number",
                "preferences[2].default: a password preference cannot have a default",
                "preferences[3].default: must be the value of one of the options",
            ],
            schema_rejects: true,
        },
        Case {
            name: "command preference shadows a plugin preference",
            manifest: with(|m| {
                m["preferences"] = json!([{ "name": "token", "type": "text", "title": "Token" }]);
                m["commands"][0]["preferences"] =
                    json!([{ "name": "token", "type": "text", "title": "Token" }]);
            }),
            expected: &[
                "commands[0].preferences[0].name: another preference is already named \"token\"",
            ],
            schema_rejects: false,
        },
        Case {
            name: "unknown preference type",
            manifest: with(|m| {
                m["preferences"] = json!([{ "name": "when", "type": "date", "title": "When" }]);
            }),
            expected: &[
                "preferences[0].type: unknown variant `date`, expected one of `text`, `password`, `checkbox`, `dropdown`, `number`, `file`, `directory`, `app`",
            ],
            schema_rejects: true,
        },
        Case {
            name: "bad capabilities",
            manifest: with(|m| {
                m["capabilities"] = json!({
                    "network": ["https://api.example.com", "*.example.org", "*"],
                    "fs.read": ["Documents/*.md", "~/../etc/*"],
                    "shell": [{ "cmd": "git status" }, { "cmd": "git", "args": "^(status" }]
                });
            }),
            expected: &[
                "capabilities.network[0]: \"https://api.example.com\" must be a host name (\"api.example.com\"), a wildcard over its subdomains (\"*.example.com\") or \"*\", optionally with a port",
                "capabilities.fs.read[0]: \"Documents/*.md\" must be a glob starting with \"~/\" or \"/\", without \"..\"",
                "capabilities.fs.read[1]: \"~/../etc/*\" must be a glob starting with \"~/\" or \"/\", without \"..\"",
                "capabilities.shell[0].cmd: must be one executable name or path, without arguments",
                "capabilities.shell[1].args: not a valid regular expression: regex parse error:\n    ^(status\n     ^\nerror: unclosed group",
            ],
            schema_rejects: true,
        },
        Case {
            name: "unknown capability",
            manifest: with(|m| m["capabilities"] = json!({ "camera": true })),
            expected: &[
                "capabilities.camera: unknown field `camera`, expected one of `network`, `fs.read`, `fs.write`, `clipboard`, `clipboard.history`, `shell`, `selection`, `apps`, `windows`, `notifications`, `system.stats`, `ai`, `ai.tools`, `oauth`",
            ],
            schema_rejects: true,
        },
        Case {
            name: "icon outside the folder",
            manifest: with(|m| {
                m["icon"] = json!("../icon.png");
                m["commands"][0]["icon"] = json!("assets/icon.gif");
            }),
            expected: &[
                "icon: \"../icon.png\" must be a relative path inside the plugin folder, such as \"assets/icon.png\"",
                "commands[0].icon: \"assets/icon.gif\" must be a PNG or SVG file",
            ],
            schema_rejects: true,
        },
        Case {
            name: "empty and duplicate platforms",
            manifest: with(|m| m["platforms"] = json!(["linux", "linux"])),
            expected: &["platforms[1]: \"linux\" is listed twice"],
            schema_rejects: true,
        },
        Case {
            name: "empty title",
            manifest: with(|m| m["commands"][0]["title"] = json!("  ")),
            expected: &["commands[0].title: must not be empty"],
            schema_rejects: false,
        },
        Case {
            name: "not JSON",
            manifest: Value::String("{ \"id\": ".into()),
            expected: &[],
            schema_rejects: true,
        },
    ]
}

#[test]
fn manifest_rules() {
    for case in cases() {
        let reported = if let Value::String(text) = &case.manifest {
            // Raw text that is not JSON.
            let Err(ManifestErrors(errors)) = Manifest::parse(text) else {
                panic!("{}: expected an error", case.name);
            };
            assert!(
                errors[0]
                    .message
                    .starts_with("not valid JSON: EOF while parsing"),
                "{}: {errors:?}",
                case.name
            );
            continue;
        } else {
            errors(&case.manifest)
        };
        assert_eq!(reported, case.expected, "case {:?}", case.name);
        assert_eq!(
            !SCHEMA.is_valid(&case.manifest),
            case.schema_rejects,
            "case {:?}: the schema {}",
            case.name,
            if case.schema_rejects {
                "accepts it"
            } else {
                "rejects it"
            }
        );
    }
}

#[test]
fn intervals_round_trip() {
    for (text, seconds) in [("1m", 60), ("90s", 90), ("2h", 7200), ("1d", 86_400)] {
        let interval: Interval = text.parse().expect(text);
        assert_eq!(interval.duration().as_secs(), seconds);
        assert_eq!(String::from(interval), text);
    }
    assert!("m".parse::<Interval>().is_err());
    assert!("5 m".parse::<Interval>().is_err());
    assert!("99999999999999999999d".parse::<Interval>().is_err());
}

#[test]
fn capabilities_in_words() {
    let capabilities: Capabilities = serde_json::from_value(json!({
        "network": ["api.github.com", "*.example.org"],
        "clipboard": ["write"],
        "shell": [{ "cmd": "git", "args": "^status$" }],
        "notifications": true
    }))
    .expect("capabilities");
    let described: Vec<(&str, String, bool)> = capabilities
        .describe()
        .into_iter()
        .map(|info| (info.key, info.summary, info.warning))
        .collect();
    assert_eq!(
        described,
        [
            (
                "network",
                "Connect to api.github.com and *.example.org".to_owned(),
                false
            ),
            ("clipboard", "Copy text to the clipboard".to_owned(), false),
            ("shell", "Run git".to_owned(), true),
            ("notifications", "Show notifications".to_owned(), false),
        ]
    );
    let any: Capabilities =
        serde_json::from_value(json!({ "network": ["*"], "fs.read": ["~/**"] })).expect("caps");
    assert!(any.describe().iter().all(|info| info.warning));
}

#[test]
fn engine_ranges() {
    let manifest = |engine: &str| {
        Manifest::parse(&with(|m| m["engine"] = json!(engine)).to_string()).expect("valid")
    };
    assert!(manifest("^1.0.0").supports_api());
    assert!(manifest(">=1.0.0, <3").supports_api());
    assert!(!manifest("^2.0.0").supports_api());
    assert!(!manifest("^0.9").supports_api());
}

#[test]
fn host_patterns() {
    for good in [
        "example.com",
        "*.example.com",
        "localhost",
        "localhost:8080",
        "*",
        "a-b.c1.io",
    ] {
        assert!(is_host_pattern(good), "{good}");
    }
    for bad in [
        "",
        "Example.com",
        "*.",
        "a..b",
        "-a.com",
        "a.com:99999",
        "a.com/x",
        "**.a.com",
    ] {
        assert!(!is_host_pattern(bad), "{bad}");
    }
}

#[test]
fn plugin_ids() {
    for good in ["acme.issues", "io.github.user.my-plugin", "a1.b2"] {
        assert!(PluginId::parse(good).is_ok(), "{good}");
    }
    for bad in [
        "acme",
        "Acme.issues",
        "acme..issues",
        "acme.-x",
        ".acme",
        &"a.".repeat(40),
    ] {
        assert!(PluginId::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn tools_are_described_typed_and_declared() {
    let tool = |extra: Value| {
        with(|manifest| {
            let mut tool =
                json!({ "name": "lookup", "title": "Look Up", "description": "Finds it" });
            if let (Some(tool), Some(extra)) = (tool.as_object_mut(), extra.as_object()) {
                tool.extend(extra.clone());
            }
            manifest["tools"] = json!([tool]);
            manifest["capabilities"] = json!({ "ai.tools": true, "network": ["api.example.com"] });
        })
    };
    let valid = tool(json!({
        "input": { "type": "object", "properties": { "q": { "type": "string" } } },
        "capabilities": ["network"],
        "approval": "allow"
    }));
    assert_eq!(errors(&valid), Vec::<String>::new());
    assert!(SCHEMA.is_valid(&valid));
    let manifest = Manifest::parse(&valid.to_string()).expect("valid");
    assert_eq!(manifest.tools[0].approval(), ToolApproval::Allow);

    let confirm = Manifest::parse(&tool(json!({ "confirm": true })).to_string()).expect("valid");
    assert_eq!(confirm.tools[0].approval(), ToolApproval::Ask);
    let plain = Manifest::parse(&tool(json!({})).to_string()).expect("valid");
    assert_eq!(plain.tools[0].approval(), ToolApproval::AskOnce);

    assert_eq!(
        errors(&tool(json!({ "description": " " }))),
        vec!["tools[0].description: describe what the tool does, for the model"]
    );
    assert_eq!(
        errors(&tool(json!({ "input": { "type": "string" } }))),
        vec!["tools[0].input: the input must be a JSON Schema of an object (\"type\": \"object\")"]
    );
    assert_eq!(
        errors(&tool(json!({ "capabilities": ["clipboard"] }))),
        vec!["tools[0].capabilities[0]: \"clipboard\" is not among the plugin's capabilities"]
    );
    let undeclared = with(|manifest| {
        manifest["tools"] = json!([{ "name": "lookup", "title": "Look Up", "description": "x" }]);
    });
    assert_eq!(
        errors(&undeclared),
        vec!["tools: declare \"ai.tools\": true in capabilities to offer tools to the model"]
    );
}
