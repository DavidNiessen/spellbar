//! The plugin host as the app drives it: protocol round trips, isolation, limits and crash
//! recovery, against the real `glinto-plugin-host` binary.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glinto_plugin::ipc::{ApiError, ApiErrorCode, Launch, Limits, RunErrorKind, RunOutcome};
use glinto_plugin::{ApiHandler, CommandMode, HostConfig, HostError, PluginHost, PluginId};
use serde_json::{Value, json};

/// Records every API call and answers like a small app.
#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<(String, String, Value)>>,
    logs: Mutex<Vec<(String, String, String)>>,
    disabled: Mutex<Vec<(String, String)>>,
}

impl Recorder {
    fn calls(&self) -> Vec<(String, String, Value)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl ApiHandler for Recorder {
    fn call(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value, ApiError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((plugin.to_string(), method.to_owned(), params));
        match method {
            "clipboard.copy" if plugin.as_str() == "test.denied" => Err(ApiError::new(
                ApiErrorCode::PermissionDenied,
                "test.denied may not write the clipboard",
            )),
            "preferences" => Ok(json!({ "greeting": "Hello" })),
            "environment" => Ok(json!({ "pluginId": plugin.as_str() })),
            "showHud" | "clipboard.copy" => Ok(Value::Null),
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("no API {method}"),
            )),
        }
    }

    fn log(&self, plugin: &PluginId, level: &str, message: &str) {
        self.logs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((plugin.to_string(), level.to_owned(), message.to_owned()));
    }

    fn disabled(&self, plugin: &PluginId, reason: &str) {
        self.disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((plugin.to_string(), reason.to_owned()));
    }
}

fn config() -> HostConfig {
    let mut config = HostConfig::new(env!("CARGO_BIN_EXE_glinto-plugin-host"));
    config
        .env
        .push(("GLINTO_PLUGIN_HOST_TEST_HOOKS".into(), "1".into()));
    config.backoff_min = Duration::from_millis(10);
    config.backoff_max = Duration::from_millis(40);
    config
}

fn host() -> (PluginHost, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    (PluginHost::new(config(), recorder.clone()), recorder)
}

fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("plugin ID")
}

fn limits() -> Limits {
    Limits {
        slice_ms: 150,
        timeout_ms: 3000,
        ..Limits::default()
    }
}

fn run(host: &PluginHost, plugin: &str, mode: CommandMode, source: &str) -> RunOutcome {
    run_with(host, plugin, mode, source, limits())
}

fn run_with(
    host: &PluginHost,
    plugin: &str,
    mode: CommandMode,
    source: &str,
    limits: Limits,
) -> RunOutcome {
    host.run(
        &id(plugin),
        "main",
        mode,
        source.to_owned(),
        limits,
        Launch {
            arguments: json!({ "name": "Ada" })
                .as_object()
                .cloned()
                .unwrap_or_default(),
        },
    )
    .expect("the host answers")
}

fn failure(outcome: &RunOutcome) -> (RunErrorKind, String) {
    match outcome {
        RunOutcome::Failed { error } => (error.kind, error.message.clone()),
        other => panic!("expected a failure, got {other:?}"),
    }
}

#[test]
fn a_no_view_command_calls_host_apis() {
    let (host, recorder) = host();
    let outcome = run(
        &host,
        "test.hello",
        CommandMode::NoView,
        r#"
        import { showHud, clipboard, getPreferenceValues, environment } from "@glinto/api";
        export default async function (props) {
            const { greeting } = getPreferenceValues();
            console.log("running", props.command, environment.pluginId);
            await clipboard.copy(`${greeting}, ${props.arguments.name}`);
            await showHud("Copied");
        }
        "#,
    );
    assert_eq!(outcome, RunOutcome::Done);
    let methods: Vec<(String, Value)> = recorder
        .calls()
        .into_iter()
        .map(|(plugin, method, params)| {
            assert_eq!(plugin, "test.hello");
            (method, params)
        })
        .collect();
    assert_eq!(
        methods,
        [
            ("environment".to_owned(), json!({})),
            ("preferences".to_owned(), json!({})),
            ("clipboard.copy".to_owned(), json!({ "text": "Hello, Ada" })),
            ("showHud".to_owned(), json!({ "title": "Copied" })),
        ]
    );
    let logs = recorder
        .logs
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert_eq!(
        logs,
        [(
            "test.hello".to_owned(),
            "log".to_owned(),
            "running main test.hello".to_owned()
        )]
    );
}

#[test]
fn denied_calls_reject_with_a_code() {
    let (host, recorder) = host();
    let outcome = run(
        &host,
        "test.denied",
        CommandMode::NoView,
        r#"
        import { showHud, clipboard } from "@glinto/api";
        export default async () => {
            try {
                await clipboard.copy("secret");
            } catch (error) {
                await showHud(`${error.code}: ${error.message}`);
            }
        };
        "#,
    );
    assert_eq!(outcome, RunOutcome::Done);
    assert_eq!(
        recorder.calls().last().map(|(_, _, params)| params.clone()),
        Some(json!({ "title": "PermissionDenied: test.denied may not write the clipboard" }))
    );
}

#[test]
fn a_view_command_returns_plain_data_and_runs_its_actions() {
    let (host, recorder) = host();
    let outcome = run(
        &host,
        "test.view",
        CommandMode::View,
        r#"
        import { clipboard } from "@glinto/api";
        export default () => ({
            type: "list",
            items: ["one", "two"].map((title) => ({
                title,
                actions: [{ title: "Copy", onAction: () => clipboard.copy(title) }],
            })),
        });
        "#,
    );
    let RunOutcome::View { view, content } = outcome else {
        panic!("expected a view, got {outcome:?}");
    };
    assert_eq!(
        content,
        json!({
            "type": "list",
            "items": [
                { "title": "one", "actions": [{ "title": "Copy", "onAction": 1 }] },
                { "title": "two", "actions": [{ "title": "Copy", "onAction": 2 }] },
            ]
        })
    );
    let plugin = id("test.view");
    assert_eq!(host.action(&plugin, view, 2, 1000), Ok(RunOutcome::Done));
    assert_eq!(
        recorder
            .calls()
            .last()
            .map(|(_, method, params)| (method.clone(), params.clone())),
        Some(("clipboard.copy".to_owned(), json!({ "text": "two" })))
    );
    host.release(&plugin, view);
    let gone = host.action(&plugin, view, 1, 1000).expect("answer");
    assert_eq!(failure(&gone).0, RunErrorKind::Exception);
    assert!(failure(&gone).1.contains("no longer available"), "{gone:?}");
}

#[test]
fn views_may_hold_no_other_functions() {
    let (host, _) = host();
    let outcome = run(
        &host,
        "test.view",
        CommandMode::View,
        r#"export default () => ({ type: "list", items: [{ title: "x", render: () => 1 }] });"#,
    );
    let (kind, message) = failure(&outcome);
    assert_eq!(kind, RunErrorKind::Exception);
    assert!(message.contains("\"render\" is a function"), "{message}");
}

#[test]
fn bad_modules_and_exceptions_are_reported() {
    let (host, _) = host();
    let cases = [
        (
            CommandMode::NoView,
            "export const x = 1;",
            RunErrorKind::InvalidModule,
            "no default export",
        ),
        (
            CommandMode::View,
            "export default () => {};",
            RunErrorKind::InvalidModule,
            "must return a view",
        ),
        (
            CommandMode::NoView,
            "export default () => { throw new RangeError('nope'); };",
            RunErrorKind::Exception,
            "RangeError: nope",
        ),
        (
            CommandMode::NoView,
            "export default async () => { throw 'plain'; };",
            RunErrorKind::Exception,
            "plain",
        ),
        (
            CommandMode::NoView,
            "export default () => new Promise(() => {});",
            RunErrorKind::Exception,
            "never settles",
        ),
        (
            CommandMode::NoView,
            "import fs from 'fs'; export default () => {};",
            RunErrorKind::Exception,
            "fs",
        ),
        (
            CommandMode::NoView,
            "export default (",
            RunErrorKind::Exception,
            "SyntaxError",
        ),
    ];
    for (mode, source, kind, text) in cases {
        let outcome = run(&host, "test.bad", mode, source);
        let (got_kind, message) = failure(&outcome);
        assert_eq!(got_kind, kind, "{source}: {message}");
        assert!(message.contains(text), "{source}: {message}");
    }
    assert_eq!(host.starts(), 1, "no failure took the host down");
}

#[test]
fn plugins_do_not_share_state() {
    let (host, recorder) = host();
    let set = "export default () => { globalThis.secret = 42; };";
    let read = r#"
        import { showHud } from "@glinto/api";
        export default () => showHud(String(globalThis.secret));
    "#;
    assert_eq!(
        run(&host, "test.one", CommandMode::NoView, set),
        RunOutcome::Done
    );
    assert_eq!(
        run(&host, "test.two", CommandMode::NoView, read),
        RunOutcome::Done
    );
    assert_eq!(
        run(&host, "test.one", CommandMode::NoView, read),
        RunOutcome::Done
    );
    let shown: Vec<Value> = recorder
        .calls()
        .into_iter()
        .filter(|(_, method, _)| method == "showHud")
        .map(|(_, _, params)| params["title"].clone())
        .collect();
    assert_eq!(shown, [json!("undefined"), json!("42")]);
}

#[test]
fn a_changed_module_is_loaded_again() {
    let (host, recorder) = host();
    for version in ["first", "second"] {
        let source = format!(
            "import {{ showHud }} from '@glinto/api'; export default () => showHud('{version}');"
        );
        assert_eq!(
            run(&host, "test.reload", CommandMode::NoView, &source),
            RunOutcome::Done
        );
    }
    let shown: Vec<Value> = recorder
        .calls()
        .into_iter()
        .filter(|(_, method, _)| method == "showHud")
        .map(|(_, _, params)| params["title"].clone())
        .collect();
    assert_eq!(shown, [json!("first"), json!("second")]);
}

#[test]
fn an_infinite_loop_is_interrupted() {
    let (host, _) = host();
    let started = Instant::now();
    let outcome = run(
        &host,
        "test.loop",
        CommandMode::NoView,
        // The interrupt cannot be caught.
        "export default () => { for (;;) { try { while (true) {} } catch {} } };",
    );
    assert_eq!(
        failure(&outcome).0,
        RunErrorKind::Interrupted,
        "{outcome:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    // The plugin's runtime still works, and so does the host.
    assert_eq!(
        run(
            &host,
            "test.loop",
            CommandMode::NoView,
            "export default () => {};"
        ),
        RunOutcome::Done
    );
    assert_eq!(host.starts(), 1);
}

#[test]
fn waiting_for_the_app_does_not_count_as_cpu_but_the_timeout_does() {
    let (host, _) = host();
    let outcome = run_with(
        &host,
        "test.busy",
        CommandMode::NoView,
        r#"
        import { getPreferenceValues } from "@glinto/api";
        export default async () => {
            for (;;) {
                const until = Date.now() + 50;
                while (Date.now() < until) {}
                getPreferenceValues();
            }
        };
        "#,
        Limits {
            slice_ms: 150,
            timeout_ms: 600,
            ..Limits::default()
        },
    );
    assert_eq!(failure(&outcome).0, RunErrorKind::TimedOut, "{outcome:?}");
}

#[test]
fn a_memory_bomb_is_contained() {
    let (host, _) = host();
    let bomb = r#"
        export default () => {
            const hoard = [];
            for (;;) hoard.push(new Array(100000).fill("x".repeat(64)));
        };
    "#;
    let outcome = run_with(
        &host,
        "test.bomb",
        CommandMode::NoView,
        bomb,
        Limits {
            memory_bytes: 16 * 1024 * 1024,
            slice_ms: 10_000,
            timeout_ms: 10_000,
            ..Limits::default()
        },
    );
    assert_eq!(
        failure(&outcome).0,
        RunErrorKind::OutOfMemory,
        "{outcome:?}"
    );
    // Another plugin and the same plugin (in a fresh runtime) keep working.
    assert_eq!(
        run(
            &host,
            "test.other",
            CommandMode::NoView,
            "export default () => {};"
        ),
        RunOutcome::Done
    );
    assert_eq!(
        run(
            &host,
            "test.bomb",
            CommandMode::NoView,
            "export default () => {};"
        ),
        RunOutcome::Done
    );
    assert_eq!(host.starts(), 1);
}

#[test]
fn deep_recursion_hits_the_stack_limit() {
    let (host, _) = host();
    let outcome = run(
        &host,
        "test.deep",
        CommandMode::NoView,
        "const down = (n) => down(n + 1) + 1; export default () => { down(0); };",
    );
    assert_eq!(
        failure(&outcome).0,
        RunErrorKind::StackOverflow,
        "{outcome:?}"
    );
}

#[test]
fn a_plugin_that_keeps_crashing_the_host_is_disabled() {
    let (host, recorder) = host();
    let crash = "export default () => { __glintoTestAbort(); };";
    let crasher = id("test.crash");
    for attempt in 1..=3 {
        let result = host.run(
            &crasher,
            "main",
            CommandMode::NoView,
            crash.to_owned(),
            limits(),
            Launch::default(),
        );
        assert_eq!(result, Err(HostError::Crashed), "attempt {attempt}");
        // Other plugins keep working: the host restarts for them.
        assert_eq!(
            run(
                &host,
                "test.fine",
                CommandMode::NoView,
                "export default () => {};"
            ),
            RunOutcome::Done,
            "attempt {attempt}"
        );
    }
    assert_eq!(host.starts(), 4);
    let reason = host.disabled_reason(&crasher).expect("disabled");
    assert_eq!(
        reason,
        "Disabled after stopping the plugin host 3 times in 10 minutes"
    );
    assert_eq!(
        recorder
            .disabled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
        [("test.crash".to_owned(), reason.clone())]
    );
    let refused = host.run(
        &crasher,
        "main",
        CommandMode::NoView,
        "export default () => {};".to_owned(),
        limits(),
        Launch::default(),
    );
    assert_eq!(refused, Err(HostError::Disabled(reason)));
    host.enable(&crasher);
    assert_eq!(
        run(
            &host,
            "test.crash",
            CommandMode::NoView,
            "export default () => {};"
        ),
        RunOutcome::Done
    );
}

#[cfg(unix)]
#[test]
fn a_host_that_does_not_answer_is_stopped() {
    let mut config = HostConfig::new("sleep");
    config.args.push("30".into());
    config.grace = Duration::from_millis(100);
    let host = PluginHost::new(config, Arc::new(Recorder::default()));
    let started = Instant::now();
    let result = host.run(
        &id("test.stuck"),
        "main",
        CommandMode::NoView,
        String::new(),
        Limits {
            timeout_ms: 200,
            ..Limits::default()
        },
        Launch::default(),
    );
    assert_eq!(result, Err(HostError::Unresponsive));
    assert!(started.elapsed() < Duration::from_secs(5));
    // The killed host is noticed and cleaned up.
    let deadline = Instant::now() + Duration::from_secs(5);
    while host.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!host.is_running());
}

#[test]
fn a_missing_host_is_reported() {
    let host = PluginHost::new(
        HostConfig::new("/nonexistent/glinto-plugin-host"),
        Arc::new(Recorder::default()),
    );
    let result = host.run(
        &id("test.any"),
        "main",
        CommandMode::NoView,
        String::new(),
        Limits::default(),
        Launch::default(),
    );
    assert!(
        matches!(result, Err(HostError::Unavailable(_))),
        "{result:?}"
    );
}

#[test]
fn the_example_plugin_runs() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/hello");
    let package = glinto_plugin::Package::load(&root).expect("the example plugin is valid");
    let plugin = package.manifest.id.clone();
    let (host, recorder) = host();
    let say = host
        .run(
            &plugin,
            "say-hello",
            CommandMode::NoView,
            package.read_command("say-hello").expect("module"),
            limits(),
            Launch {
                arguments: json!({ "name": "Ada" })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            },
        )
        .expect("answer");
    assert_eq!(say, RunOutcome::Done);
    let calls: Vec<(String, Value)> = recorder
        .calls()
        .into_iter()
        .map(|(_, method, params)| (method, params))
        .filter(|(method, _)| method != "environment")
        .collect();
    assert_eq!(
        calls,
        [
            ("preferences".to_owned(), json!({})),
            (
                "clipboard.copy".to_owned(),
                json!({ "text": "Hello, Ada!" })
            ),
            (
                "showHud".to_owned(),
                json!({ "title": "Copied “Hello, Ada!”" })
            ),
        ]
    );
    let list = host
        .run(
            &plugin,
            "greetings",
            CommandMode::View,
            package.read_command("greetings").expect("module"),
            limits(),
            Launch::default(),
        )
        .expect("answer");
    let RunOutcome::View { content, .. } = list else {
        panic!("expected a view, got {list:?}");
    };
    assert_eq!(content["type"], "list");
    assert_eq!(content["items"].as_array().map(Vec::len), Some(7));
    assert_eq!(content["items"][1]["title"], "Hallo");
    assert_eq!(content["items"][1]["actions"][0]["onAction"], 2);
}
