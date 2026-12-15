//! The JSON Schemas in `schemas/` against the app's own checks: every case is judged by
//! both, and they must agree wherever the schema can express the rule.

use std::sync::LazyLock;

use serde_json::{Value, json};
use spellbar_broker::PluginsLock;

use crate::formats::{Catalogue, MarketplaceManifest};

const SHA: &str = "3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c2e1aa3f9c";
const HASH: &str = "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4";

/// Serves the plugin manifest schema, which the others refer to, without the network.
struct Local;

impl jsonschema::Retrieve for Local {
    fn retrieve(
        &self,
        uri: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        if uri.as_str().ends_with("/plugin-manifest.v1.json") {
            Ok(serde_json::from_str(include_str!(
                "../../../schemas/plugin-manifest.v1.json"
            ))?)
        } else {
            Err(format!("{uri} is not a local schema").into())
        }
    }
}

fn compile(text: &str) -> jsonschema::Validator {
    let schema: Value = serde_json::from_str(text).expect("schema is JSON");
    jsonschema::options()
        .should_validate_formats(true)
        .with_retriever(Local)
        .build(&schema)
        .expect("schema compiles")
}

static MARKETPLACE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| compile(include_str!("../../../schemas/marketplace.v1.json")));
static CATALOGUE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| compile(include_str!("../../../schemas/catalogue.v1.json")));
static LOCK: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| compile(include_str!("../../../schemas/plugins-lock.v1.json")));

fn marketplace(plugins: &Value) -> Value {
    json!({
        "$schema": "https://davidniessen.github.io/spellbar/schemas/marketplace.v1.json",
        "name": "acme-tools",
        "title": "Acme Tools",
        "owner": { "name": "Acme", "url": "https://example.com" },
        "plugins": plugins
    })
}

/// Marketplace manifests: (what, the document, whether it is valid).
fn marketplace_cases() -> Vec<(&'static str, Value, bool)> {
    let entry = |source: Value| marketplace(&json!([{ "id": "acme.a", "source": source }]));
    vec![
        (
            "every kind of source",
            marketplace(&json!([
                { "id": "acme.a", "source": "./plugins/a", "featured": true, "categories": ["web"] },
                { "id": "acme.b", "source": { "type": "github", "repo": "acme/b", "ref": "v1", "commit": SHA } },
                { "id": "acme.c", "source": { "type": "git", "url": "https://git.example.com/c.git", "ref": "v1", "commit": SHA, "path": "plugin" } },
                { "id": "acme.d", "source": { "type": "bundle", "url": "https://example.com/d.spellbar", "sha256": HASH } },
                { "id": "acme.e", "source": { "type": "bundle", "url": "packages/e.spellbar", "sha256": HASH } }
            ])),
            true,
        ),
        ("the root folder", entry(json!(".")), true),
        ("a path outside", entry(json!("../a")), false),
        ("a path with ..", entry(json!("plugins/../../a")), false),
        ("an absolute path", entry(json!("/plugins/a")), false),
        (
            "an unpinned github source",
            entry(json!({ "type": "github", "repo": "acme/b", "ref": "v1" })),
            false,
        ),
        (
            "a short commit",
            entry(json!({ "type": "git", "url": "https://x/c.git", "commit": "3f9c2e1" })),
            false,
        ),
        (
            "a plain http git URL",
            entry(json!({ "type": "git", "url": "http://x/c.git", "commit": SHA })),
            false,
        ),
        (
            "a bad checksum",
            entry(json!({ "type": "bundle", "url": "https://x/d.spellbar", "sha256": "abc" })),
            false,
        ),
        (
            "an unknown source type",
            entry(json!({ "type": "svn", "url": "https://x" })),
            false,
        ),
        (
            "an unknown key",
            marketplace(&json!([{ "id": "acme.a", "source": "./a", "colour": "red" }])),
            false,
        ),
        (
            "a bad plugin ID",
            marketplace(&json!([{ "id": "Acme A", "source": "./a" }])),
            false,
        ),
        (
            "an unknown category",
            marketplace(&json!([{ "id": "acme.a", "source": "./a", "categories": ["toys"] }])),
            false,
        ),
        (
            "maintainers",
            marketplace(
                &json!([{ "id": "acme.a", "source": "./a", "maintainers": ["octo-cat", "A1"] }]),
            ),
            true,
        ),
        (
            "a maintainer with @",
            marketplace(&json!([{ "id": "acme.a", "source": "./a", "maintainers": ["@octo"] }])),
            false,
        ),
        (
            "a maintainer with a double hyphen",
            marketplace(
                &json!([{ "id": "acme.a", "source": "./a", "maintainers": ["octo--cat"] }]),
            ),
            false,
        ),
        (
            "a maintainer listed twice",
            marketplace(
                &json!([{ "id": "acme.a", "source": "./a", "maintainers": ["octo", "octo"] }]),
            ),
            false,
        ),
        (
            "a bad name",
            json!({ "name": "Acme Tools", "title": "Acme", "owner": { "name": "Acme" } }),
            false,
        ),
        // Reserved names are refused when a marketplace is added, not in the file: the
        // official marketplace's own manifest is named `spellbar`.
        (
            "the official name",
            json!({ "name": "spellbar", "title": "Spellbar", "owner": { "name": "Spellbar" } }),
            true,
        ),
        (
            "no owner",
            json!({ "name": "acme-tools", "title": "Acme" }),
            false,
        ),
    ]
}

/// Maintainer sign-offs on a plugin entry: (what, the document, whether it is valid).
fn sign_off_cases() -> Vec<(&'static str, Value, bool)> {
    vec![
        (
            "a sign-off",
            marketplace(&json!([{
                "id": "acme.a",
                "source": "./a",
                "signOffs": { "network": "Reads the feeds the user adds." }
            }])),
            true,
        ),
        (
            "a sign-off for a capability that needs none",
            marketplace(&json!([{
                "id": "acme.a",
                "source": "./a",
                "signOffs": { "notifications": "Says when it is done." }
            }])),
            false,
        ),
        (
            "a sign-off without a reason",
            marketplace(
                &json!([{ "id": "acme.a", "source": "./a", "signOffs": { "shell": " " } }]),
            ),
            false,
        ),
    ]
}

/// The official marketplace's own manifest, at the root of this repository.
#[test]
fn the_official_manifest_is_valid() {
    let text = include_str!("../../../spellbar-marketplace.json");
    let document: Value = serde_json::from_str(text).expect("JSON");
    assert!(MARKETPLACE.is_valid(&document));
    let manifest = MarketplaceManifest::parse(text).expect("the app reads it");
    assert_eq!(manifest.name, crate::OFFICIAL);
}

#[test]
fn marketplace_schema_agrees_with_the_app() {
    for (what, document, valid) in marketplace_cases().into_iter().chain(sign_off_cases()) {
        let schema = MARKETPLACE.is_valid(&document);
        let app = MarketplaceManifest::parse(&document.to_string()).is_ok();
        assert_eq!(schema, valid, "schema on {what}");
        assert_eq!(app, valid, "app on {what}");
    }
}

fn catalogue(edit: impl FnOnce(&mut Value)) -> Value {
    let mut value = json!({
        "format": 1,
        "marketplace": {
            "name": "spellbar", "title": "Spellbar", "owner": { "name": "Spellbar" },
            "repository": "https://github.com/DavidNiessen/spellbar", "commit": SHA
        },
        "generated": "2026-12-12T10:00:00Z",
        "plugins": [{
            "id": "spellbar.timer",
            "name": "Timer",
            "version": "1.0.0",
            "description": "Timers.",
            "author": "Spellbar",
            "license": "MIT",
            "categories": ["productivity"],
            "platforms": ["macos", "linux"],
            "engine": "^1.0.0",
            "capabilities": { "notifications": true, "shell": [{ "cmd": "git", "args": "^status$" }] },
            "commands": [{ "name": "start-timer", "title": "Start Timer", "mode": "view" }],
            "widgets": [{ "name": "timers", "title": "Timers" }],
            "icon": "assets/spellbar.timer/icon.png",
            "readme": "assets/spellbar.timer/README.md",
            "screenshots": ["https://example.com/1.png"],
            "source": { "type": "path", "path": "extensions/spellbar.timer", "commit": SHA },
            "package": {
                "url": "https://github.com/DavidNiessen/spellbar/releases/download/marketplace/spellbar.timer-1.0.0.spellbar",
                "sha256": HASH,
                "size": 1234,
                "attestation": "packages/spellbar.timer-1.0.0.spellbar.minisig"
            },
            "featured": true,
            "updated": "2026-12-12T10:00:00Z"
        }],
        "revoked": [{ "id": "spellbar.timer", "versions": "<1.0.0", "reason": "Broken." }]
    });
    edit(&mut value);
    value
}

#[test]
fn catalogue_schema_agrees_with_the_app() {
    let cases: Vec<(&str, Value, bool)> = vec![
        ("a full catalogue", catalogue(|_| {}), true),
        (
            "another format",
            catalogue(|value| value["format"] = json!(2)),
            false,
        ),
        (
            "a bad checksum",
            catalogue(|value| value["plugins"][0]["package"]["sha256"] = json!("abc")),
            false,
        ),
        (
            "a plain http package",
            catalogue(|value| {
                value["plugins"][0]["package"]["url"] = json!("http://example.com/a.spellbar");
            }),
            false,
        ),
        (
            "an icon outside",
            catalogue(|value| value["plugins"][0]["icon"] = json!("../icon.png")),
            false,
        ),
        (
            "an unknown capability",
            catalogue(|value| value["plugins"][0]["capabilities"]["camera"] = json!(true)),
            false,
        ),
        (
            "an unknown command mode",
            catalogue(|value| value["plugins"][0]["commands"][0]["mode"] = json!("viw")),
            false,
        ),
        (
            "a git source",
            catalogue(|value| {
                value["plugins"][0]["source"] = json!({
                    "type": "git", "url": "https://github.com/acme/timer.git", "ref": "v1", "commit": SHA
                });
            }),
            true,
        ),
        (
            "no package",
            catalogue(|value| {
                value["plugins"][0]
                    .as_object_mut()
                    .expect("object")
                    .remove("package");
            }),
            true,
        ),
        (
            "an unknown key",
            catalogue(|value| value["plugins"][0]["stars"] = json!(5)),
            false,
        ),
    ];
    for (what, document, valid) in cases {
        assert_eq!(CATALOGUE.is_valid(&document), valid, "schema on {what}");
        assert_eq!(
            Catalogue::parse(&document.to_string()).is_ok(),
            valid,
            "app on {what}"
        );
    }
}

/// The lock is TOML; its schema describes the same data as JSON (as TOML-aware editors
/// read it).
#[test]
fn lock_schema_describes_what_the_app_writes() {
    let text = format!(
        r#"
version = 1

[marketplaces.acme-tools]
url = "https://github.com/acme/spellbar-plugins.git"
ref = "main"
commit = "{SHA}"
fetched-at = 5
auto-update = true

[plugins."acme.issues".install]
version = "1.2.0"
installed-at = 7
marketplace = "acme-tools"
source = {{ type = "git", url = "https://github.com/acme/spellbar-plugins.git", path = "plugins/issues" }}
resolved = {{ commit = "{SHA}", tree-sha256 = "{HASH}" }}

[plugins."acme.issues".grant]
capabilities = {{ network = ["api.example.com"], clipboard = ["write"] }}
revoked = ["network"]
source = "user"
approved-at = 9

[plugins."acme.timer".install]
version = "1.0.0"
installed-at = 1
source = {{ type = "bundle", url = "https://example.com/acme.timer-1.0.0.spellbar" }}
resolved = {{ sha256 = "{HASH}" }}

[plugins."dev.only".grant]
capabilities = {{ notifications = true }}
source = "development"
approved-at = 2
"#
    );
    let lock = PluginsLock::parse(&text).expect("the app reads it");
    let written = lock.to_text();
    let as_json: Value = toml_edit::de::from_str(&written).expect("toml");
    let errors: Vec<String> = LOCK
        .iter_errors(&as_json)
        .map(|error| format!("{}: {error}", error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "{errors:?}\n{written}");

    for (what, edit) in [
        ("another version", "version = 2"),
        ("an unknown key", "version = 1\ncolour = \"red\""),
    ] {
        let document: Value = toml_edit::de::from_str(edit).expect("toml");
        assert!(!LOCK.is_valid(&document), "schema on {what}");
        assert!(PluginsLock::parse(edit).is_err(), "app on {what}");
    }
}

static THEME: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| compile(include_str!("../../../schemas/theme.v1.json")));

/// Theme files: the schema and the app agree on every rule the schema can express (contrast
/// is checked by the app only).
#[test]
fn theme_schema_and_app_agree() {
    let base: Value =
        serde_json::from_str(include_str!("../../../themes/spellbar.midnight/theme.json"))
            .expect("JSON");
    let theme = |change: &dyn Fn(&mut Value)| {
        let mut value = base.clone();
        change(&mut value);
        value
    };
    let cases: Vec<(&str, Value, bool)> = vec![
        ("a dark-only theme", theme(&|_| {}), true),
        (
            "both appearances",
            serde_json::from_str(include_str!("../../../themes/spellbar.paper/theme.json"))
                .expect("JSON"),
            true,
        ),
        (
            "the fewest keys",
            json!({
                "format": 1, "id": "acme.min", "name": "Min", "version": "0.1.0", "author": "A",
                "colors": { "light": { "panel": "#fff", "text": "#000", "textSecondary": "#444", "accent": "#0047ab" } }
            }),
            true,
        ),
        ("an unknown key", theme(&|v| v["shadow"] = json!(1)), false),
        (
            "an unknown role",
            theme(&|v| v["colors"]["dark"]["glow"] = json!("#fff")),
            false,
        ),
        (
            "an unknown appearance",
            theme(&|v| v["colors"]["sepia"] = v["colors"]["dark"].clone()),
            false,
        ),
        ("no appearance", theme(&|v| v["colors"] = json!({})), false),
        (
            "a missing role",
            theme(&|v| {
                v["colors"]["dark"]
                    .as_object_mut()
                    .map(|o| o.remove("accent"));
            }),
            false,
        ),
        (
            "a named color",
            theme(&|v| v["colors"]["dark"]["accent"] = json!("cyan")),
            false,
        ),
        ("a bad ID", theme(&|v| v["id"] = json!("Midnight")), false),
        (
            "a bad version",
            theme(&|v| v["version"] = json!("1.0")),
            false,
        ),
        ("another format", theme(&|v| v["format"] = json!(2)), false),
        (
            "a wide radius",
            theme(&|v| v["radius"]["panel"] = json!(40)),
            false,
        ),
        (
            "a tiny font",
            theme(&|v| v["font"]["size"] = json!(9)),
            false,
        ),
        (
            "CSS in the font",
            theme(&|v| v["font"]["family"] = json!("x; color: red")),
            false,
        ),
        (
            "too much vibrancy",
            theme(&|v| v["vibrancy"] = json!(1.5)),
            false,
        ),
        (
            "another density",
            theme(&|v| v["density"] = json!("cozy")),
            false,
        ),
        (
            "an http homepage",
            theme(&|v| v["homepage"] = json!("http://example.com")),
            false,
        ),
    ];
    for (what, document, valid) in cases {
        assert_eq!(THEME.is_valid(&document), valid, "schema on {what}");
        assert_eq!(
            crate::theme::check_theme(&document.to_string()).is_ok(),
            valid,
            "app on {what}"
        );
    }
}
