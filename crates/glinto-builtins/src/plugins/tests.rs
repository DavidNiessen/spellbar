use std::fs;
use std::sync::Mutex;

use glinto_core::ActionOutcome;
use glinto_plugin::ipc::ApiErrorCode;
use serde_json::json;

use super::*;

#[derive(Default)]
struct FakeUi {
    clipboard: Mutex<Option<String>>,
    huds: Mutex<Vec<String>>,
    changes: Mutex<usize>,
    /// Answers to give to questions, the next first.
    answers: Mutex<Vec<Option<&'static str>>>,
    questions: Mutex<Vec<String>>,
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
    fn ask(&self, question: &Question) -> Option<String> {
        lock(&self.questions).push(question.title.clone());
        let mut answers = lock(&self.answers);
        if answers.is_empty() {
            None
        } else {
            answers.remove(0).map(str::to_owned)
        }
    }
}

fn stores(dir: &Path) -> Stores {
    Stores {
        data: dir.join("data"),
        cache: dir.join("cache"),
        secrets: Arc::new(MemorySecrets::default()),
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
        stores(dir.path()),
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
            "plugins:acme.hello/sync",
            "plugins:reload",
        ],
    );
    let say = &items[1];
    assert_eq!(say.title, "Say Hello");
    assert_eq!(say.subtitle.as_deref(), Some("Hello"));
    assert_eq!(say.keywords, ["greet", "Hello"]);
    assert_eq!(say.arguments[0].placeholder, "Name");
    assert!(!say.arguments[0].required);
    assert_eq!(say.actions[0].title, "Run Command");
    assert_eq!(items[2].actions[0].title, "Open Command");
    assert_eq!(items[3].actions[0].title, "Run Now");
    assert_eq!(
        items[3].accessories,
        [Accessory::Tag {
            text: "Background".into()
        }]
    );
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
        stores(dir.path()),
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
fn capabilities_are_asked_for_on_first_use() {
    let fixture = fixture(&json!({ "clipboard": ["write"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    let copy = || api.call(&plugin, "clipboard.copy", json!({ "text": "Hi" }));
    // Outside a command the user started nothing is asked, and nothing is allowed.
    assert_eq!(
        copy().expect_err("not approved").code,
        ApiErrorCode::PermissionDenied
    );
    assert!(lock(&fixture.ui.questions).is_empty());
    api.begin(&plugin, "say-hello", false);
    // Allow once: allowed now, asked again next time.
    *lock(&fixture.ui.answers) = vec![Some("once"), None, Some("always")];
    assert_eq!(copy(), Ok(Value::Null));
    assert_eq!(lock(&fixture.ui.clipboard).as_deref(), Some("Hi"));
    // Dismissed: refused, not remembered.
    assert!(copy().is_err());
    // Always: allowed and not asked again.
    assert_eq!(copy(), Ok(Value::Null));
    assert_eq!(copy(), Ok(Value::Null));
    assert_eq!(
        *lock(&fixture.ui.questions),
        ["Allow “Hello” to change the clipboard?"; 3]
    );
    // Not declared: refused without asking.
    let denied = api
        .call(&plugin, "clipboard.readText", json!({}))
        .expect_err("not declared");
    assert_eq!(
        denied.message,
        "clipboard (read) is not declared in the plugin's capabilities"
    );
    assert_eq!(lock(&fixture.ui.questions).len(), 3);
    api.end(&plugin);
    // Approvals survive a reload; a scheduled run may use them.
    fixture.plugins.reload();
    api.begin(&plugin, "sync", true);
    assert_eq!(copy(), Ok(Value::Null));
    api.end(&plugin);
    // Every decision is audited.
    let audit = fixture.broker.audit(Some(&plugin)).expect("audit");
    assert!(audit.iter().any(|entry| entry.allowed));
    assert!(audit.iter().any(|entry| !entry.allowed));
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
fn denying_is_remembered_and_can_be_changed_in_the_settings() {
    let fixture = fixture(&json!({ "clipboard": ["write"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    let copy = || api.call(&plugin, "clipboard.copy", json!({ "text": "Hi" }));
    let state = || fixture.plugins.extensions()[0].capabilities[0].state;
    assert_eq!(state(), CapabilityState::Ask);
    api.begin(&plugin, "say-hello", false);
    *lock(&fixture.ui.answers) = vec![Some("deny")];
    assert_eq!(
        copy().expect_err("denied").message,
        "the user turned off clipboard for this plugin"
    );
    // Not asked again.
    assert!(copy().is_err());
    assert_eq!(lock(&fixture.ui.questions).len(), 1);
    assert_eq!(state(), CapabilityState::Denied);
    fixture
        .plugins
        .set_capability(&plugin, "clipboard", CapabilityState::Allowed)
        .expect("allow");
    assert_eq!(state(), CapabilityState::Allowed);
    assert_eq!(copy(), Ok(Value::Null));
    fixture
        .plugins
        .set_capability(&plugin, "clipboard", CapabilityState::Ask)
        .expect("ask");
    assert_eq!(state(), CapabilityState::Ask);
    assert!(copy().is_err(), "asked again and dismissed");
    assert_eq!(lock(&fixture.ui.questions).len(), 2);
    api.end(&plugin);
    assert!(
        fixture
            .plugins
            .set_capability(&plugin, "network", CapabilityState::Allowed)
            .is_err(),
        "only declared capabilities"
    );
}

#[test]
fn effects_during_a_run_become_its_outcome() {
    let fixture = fixture(&json!({}));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    api.begin(&plugin, "say-hello", false);
    assert_eq!(
        api.call(&plugin, "preferences", json!({})),
        Ok(json!({ "greeting": "Hello", "loud": false }))
    );
    api.call(&plugin, "showHud", json!({ "title": "Hello, Ada" }))
        .expect("hud");
    let environment = api.call(&plugin, "environment", json!({})).expect("env");
    assert_eq!(environment["commandName"], "say-hello");
    assert_eq!(environment["launchType"], "userInitiated");
    let effects = api.end(&plugin);
    let outcome = fixture
        .plugins
        .finish(&plugin, "say-hello", effects)
        .and_then(Outcome::into_action);
    assert_eq!(
        outcome,
        Some(ActionOutcome::Hud {
            message: "Hello, Ada".into()
        })
    );
    // Outside a run the HUD shows right away.
    api.call(&plugin, "showHud", json!({ "title": "Later" }))
        .expect("hud");
    assert_eq!(*lock(&fixture.ui.huds), ["Later"]);
    let environment = api.call(&plugin, "environment", json!({})).expect("env");
    assert_eq!(environment["pluginId"], "acme.hello");
    assert_eq!(environment["apiVersion"], "1.0.0");
    // A form's rejection keeps it open with the messages.
    api.begin(&plugin, "greetings", false);
    api.call(
        &plugin,
        "form.reject",
        json!({ "errors": { "title": "Too short" } }),
    )
    .expect("reject");
    let effects = api.end(&plugin);
    let Some(Some(ActionOutcome::Invalid { errors })) = fixture
        .plugins
        .finish(&plugin, "greetings", effects)
        .map(Outcome::into_action)
    else {
        panic!("expected invalid values");
    };
    assert_eq!(errors.field("title"), Some("Too short"));
}

#[test]
fn background_commands_report_their_subtitle() {
    let fixture = fixture(&json!({}));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    api.begin(&plugin, "sync", true);
    api.call(
        &plugin,
        "updateCommandMetadata",
        json!({ "subtitle": "3 open" }),
    )
    .expect("metadata");
    // Scheduled runs show nothing in the bar.
    api.call(&plugin, "showToast", json!({ "title": "Synced" }))
        .expect("toast");
    let effects = api.end(&plugin);
    assert!(effects.toast.is_none());
    let items = fixture.plugins.provider().items();
    let sync = items
        .iter()
        .find(|item| item.id.as_str() == "plugins:acme.hello/sync")
        .expect("sync");
    assert_eq!(sync.subtitle.as_deref(), Some("3 open"));
}

#[test]
fn missing_preferences_are_asked_for_before_the_first_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().join("hello");
    hello(&folder, &json!({}));
    let manifest = fs::read_to_string(folder.join(MANIFEST_FILE)).expect("read");
    let mut manifest: Value = serde_json::from_str(&manifest).expect("json");
    manifest["preferences"]
        .as_array_mut()
        .expect("preferences")
        .push(json!({ "name": "token", "type": "password", "title": "Token", "required": true }));
    write(&folder, MANIFEST_FILE, &manifest.to_string());
    let broker = Arc::new(Broker::open(&dir.path().join("data"), "/".into()).expect("broker"));
    let secrets = Arc::new(MemorySecrets::default());
    let plugins = Plugins::new(
        HostConfig::new("/nonexistent"),
        broker,
        Arc::new(FakeUi::default()),
        Stores {
            data: dir.path().join("data"),
            cache: dir.path().join("cache"),
            secrets: secrets.clone(),
        },
    );
    plugins.load(std::slice::from_ref(&folder));
    let provider = plugins.provider();
    let items = provider.items();
    let say = items
        .iter()
        .find(|item| item.id.as_str() == "plugins:acme.hello/say-hello")
        .expect("item");
    let Outcome::Push(mut form) = provider
        .perform(say, RUN, &ActionContext::default())
        .expect("perform")
    else {
        panic!("expected the preferences form");
    };
    let View::Form(view) = form.render("") else {
        panic!("expected a form");
    };
    let ids: Vec<&str> = view.inputs().filter_map(|field| field.id()).collect();
    assert_eq!(ids, ["greeting", "token", "say-hello:loud"]);
    // Saving without the token keeps the form open.
    let context = ActionContext {
        form: Some(FormValues::new().with("token", "")),
        ..ActionContext::default()
    };
    let outcome = form.perform("", "save", &context).expect("save");
    assert!(
        matches!(outcome.into_action(), Some(ActionOutcome::Invalid { .. })),
        "a required value is missing"
    );
    // With it the command runs (and fails here, without a host).
    let context = ActionContext {
        form: Some(FormValues::new().with("token", "s3cret")),
        ..ActionContext::default()
    };
    let outcome = form.perform("", "save", &context).expect("save");
    assert!(
        matches!(
            outcome.into_action(),
            Some(ActionOutcome::Toast {
                style: ToastStyle::Failure,
                ..
            })
        ),
        "the command ran"
    );
    assert_eq!(
        secrets.get("plugin/acme.hello//token"),
        Ok(Some("s3cret".into())),
        "passwords go to the secret store"
    );
    let extension = &plugins.extensions()[0];
    let plugin_fields: Vec<&str> = extension
        .preferences
        .inputs()
        .filter_map(|field| field.id())
        .collect();
    assert_eq!(plugin_fields, ["greeting", "token"]);
    assert_eq!(extension.commands[0].name, "say-hello");
    let command_fields: Vec<&str> = extension.commands[0]
        .preferences
        .inputs()
        .filter_map(|field| field.id())
        .collect();
    assert_eq!(command_fields, ["say-hello:loud"]);
    assert_eq!(extension.commands[2].mode, "background");
    assert_eq!(extension.commands[2].interval_secs, Some(3600));
    plugins
        .save_preferences(
            &hello_id(),
            Some("say-hello"),
            &FormValues::new().with("say-hello:loud", true),
        )
        .expect("save");
    let values = plugins.inner.api.preferences.values(
        &plugins.package(&hello_id()).expect("package"),
        Some("say-hello"),
    );
    assert_eq!(values["loud"], true);
    assert_eq!(values["token"], "s3cret");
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
