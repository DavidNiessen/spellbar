use std::fs;
use std::sync::Mutex;

use serde_json::json;
use spellbar_core::ActionOutcome;
use spellbar_core::protocol::widget::{WidgetBody, WidgetSize};
use spellbar_plugin::ipc::ApiErrorCode;

use super::*;

#[derive(Default)]
struct FakeUi {
    clipboard: Mutex<Option<String>>,
    huds: Mutex<Vec<String>>,
    changes: Mutex<usize>,
    /// Answers to give to questions, the next first.
    answers: Mutex<Vec<Option<&'static str>>>,
    questions: Mutex<Vec<String>>,
    /// Web requests, by method and URL.
    requests: Mutex<Vec<String>>,
    /// The features of AI requests, and calls cancelled.
    ai: Mutex<Vec<String>>,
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
    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        lock(&self.requests).push(format!("{} {}", request.method, request.url));
        if request.url.contains("offline") {
            return Err("no route to host".into());
        }
        Ok(HttpResponse {
            url: request.url.clone(),
            status: 201,
            status_text: "Created".into(),
            headers: Vec::new(),
            body: b"hello".to_vec(),
        })
    }
    fn ai_generate(
        &self,
        request: spellbar_ai::agent::Request,
        mut sink: spellbar_ai::Sink,
    ) -> Result<u64, String> {
        lock(&self.ai).push(request.feature.clone().unwrap_or_default());
        let prompt = request
            .messages
            .last()
            .map(|message| message.content.clone());
        sink(spellbar_ai::StreamEvent::Token("You said: ".into()));
        sink(spellbar_ai::StreamEvent::Token(prompt.unwrap_or_default()));
        sink(spellbar_ai::StreamEvent::Done(
            spellbar_ai::ipc::Outcome::Finished {
                reason: spellbar_ai::ipc::FinishReason::Stop,
                usage: spellbar_ai::ipc::Usage::default(),
                tool_calls: Vec::new(),
            },
        ));
        Ok(42)
    }
    fn ai_cancel(&self, call: u64) {
        lock(&self.ai).push(format!("cancel {call}"));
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
            "engine: needs plugin API ^2.0.0, this Spellbar provides 1.0.0".to_owned(),
        ]
    );
}

#[test]
fn system_stats_need_their_capability() {
    let undeclared = fixture(&json!({}));
    let plugin = hello_id();
    let api = &undeclared.plugins.inner.api;
    api.begin(&plugin, "say-hello", false);
    let denied = api
        .call(&plugin, "system.stats", json!({}))
        .expect_err("not declared");
    assert_eq!(denied.code, ApiErrorCode::PermissionDenied);
    api.end(&plugin);

    let declared = fixture(&json!({ "system.stats": true }));
    let api = &declared.plugins.inner.api;
    api.begin(&plugin, "say-hello", false);
    *lock(&declared.ui.answers) = vec![Some("always")];
    // The reading may fail on a machine without /proc; the broker allowed it either way.
    if let Ok(stats) = api.call(&plugin, "system.stats", json!({})) {
        assert!(stats["timestamp"].as_u64().is_some_and(|ms| ms > 0));
        assert!(stats.get("cpu").is_some() && stats.get("network").is_some());
    }
    assert_eq!(
        *lock(&declared.ui.questions),
        ["Allow “Hello” to see how busy your computer is?"]
    );
    api.end(&plugin);
}

#[test]
fn hidden_folders_and_revoked_plugins_do_not_load() {
    let dir = tempfile::tempdir().expect("tempdir");
    hello(&dir.path().join(".staging-1"), &json!({}));
    let broker = Arc::new(Broker::open(&dir.path().join("data"), "/".into()).expect("broker"));
    let plugins = Plugins::new(
        HostConfig::new("/nonexistent"),
        broker,
        Arc::new(FakeUi::default()),
        stores(dir.path()),
    );
    plugins.load(&[dir.path().to_path_buf()]);
    assert!(plugins.loaded().is_empty());
    assert!(plugins.problems().is_empty());
    hello(&dir.path().join("acme.hello"), &json!({}));
    plugins.reload();
    assert_eq!(plugins.loaded(), [hello_id()]);
    plugins.set_blocked([(hello_id(), "leaks tokens".to_owned())].into());
    assert!(plugins.loaded().is_empty());
    assert_eq!(
        plugins.problems()[0].problems,
        ["its marketplace withdrew this version: leaks tokens"]
    );
    plugins.set_blocked(BTreeMap::new());
    assert_eq!(plugins.loaded(), [hello_id()]);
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
        "clipboard is turned off for this plugin in Settings › Extensions"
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

#[test]
fn web_requests_are_audited_with_method_status_and_size_but_no_body() {
    let fixture = fixture(&json!({ "network": ["api.example.com", "offline.example.com"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    fixture
        .plugins
        .set_capability(&plugin, "network", CapabilityState::Allowed)
        .expect("allow");
    api.begin(&plugin, "say-hello", false);
    let fetch = |url: &str, method: &str| {
        api.call(
            &plugin,
            "fetch",
            json!({ "url": url, "method": method, "body": "c2VjcmV0" }),
        )
    };
    let answer = fetch("https://api.example.com/items?q=1", "post").expect("fetch");
    assert_eq!(answer["status"], 201);
    assert!(fetch("https://offline.example.com/", "GET").is_err());
    assert_eq!(
        fetch("https://other.example.com/", "GET")
            .expect_err("not declared")
            .code,
        ApiErrorCode::PermissionDenied
    );
    assert!(fetch("https://api.example.com/", "GET\r\nX").is_err());
    api.end(&plugin);
    assert_eq!(
        *lock(&fixture.ui.requests),
        [
            "POST https://api.example.com/items?q=1",
            "GET https://offline.example.com/"
        ]
    );
    let page = fixture
        .plugins
        .audit(&spellbar_broker::AuditFilter::default(), 10)
        .expect("audit");
    // Newest first: the refused host, the failed request, the answered one.
    assert_eq!(page.len(), 3);
    assert_eq!(page[0].detail, "other.example.com");
    assert!(!page[0].allowed);
    assert_eq!(page[0].method.as_deref(), Some("GET"));
    assert_eq!(page[1].error.as_deref(), Some("no route to host"));
    assert_eq!(page[1].status, None);
    let answered = &page[2];
    assert_eq!(
        (
            answered.detail.as_str(),
            answered.method.as_deref(),
            answered.status,
            answered.bytes
        ),
        ("api.example.com", Some("POST"), Some(201), Some(5))
    );
    let json = serde_json::to_string(answered).expect("json");
    assert!(!json.contains("c2VjcmV0") && !json.contains("aGVsbG8") && !json.contains("q=1"));
}

#[test]
fn the_privacy_report_shows_grants_uses_data_and_schedules() {
    let fixture = fixture(&json!({ "clipboard": ["write"], "network": ["api.example.com"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    fixture
        .plugins
        .set_capability(&plugin, "clipboard", CapabilityState::Allowed)
        .expect("allow");
    api.begin(&plugin, "say-hello", false);
    api.call(&plugin, "clipboard.copy", json!({ "text": "Hi" }))
        .expect("copy");
    api.call(
        &plugin,
        "storage.set",
        json!({ "key": "greeting", "value": "Hello" }),
    )
    .expect("store");
    api.call(&plugin, "cache.set", json!({ "key": "k", "value": "v" }))
        .expect("cache");
    api.end(&plugin);

    let report = fixture.plugins.privacy();
    let hello = report
        .iter()
        .find(|entry| entry.id == plugin)
        .expect("hello");
    assert!(hello.loaded && !hello.user_disabled);
    let capability = |key: &str| {
        hello
            .capabilities
            .iter()
            .find(|capability| capability.key == key)
            .expect("declared")
    };
    let clipboard = capability("clipboard");
    assert_eq!(clipboard.state, CapabilityState::Allowed);
    assert_eq!(
        clipboard.granted.as_deref(),
        Some("Copy text to the clipboard")
    );
    assert!(clipboard.last_used.is_some() && clipboard.last_allowed.is_some());
    let network = capability("network");
    assert_eq!(network.state, CapabilityState::Ask);
    assert_eq!(
        network.declared.as_deref(),
        Some("Connect to api.example.com")
    );
    assert_eq!(network.granted, None);
    assert_eq!(network.last_used, None);
    assert!(hello.storage_bytes > 0 && hello.cache_bytes > 0);
    let sync = &hello.scheduled[0];
    assert_eq!(
        (sync.name.as_str(), sync.mode, sync.interval_secs),
        ("sync", "background", Some(3600))
    );
    assert!(sync.next_run_secs.is_some_and(|secs| secs <= 10));
    assert_eq!(sync.last_run, None);

    // A scheduled run is recorded, failed or not.
    fixture.plugins.run_scheduled(&Job {
        plugin: plugin.clone(),
        command: "sync".into(),
    });
    let report = fixture.plugins.privacy();
    let run = report[0].scheduled[0].last_run.clone().expect("ran");
    assert!(run.error.is_some(), "there is no plugin host in tests");

    fixture.plugins.clear_data(&plugin).expect("clear");
    let report = fixture.plugins.privacy();
    assert_eq!((report[0].storage_bytes, report[0].cache_bytes), (0, 0));
    assert_eq!(
        api.call(&plugin, "storage.get", json!({ "key": "greeting" })),
        Ok(Value::Null)
    );
    // The approval stays.
    assert!(
        report[0]
            .capabilities
            .iter()
            .any(|capability| capability.key == "clipboard"
                && capability.state == CapabilityState::Allowed)
    );

    // A plugin that is gone still shows with what the log and the approvals know.
    fixture.plugins.load(&[]);
    let report = fixture.plugins.privacy();
    assert_eq!(report.len(), 1);
    assert!(!report[0].loaded);
    assert_eq!(report[0].name, "acme.hello");
    assert_eq!(report[0].capabilities[0].state, CapabilityState::Allowed);
    let mut exported = Vec::new();
    assert!(
        fixture
            .plugins
            .export_audit(&spellbar_broker::AuditFilter::default(), &mut exported)
            .expect("export")
            >= 1
    );
    assert!(fixture.plugins.audit_size() > 0);

    // Forgetting its approvals leaves only what the log knows: nothing granted.
    fixture.plugins.forget_approvals(&plugin).expect("forget");
    let report = fixture.plugins.privacy();
    assert!(
        report[0]
            .capabilities
            .iter()
            .all(|capability| capability.granted.is_none())
    );
}

#[test]
fn turned_off_plugins_leave_root_search_and_do_not_run() {
    let fixture = fixture(&json!({}));
    let plugin = hello_id();
    let titles = |plugins: &Plugins| -> Vec<String> {
        plugins
            .provider()
            .items()
            .iter()
            .map(|item| item.title.clone())
            .collect()
    };
    assert!(titles(&fixture.plugins).contains(&"Say Hello".to_owned()));
    let changes = *lock(&fixture.ui.changes);
    fixture.plugins.set_disabled(&["acme.hello".to_owned()]);
    assert!(fixture.plugins.is_disabled(&plugin));
    assert!(!titles(&fixture.plugins).contains(&"Say Hello".to_owned()));
    assert!(*lock(&fixture.ui.changes) > changes);
    let Outcome::Action(ActionOutcome::Toast { message, .. }) =
        fixture.plugins.start(&plugin, "say-hello", Map::new())
    else {
        panic!("refused")
    };
    assert!(message.contains("turned off"), "{message}");
    assert!(fixture.plugins.privacy()[0].user_disabled);
    assert!(fixture.plugins.extensions()[0].user_disabled);
    // Not on the timetable any more.
    assert!(
        fixture.plugins.privacy()[0].scheduled[0]
            .next_run_secs
            .is_none()
    );
    fixture.plugins.set_disabled(&[]);
    assert!(titles(&fixture.plugins).contains(&"Say Hello".to_owned()));
    assert!(
        fixture.plugins.privacy()[0].scheduled[0]
            .next_run_secs
            .is_some()
    );
}

#[test]
fn a_view_in_the_bar_may_ask_after_its_run_ended() {
    let fixture = fixture(&json!({ "clipboard": ["write"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    let copy = || api.call(&plugin, "clipboard.copy", json!({ "text": "Hi" }));
    *lock(&fixture.ui.answers) = vec![Some("once"), Some("once")];
    // A widget's calls never ask.
    let widget = Arc::new(ViewState::new(
        json!({ "type": "list", "props": {}, "children": [] }),
        ViewKind::Widget,
        fixture.folder.join("hello"),
    ));
    lock(&api.views).insert((plugin.clone(), 3), widget);
    assert!(copy().is_err());
    assert!(lock(&fixture.ui.questions).is_empty());
    // A view the user opened loads after its run returned, and its calls may ask.
    let bar = Arc::new(ViewState::new(
        json!({ "type": "list", "props": {}, "children": [] }),
        ViewKind::Bar,
        fixture.folder.join("hello"),
    ));
    lock(&api.views).insert((plugin.clone(), 7), bar);
    assert_eq!(copy(), Ok(Value::Null));
    assert_eq!(lock(&fixture.ui.questions).len(), 1);
    // Once it closed, nothing asks.
    lock(&api.views).remove(&(plugin.clone(), 7));
    assert!(copy().is_err());
    assert_eq!(lock(&fixture.ui.questions).len(), 1);
}

#[test]
fn toasts_after_an_action_returned_show_with_the_view_while_it_is_open() {
    let fixture = fixture(&json!({}));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    let root = fixture.folder.join("hello");
    let state = Arc::new(ViewState::new(
        json!({ "type": "list", "props": {}, "children": [] }),
        ViewKind::Bar,
        root,
    ));
    lock(&api.views).insert((plugin.clone(), 7), Arc::clone(&state));
    let host = spellbar_core::ViewHost::default();
    let shown = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&shown);
    host.set_toast_listener(move |_, toast| {
        lock(&seen).push(toast.map(|(style, text)| (style, text.to_owned())));
        true
    });
    let live = Arc::new(LiveView::new(plugin.clone(), "greetings", None, 7, state));
    let handle = host.open(Box::new(PluginViewController::new(
        fixture.plugins.clone(),
        live,
        "Greetings",
    )));
    api.call(
        &plugin,
        "showToast",
        json!({ "title": "Saved", "message": "3 items", "style": "success" }),
    )
    .expect("toast");
    api.call(&plugin, "hideToast", json!({})).expect("hide");
    assert_eq!(
        *lock(&shown),
        [
            Some((ToastStyle::Success, "Saved: 3 items".to_owned())),
            None
        ]
    );
    assert!(lock(&fixture.ui.huds).is_empty());
    // Once the view closed, the HUD shows it.
    host.close(handle.id);
    api.call(
        &plugin,
        "showToast",
        json!({ "title": "Late", "style": "failure" }),
    )
    .expect("toast");
    assert_eq!(*lock(&fixture.ui.huds), ["failure: Late"]);
}

/// A plugin with a template widget and a canvas widget.
fn widgets_plugin(root: &Path) {
    write(
        root,
        MANIFEST_FILE,
        &json!({
            "id": "acme.widgets",
            "name": "Widgets",
            "version": "1.0.0",
            "description": "Shows things.",
            "author": "acme",
            "engine": "^1.0.0",
            "capabilities": { "network": ["api.example.com"] },
            "commands": [],
            "widgets": [
                { "name": "stars", "title": "Stars", "sizes": ["small", "medium"], "interval": "5m" },
                { "name": "orbit", "title": "Orbit", "kind": "canvas", "entry": "assets/orbit/index.html", "sizes": ["medium"] }
            ]
        })
        .to_string(),
    );
    write(root, "dist/widgets/stars.js", "export default () => null;");
    write(
        root,
        "assets/orbit/index.html",
        "<!doctype html><canvas></canvas>",
    );
}

#[test]
fn widgets_drawn_before_their_plugin_loaded_are_drawn_again() {
    let fixture = fixture(&json!({}));
    let plugin = PluginId::parse("acme.widgets").expect("id");
    let redrawn = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&redrawn);
    fixture
        .plugins
        .on_widget_changed(move |instance| lock(&seen).push(instance.to_owned()));
    // At start a desktop widget can be drawn before the plugins are read.
    let content = fixture
        .plugins
        .render_widget("w1", &plugin, "orbit", WidgetSize::Medium, false);
    assert!(
        serde_json::to_string(&content.body)
            .expect("json")
            .contains("is not loaded")
    );
    widgets_plugin(&fixture.folder.join("widgets"));
    fixture.plugins.load(std::slice::from_ref(&fixture.folder));
    assert_eq!(*lock(&redrawn), ["w1"]);
    // Only once.
    fixture.plugins.reload();
    assert_eq!(*lock(&redrawn), ["w1"]);
}

#[test]
fn widgets_are_listed_and_canvas_frames_get_a_narrow_api() {
    let fixture = fixture(&json!({}));
    widgets_plugin(&fixture.folder.join("widgets"));
    fixture.plugins.load(std::slice::from_ref(&fixture.folder));
    let plugin = PluginId::parse("acme.widgets").expect("id");

    let catalog = fixture.plugins.widget_catalog();
    let ids: Vec<_> = catalog.iter().map(|info| info.id.as_str()).collect();
    assert_eq!(
        ids,
        ["plugin:acme.widgets/stars", "plugin:acme.widgets/orbit"]
    );
    assert!(catalog[1].canvas && !catalog[0].canvas);
    assert_eq!(
        fixture.plugins.widget_interval(&plugin, "stars"),
        Some(Duration::from_mins(5))
    );

    // The canvas widget renders as its frame's path, served from its entry's folder.
    let content = fixture
        .plugins
        .render_widget("w1", &plugin, "orbit", WidgetSize::Medium, false);
    assert_eq!(
        serde_json::to_value(&content.body).expect("json"),
        json!({ "type": "canvas", "path": "acme.widgets/orbit/index.html" })
    );
    let folder = fixture
        .plugins
        .canvas_folder(&plugin, "orbit")
        .expect("folder");
    assert!(folder.ends_with("assets/orbit"));
    assert!(fixture.plugins.canvas_folder(&plugin, "stars").is_none());

    // A template widget whose host cannot start says so on its card.
    let content = fixture
        .plugins
        .render_widget("w2", &plugin, "stars", WidgetSize::Large, false);
    assert!(matches!(content.body, WidgetBody::Empty(_)), "{content:?}");

    // The frame's API: storage works, anything else is refused.
    fixture
        .plugins
        .canvas_call(
            &plugin,
            "orbit",
            "storage.set",
            json!({ "key": "k", "value": "v" }),
        )
        .expect("set");
    assert_eq!(
        fixture
            .plugins
            .canvas_call(&plugin, "orbit", "storage.get", json!({ "key": "k" }))
            .expect("get"),
        json!("v")
    );
    let refused = |method: &str, params: Value| {
        fixture
            .plugins
            .canvas_call(&plugin, "orbit", method, params)
            .expect_err(method)
    };
    assert!(refused("clipboard.copy", json!({ "text": "x" })).contains("not available"));
    assert!(refused("open", json!({ "url": "file:///etc/passwd" })).starts_with("InvalidArgument"));
    // Background runs never ask: the undecided network capability is refused.
    assert!(
        refused(
            "fetch",
            json!({ "url": "https://api.example.com/", "method": "GET" })
        )
        .starts_with("PermissionDenied"),
    );
    assert!(lock(&fixture.ui.questions).is_empty());
    fixture
        .plugins
        .canvas_call(
            &plugin,
            "orbit",
            "open",
            json!({ "url": "https://example.com/" }),
        )
        .expect("web links open");
    assert!(
        fixture
            .plugins
            .canvas_call(&plugin, "stars", "storage.get", json!({ "key": "k" }))
            .is_err(),
        "template widgets have no frame"
    );
}

#[test]
fn plugin_tools_ask_for_their_capabilities_with_the_call() {
    use crate::ai::tools::{Policy, ToolProvider};

    let fixture = fixture(&json!({}));
    let root = fixture.folder.join("issues");
    write(
        &root,
        MANIFEST_FILE,
        &json!({
            "id": "acme.issues",
            "name": "Issues",
            "version": "1.0.0",
            "description": "Issues.",
            "author": "acme",
            "engine": "^1.0.0",
            "capabilities": { "ai.tools": true, "network": ["api.example.com"], "clipboard": ["write"] },
            "tools": [{
                "name": "create-issue",
                "title": "Create Issue",
                "description": "Creates an issue.",
                "input": { "type": "object", "properties": { "title": { "type": "string" } } },
                "capabilities": ["network"],
                "approval": "ask"
            }]
        })
        .to_string(),
    );
    write(
        &root,
        "dist/tools/create-issue.js",
        "export default async () => 'ok';",
    );
    fixture.plugins.load(std::slice::from_ref(&fixture.folder));
    let provider = tools::PluginTools(fixture.plugins.clone());
    let offered = provider.tools();
    assert_eq!(offered.len(), 1);
    let tool = &offered[0];
    assert_eq!(tool.key, "plugin:acme.issues/create-issue");
    assert_eq!(tool.spec.name, "issues_create_issue");
    assert_eq!(tool.default_policy, Policy::Ask);
    assert_eq!(tool.capabilities, ["Connect to api.example.com"]);
    let consent = tool.consent.as_ref().expect("consent");
    assert_eq!(
        consent.pending(),
        [
            "Issues may connect to api.example.com",
            "Issues may offer tools to the on-device model"
        ]
    );
    // Not approved yet: the tool refuses to run without the card.
    let plugin = PluginId::parse("acme.issues").expect("id");
    assert!(
        fixture
            .plugins
            .run_tool(&plugin, "create-issue", &json!({}))
            .expect_err("pending")
            .contains("not approved")
    );
    consent.grant().expect("granted");
    assert!(consent.pending().is_empty());
    // Approved: it would run now (this fixture has no plugin host).
    let error = fixture
        .plugins
        .run_tool(&plugin, "create-issue", &json!({ "title": "Bug" }))
        .expect_err("no host");
    assert!(!error.contains("not approved"), "{error}");
    // Calls are audited under the tool's owner.
    let call = spellbar_ai::ipc::ToolCall {
        id: "call_1".into(),
        name: tool.spec.name.clone(),
        arguments: "{}".into(),
    };
    crate::ai::tools::ToolAudit::record(&fixture.plugins, tool, &call, false, None);
    let filter = spellbar_broker::AuditFilter {
        capability: Some("ai.tools".into()),
        ..spellbar_broker::AuditFilter::default()
    };
    let entries = fixture.plugins.audit(&filter, 10).expect("audit");
    assert_eq!(entries[0].plugin, "acme.issues");
    assert_eq!(entries[0].detail, "Create Issue");
    assert!(!entries[0].allowed);
    // Turned off: no longer offered.
    fixture.broker.revoke(&plugin, "ai.tools").expect("revoked");
    assert!(provider.tools().is_empty());
}

#[test]
fn websockets_go_through_the_broker_and_close_with_the_runtime() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut socket = tungstenite::accept(stream).expect("handshake");
        while let Ok(message) = socket.read() {
            if let tungstenite::Message::Text(text) = message {
                let _ = socket.send(tungstenite::Message::text(format!(
                    "echo {}",
                    text.as_str()
                )));
            }
        }
    });
    let fixture = fixture(&json!({ "network": ["127.0.0.1"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    fixture
        .plugins
        .set_capability(&plugin, "network", CapabilityState::Allowed)
        .expect("allow");
    api.begin(&plugin, "say-hello", false);
    assert_eq!(
        api.call(
            &plugin,
            "websocket.connect",
            json!({ "url": "wss://other.example.com" })
        )
        .expect_err("not declared")
        .code,
        ApiErrorCode::PermissionDenied
    );
    assert_eq!(
        api.call(
            &plugin,
            "websocket.connect",
            json!({ "url": "https://127.0.0.1" })
        )
        .expect_err("not a socket URL")
        .code,
        ApiErrorCode::InvalidArgument
    );
    let opened = api
        .call(
            &plugin,
            "websocket.connect",
            json!({ "url": format!("ws://127.0.0.1:{port}/") }),
        )
        .expect("connect");
    let id = opened["id"].as_u64().expect("an id");
    api.call(&plugin, "websocket.send", json!({ "id": id, "text": "hi" }))
        .expect("send");
    let received = api
        .call(
            &plugin,
            "websocket.receive",
            json!({ "id": id, "wait": 5000 }),
        )
        .expect("receive");
    assert_eq!(
        received["events"],
        json!([{ "type": "message", "text": "echo hi" }])
    );
    api.end(&plugin);

    // Turning the plugin off ends its connections.
    fixture.plugins.set_disabled(&[plugin.to_string()]);
    assert_eq!(api.sockets.count(&plugin), 0);
    server.join().expect("server");

    let page = fixture
        .plugins
        .audit(&spellbar_broker::AuditFilter::default(), 10)
        .expect("audit");
    assert_eq!(page[0].method.as_deref(), Some("WEBSOCKET"));
    assert_eq!(page[0].status, Some(101));
    assert!(!page[1].allowed, "the undeclared host");
}

#[test]
fn ai_answers_stream_with_the_extensions_provider_choice() {
    let fixture = fixture(&json!({ "ai": true }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    api.begin(&plugin, "say-hello", false);
    // Not decided yet, and the question is dismissed: refused.
    assert_eq!(
        api.call(&plugin, "ai.ask", json!({ "prompt": "Hello" }))
            .expect_err("not allowed")
            .code,
        ApiErrorCode::PermissionDenied
    );
    fixture
        .plugins
        .set_capability(&plugin, "ai", CapabilityState::Allowed)
        .expect("allow");
    assert_eq!(
        api.call(&plugin, "ai.ask", json!({ "prompt": "" }))
            .expect_err("empty")
            .code,
        ApiErrorCode::InvalidArgument
    );
    let id = api
        .call(
            &plugin,
            "ai.ask",
            json!({ "prompt": "Hello", "creativity": 0.2 }),
        )
        .expect("asked")["id"]
        .clone();
    let next = api
        .call(&plugin, "ai.next", json!({ "id": id, "wait": 1000 }))
        .expect("next");
    assert_eq!(next, json!({ "text": "You said: Hello", "done": true }));
    api.end(&plugin);
    assert_eq!(*lock(&fixture.ui.ai), [ai::FEATURE]);
}

#[test]
fn sign_ins_need_the_provider_and_a_command_the_user_started() {
    let fixture = fixture(&json!({ "oauth": ["example.com"] }));
    let api = &fixture.plugins.inner.api;
    let plugin = hello_id();
    fixture
        .plugins
        .set_capability(&plugin, "oauth", CapabilityState::Allowed)
        .expect("allow");
    let client = |provider: &str, token_url: &str| {
        json!({ "client": {
            "provider": provider,
            "authorizeUrl": format!("https://{provider}/authorize"),
            "tokenUrl": token_url,
            "clientId": "spellbar",
        }})
    };
    let good = client("example.com", "https://api.example.com/token");
    assert_eq!(
        api.call(&plugin, "oauth.tokens", good.clone()),
        Ok(Value::Null)
    );
    assert_eq!(
        api.call(
            &plugin,
            "oauth.tokens",
            client("example.com", "https://example.net/token")
        )
        .expect_err("another host")
        .code,
        ApiErrorCode::InvalidArgument
    );
    assert_eq!(
        api.call(
            &plugin,
            "oauth.tokens",
            client("github.com", "https://github.com/token")
        )
        .expect_err("not declared")
        .code,
        ApiErrorCode::PermissionDenied
    );
    // A scheduled run cannot open the browser.
    api.begin(&plugin, "sync", true);
    let refused = api
        .call(&plugin, "oauth.authorize", good)
        .expect_err("background");
    assert_eq!(refused.code, ApiErrorCode::Failed);
    api.end(&plugin);
}
