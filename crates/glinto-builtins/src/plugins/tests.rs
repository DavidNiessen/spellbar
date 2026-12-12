use std::fs;
use std::sync::Mutex;

use glinto_core::ActionOutcome;
use serde_json::json;

use super::*;

#[derive(Default)]
struct FakeUi {
    clipboard: Mutex<Option<String>>,
    huds: Mutex<Vec<String>>,
    changes: Mutex<usize>,
}

impl PluginUi for FakeUi {
    fn show_hud(&self, message: &str) {
        lock(&self.huds).push(message.to_owned());
    }
    fn show_failure(&self, message: &str) {
        lock(&self.huds).push(format!("failure: {message}"));
    }
    fn copy_text(&self, text: &str) -> Result<(), String> {
        *lock(&self.clipboard) = Some(text.to_owned());
        Ok(())
    }
    fn read_text(&self) -> Result<Option<String>, String> {
        Ok(lock(&self.clipboard).clone())
    }
    fn open_url(&self, _url: &str) -> Result<(), String> {
        Ok(())
    }
    fn plugins_changed(&self) {
        *lock(&self.changes) += 1;
    }
}

fn write(root: &Path, relative: &str, text: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, text).expect("write");
}

fn hello(root: &Path, capabilities: &Value) {
    write(
        root,
        MANIFEST_FILE,
        &json!({
            "id": "acme.hello",
            "name": "Hello",
            "version": "1.0.0",
            "description": "Says hello.",
            "author": "acme",
            "engine": "^1.0.0",
            "capabilities": capabilities,
            "preferences": [
                { "name": "greeting", "type": "text", "title": "Greeting", "default": "Hello" }
            ],
            "commands": [
                {
                    "name": "say-hello", "title": "Say Hello", "mode": "no-view",
                    "keywords": ["greet"],
                    "arguments": [{ "name": "name", "type": "text", "placeholder": "Name" }],
                    "preferences": [{ "name": "loud", "type": "checkbox", "title": "Loud", "default": false }]
                },
                { "name": "greetings", "title": "Greetings", "mode": "view" },
                { "name": "sync", "title": "Sync", "mode": "background", "interval": "1h" }
            ]
        })
        .to_string(),
    );
    for command in ["say-hello", "greetings", "sync"] {
        write(
            root,
            &format!("dist/{command}.js"),
            "export default () => {};",
        );
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    folder: PathBuf,
    plugins: Plugins,
    broker: Arc<Broker>,
    ui: Arc<FakeUi>,
}

fn fixture(capabilities: &Value) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("plugins");
    hello(&folder.join("hello"), capabilities);
    // A broken plugin next to it.
    write(
        &folder.join("broken"),
        MANIFEST_FILE,
        r#"{ "id": "Broken" }"#,
    );
    let broker =
        Arc::new(Broker::open(&dir.path().join("data"), "/home/ada".into()).expect("broker"));
    let ui = Arc::new(FakeUi::default());
    let plugins = Plugins::new(
        HostConfig::new(dir.path().join("no-such-host")),
        Arc::clone(&broker),
        ui.clone(),
    );
    plugins.load(std::slice::from_ref(&folder));
    Fixture {
        _dir: dir,
        folder,
        plugins,
        broker,
        ui,
    }
}

fn hello_id() -> PluginId {
    PluginId::parse("acme.hello").expect("id")
}

#[test]
fn loads_plugins_and_lists_their_commands() {
    let fixture = fixture(&json!({}));
    assert_eq!(fixture.plugins.loaded(), [hello_id()]);
    let items = fixture.plugins.provider().items();
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            format!(
                "plugins:problem/{}",
                fixture.folder.join("broken").display()
            )
            .as_str(),
            "plugins:acme.hello/say-hello",
            "plugins:acme.hello/greetings",
            "plugins:reload",
        ],
        "background commands are not in root search"
    );
    let say = &items[1];
    assert_eq!(say.title, "Say Hello");
    assert_eq!(say.subtitle.as_deref(), Some("Hello"));
    assert_eq!(say.keywords, ["greet", "Hello"]);
    assert_eq!(say.arguments[0].placeholder, "Name");
    assert!(!say.arguments[0].required);
    assert_eq!(say.actions[0].title, "Run Command");
    assert_eq!(items[2].actions[0].title, "Open Command");
    assert_eq!(*lock(&fixture.ui.changes), 1);
}

#[test]
fn a_broken_plugin_shows_its_problems() {
    let fixture = fixture(&json!({}));
    let problems = fixture.plugins.problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].name, "broken");
    assert_eq!(
        problems[0].problems,
        [
            "id: plugin ID \"Broken\" must be reverse-DNS style: two or more dot-separated parts of lowercase letters, digits and inner hyphens, such as \"acme.issues\""
        ]
    );
    let provider = fixture.plugins.provider();
    let items = provider.items();
    let item = &items[0];
    assert!(
        item.subtitle
            .as_deref()
            .is_some_and(|text| text.starts_with("Plugin cannot load: id:"))
    );
    let outcome = provider
        .perform(item, SHOW_PROBLEMS, &ActionContext::default())
        .expect("perform");
    let Outcome::Push(mut view) = outcome else {
        panic!("expected a view");
    };
    assert_eq!(view.title(), "broken Problems");
    let View::Detail(detail) = view.render("") else {
        panic!("expected a detail view");
    };
    assert!(
        detail.markdown.contains("- id: plugin ID"),
        "{}",
        detail.markdown
    );
}

#[test]
fn duplicates_and_incompatible_plugins_are_problems() {
    let dir = tempfile::tempdir().expect("tempdir");
    hello(&dir.path().join("a"), &json!({}));
    hello(&dir.path().join("b"), &json!({}));
    hello(&dir.path().join("future"), &json!({}));
    let manifest = fs::read_to_string(dir.path().join("future").join(MANIFEST_FILE)).expect("read");
    let manifest = manifest
        .replace("acme.hello", "acme.future")
        .replace("^1.0.0", "^2.0.0");
    write(&dir.path().join("future"), MANIFEST_FILE, &manifest);
    let broker = Arc::new(Broker::open(&dir.path().join("data"), "/".into()).expect("broker"));
    let plugins = Plugins::new(
        HostConfig::new("/nonexistent"),
        broker,
        Arc::new(FakeUi::default()),
    );
    plugins.load(&[dir.path().to_path_buf()]);
    assert_eq!(plugins.loaded(), [hello_id()]);
    let problems: Vec<String> = plugins
        .problems()
        .iter()
        .map(|problem| problem.problems.join("; "))
        .collect();
    assert_eq!(
        problems,
        [
            format!(
                "id: acme.hello is already loaded from {}",
                dir.path().join("a").display()
            ),
            "engine: needs plugin API ^2.0.0, this Glinto provides 1.0.0".to_owned(),
        ]
    );
}

#[test]
fn host_apis_go_through_the_broker() {
    let fixture = fixture(&json!({ "clipboard": ["write"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    // Declared and approved as a development plugin.
    assert_eq!(
        api.call(&plugin, "clipboard.copy", json!({ "text": "Hi" })),
        Ok(Value::Null)
    );
    assert_eq!(lock(&fixture.ui.clipboard).as_deref(), Some("Hi"));
    // Not declared.
    let denied = api
        .call(&plugin, "clipboard.readText", json!({}))
        .expect_err("not declared");
    assert_eq!(denied.code, ApiErrorCode::PermissionDenied);
    assert_eq!(
        denied.message,
        "clipboard (read) is not declared in the plugin's capabilities"
    );
    // Revoked by the user, and still revoked after the plugin loads again.
    fixture.broker.revoke(&plugin, "clipboard").expect("revoke");
    fixture.plugins.reload();
    let revoked = api
        .call(&plugin, "clipboard.copy", json!({ "text": "x" }))
        .expect_err("revoked");
    assert_eq!(
        revoked.message,
        "the user turned off clipboard for this plugin"
    );
    // Every decision is audited.
    let audit = fixture.broker.audit(Some(&plugin)).expect("audit");
    let allowed: Vec<bool> = audit.iter().map(|entry| entry.allowed).collect();
    assert_eq!(allowed, [true, false, false]);
    // Bad parameters and unknown APIs.
    assert_eq!(
        api.call(&plugin, "showHud", json!({ "title": 3 }))
            .expect_err("bad")
            .code,
        ApiErrorCode::InvalidArgument
    );
    assert_eq!(
        api.call(&plugin, "fs.readFile", json!({}))
            .expect_err("unknown")
            .code,
        ApiErrorCode::Unsupported
    );
}

#[test]
fn effects_during_a_run_become_its_outcome() {
    let fixture = fixture(&json!({}));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    api.begin(&plugin, "say-hello");
    assert_eq!(
        api.call(&plugin, "preferences", json!({})),
        Ok(json!({ "greeting": "Hello", "loud": false }))
    );
    api.call(&plugin, "showHud", json!({ "title": "Hello, Ada" }))
        .expect("hud");
    let effects = api.end(&plugin);
    assert_eq!(
        effects.outcome(ActionOutcome::Close),
        ActionOutcome::Hud {
            message: "Hello, Ada".into()
        }
    );
    // Outside a run the HUD shows right away.
    api.call(&plugin, "showHud", json!({ "title": "Later" }))
        .expect("hud");
    assert_eq!(*lock(&fixture.ui.huds), ["Later"]);
    let environment = api.call(&plugin, "environment", json!({})).expect("env");
    assert_eq!(environment["pluginId"], "acme.hello");
    assert_eq!(environment["apiVersion"], "1.0.0");
}

#[test]
fn a_missing_host_fails_with_a_message() {
    let fixture = fixture(&json!({}));
    let provider = fixture.plugins.provider();
    let items = provider.items();
    let say = items
        .iter()
        .find(|item| item.id.as_str() == "plugins:acme.hello/say-hello")
        .expect("item");
    let outcome = provider
        .perform(say, RUN, &ActionContext::default())
        .expect("perform")
        .into_action();
    assert!(
        matches!(
            &outcome,
            Some(ActionOutcome::Toast { style: ToastStyle::Failure, message })
                if message.starts_with("Plugins are not available: cannot start")
        ),
        "{outcome:?}"
    );
}

#[test]
fn reload_reports_what_loaded() {
    let fixture = fixture(&json!({}));
    let provider = fixture.plugins.provider();
    let items = provider.items();
    let reload = items.last().expect("reload item");
    let outcome = provider
        .perform(reload, RELOAD, &ActionContext::default())
        .expect("perform")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::Hud {
            message: "1 plugin loaded, 1 with problems".into()
        })
    );
}
