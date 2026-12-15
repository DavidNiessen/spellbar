//! The plugin host as the app drives it: protocol round trips, isolation, limits and crash
//! recovery, against the real `spellbar-plugin-host` binary.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use spellbar_plugin::ipc::{
    ApiError, ApiErrorCode, Launch, Limits, RunErrorKind, RunMode, RunOutcome,
};
use spellbar_plugin::{ApiHandler, CommandMode, HostConfig, HostError, PluginHost, PluginId};

/// Records every API call and answers like a small app.
#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<(String, String, Value)>>,
    logs: Mutex<Vec<(String, String, String)>>,
    disabled: Mutex<Vec<(String, String)>>,
    updates: Mutex<Vec<(String, u64, Value)>>,
}

impl Recorder {
    fn calls(&self) -> Vec<(String, String, Value)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn updates(&self) -> Vec<(String, u64, Value)> {
        self.updates
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Waits until an update matches, or fails after a second.
    fn wait_for_update(&self, matches: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some((_, _, content)) = self.updates().into_iter().rev().find(|u| matches(&u.2))
            {
                return content;
            }
            assert!(
                Instant::now() < deadline,
                "no such update: {:?}",
                self.updates()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl ApiHandler for Recorder {
    fn call(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value, ApiError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((plugin.to_string(), method.to_owned(), params.clone()));
        match method {
            "clipboard.copy" if plugin.as_str() == "test.denied" => Err(ApiError::new(
                ApiErrorCode::PermissionDenied,
                "test.denied may not write the clipboard",
            )),
            "preferences" => Ok(json!({ "greeting": "Hello" })),
            "environment" => Ok(json!({ "pluginId": plugin.as_str() })),
            "showHud" | "clipboard.copy" | "cache.get" | "cache.set" => Ok(Value::Null),
            "storage.get" => {
                // Answers late, like a slow disk.
                std::thread::sleep(Duration::from_millis(30));
                Ok(json!(format!(
                    "stored {}",
                    params["key"].as_str().unwrap_or_default()
                )))
            }
            _ => Err(ApiError::new(
                ApiErrorCode::Unsupported,
                format!("no API {method}"),
            )),
        }
    }

    fn update(&self, plugin: &PluginId, view: u64, content: Value) {
        self.updates
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((plugin.to_string(), view, content));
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
    let mut config = HostConfig::new(env!("CARGO_BIN_EXE_spellbar-plugin-host"));
    config
        .env
        .push(("SPELLBAR_PLUGIN_HOST_TEST_HOOKS".into(), "1".into()));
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
        import { showHud, clipboard, getPreferenceValues, environment } from "@spellbar/api";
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
            ("preferences".to_owned(), json!({})),
            ("environment".to_owned(), json!({})),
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
        import { showHud, clipboard } from "@spellbar/api";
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
    // Not handled: the failure is the message alone, for the bar to show as it is.
    let outcome = run(
        &host,
        "test.denied",
        CommandMode::NoView,
        r#"
        import { clipboard } from "@spellbar/api";
        export default () => clipboard.copy("secret");
        "#,
    );
    let (kind, message) = failure(&outcome);
    assert_eq!(kind, RunErrorKind::Exception);
    assert!(
        message.starts_with("test.denied may not write the clipboard"),
        "{message}"
    );
}

/// A component in plain JavaScript, as a bundler writes it from TSX.
const COUNTER: &str = r#"
    import { jsx, jsxs } from "react/jsx-runtime";
    import { useState } from "react";
    import { Action, ActionPanel, List, clipboard } from "@spellbar/api";
    export default function Counter() {
        const [count, setCount] = useState(0);
        const [text, setText] = useState("");
        return jsx(List, {
            onSearchTextChange: setText,
            children: ["one", "two"].map((title) => jsx(List.Item, {
                id: title,
                title: `${title} ${count} ${text}`.trim(),
                actions: jsxs(ActionPanel, { children: [
                    jsx(Action, { title: "Count", onAction: () => setCount((n) => n + 1) }),
                    jsx(Action, { title: "Copy", onAction: () => clipboard.copy(title) }),
                ] }),
            }, title)),
        });
    }
"#;

fn find<'a>(node: &'a Value, kind: &str, out: &mut Vec<&'a Value>) {
    if node["type"] == kind {
        out.push(node);
    }
    for child in node["children"].as_array().into_iter().flatten() {
        find(child, kind, out);
    }
}

fn all<'a>(node: &'a Value, kind: &str) -> Vec<&'a Value> {
    let mut out = Vec::new();
    find(node, kind, &mut out);
    out
}

fn handler(action: &Value) -> u64 {
    action["props"]["onAction"]
        .as_u64()
        .expect("a handler number")
}

#[test]
fn a_view_command_renders_components_and_runs_their_callbacks() {
    let (host, recorder) = host();
    let plugin = id("test.view");
    let outcome = run(&host, "test.view", CommandMode::View, COUNTER);
    let RunOutcome::View { view, content } = outcome else {
        panic!("expected a view, got {outcome:?}");
    };
    assert_eq!(content["type"], "list");
    assert_eq!(content["props"]["filtering"], false);
    let rows = all(&content, "list-item");
    let titles: Vec<&Value> = rows.iter().map(|row| &row["props"]["title"]).collect();
    assert_eq!(titles, [&json!("one 0"), &json!("two 0")]);
    let actions = all(&content, "action");
    assert_eq!(actions.len(), 4);

    // An action that changes state: the new rendering arrives as an update first.
    assert_eq!(
        host.action(&plugin, view, handler(actions[0]), vec![], 1000),
        Ok(RunOutcome::Done)
    );
    let updated = recorder.wait_for_update(|_| true);
    assert_eq!(all(&updated, "list-item")[0]["props"]["title"], "one 1");
    // Handler numbers stay the same across renderings.
    assert_eq!(handler(all(&updated, "action")[0]), handler(actions[0]));

    // A callback with an argument.
    let search = content["props"]["onSearchTextChange"]
        .as_u64()
        .expect("handler");
    assert_eq!(
        host.action(&plugin, view, search, vec![json!("hi")], 1000),
        Ok(RunOutcome::Done)
    );
    let searched = recorder.wait_for_update(|c| c.to_string().contains("one 1 hi"));
    assert_eq!(all(&searched, "list-item")[1]["props"]["title"], "two 1 hi");

    assert_eq!(
        host.action(&plugin, view, handler(actions[3]), vec![], 1000),
        Ok(RunOutcome::Done)
    );
    assert!(recorder.calls().contains(&(
        "test.view".into(),
        "clipboard.copy".into(),
        json!({ "text": "two" })
    )));
    host.release(&plugin, view);
    let gone = host
        .action(&plugin, view, handler(actions[0]), vec![], 1000)
        .expect("answer");
    assert_eq!(failure(&gone).0, RunErrorKind::Unknown, "{gone:?}");
    assert!(failure(&gone).1.contains("no longer available"), "{gone:?}");
}

#[test]
fn widgets_render_with_their_size_and_tick_on_their_own() {
    let (host, recorder) = host();
    let plugin = id("test.widget");
    let source = r#"
        import { jsx } from "react/jsx-runtime";
        import { useEffect, useState } from "react";
        import { Widget } from "@spellbar/api";
        export default function Ticker({ widget, size }) {
            const [ticks, setTicks] = useState(0);
            useEffect(() => {
                const timer = setInterval(() => setTicks((n) => n + 1), 20);
                return () => clearInterval(timer);
            }, []);
            return jsx(Widget, {
                title: `${widget} ${size}`,
                children: jsx(Widget.Stat, { value: ticks, label: "Ticks" }),
            });
        }
    "#;
    let outcome = host
        .run(
            &plugin,
            "widget:ticker",
            RunMode::Widget,
            source.to_owned(),
            limits(),
            Launch {
                arguments: json!({ "size": "medium" })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            },
        )
        .expect("the host answers");
    let RunOutcome::View { view, content } = outcome else {
        panic!("expected a widget, got {outcome:?}");
    };
    assert_eq!(content["type"], "widget");
    assert_eq!(content["props"]["title"], "ticker medium");
    assert_eq!(all(&content, "widget-stat")[0]["props"]["value"], "0");
    let ticked = recorder.wait_for_update(|c| {
        all(c, "widget-stat")
            .first()
            .is_some_and(|stat| stat["props"]["value"] == "2")
    });
    assert_eq!(ticked["props"]["title"], "ticker medium");
    host.release(&plugin, view);
}

#[test]
fn views_load_data_and_render_again_on_their_own() {
    let (host, recorder) = host();
    let source = r#"
        import { jsx } from "react/jsx-runtime";
        import { useEffect, useState } from "react";
        import { Detail, LocalStorage, usePromise } from "@spellbar/api";
        export default function Loader() {
            const { data, isLoading } = usePromise(() => LocalStorage.getItem("note"));
            const [ticks, setTicks] = useState(0);
            useEffect(() => {
                const timer = setTimeout(() => setTicks(1), 40);
                return () => clearTimeout(timer);
            }, []);
            return jsx(Detail, { isLoading, markdown: `${data ?? "…"} ${ticks}` });
        }
    "#;
    let outcome = run(&host, "test.loader", CommandMode::View, source);
    let RunOutcome::View { view, content } = outcome else {
        panic!("expected a view, got {outcome:?}");
    };
    assert_eq!(content["props"]["isLoading"], true);
    assert_eq!(content["props"]["markdown"], "… 0");
    let loaded = recorder.wait_for_update(|c| c["props"]["markdown"] == "stored note 1");
    assert_eq!(loaded["props"]["isLoading"], false);
    assert!(
        recorder
            .updates()
            .iter()
            .all(|(plugin, v, _)| plugin == "test.loader" && *v == view)
    );
    host.release(&id("test.loader"), view);
}

#[test]
fn no_view_commands_can_wait_for_timers() {
    let (host, recorder) = host();
    let started = Instant::now();
    let outcome = run(
        &host,
        "test.timer",
        CommandMode::NoView,
        r#"
        import { showHud } from "@spellbar/api";
        export default async () => {
            await new Promise((resolve) => setTimeout(resolve, 60));
            let ticks = 0;
            await new Promise((resolve) => {
                const timer = setInterval(() => { if (++ticks === 3) { clearInterval(timer); resolve(); } }, 10);
            });
            await showHud(`ticked ${ticks}`);
        };
        "#,
    );
    assert_eq!(outcome, RunOutcome::Done);
    assert!(started.elapsed() >= Duration::from_millis(60));
    assert_eq!(
        recorder.calls().last().map(|(_, _, params)| params.clone()),
        Some(json!({ "title": "ticked 3" }))
    );
}

#[test]
fn a_component_that_throws_shows_what_went_wrong() {
    let (host, recorder) = host();
    let outcome = run(
        &host,
        "test.broken",
        CommandMode::View,
        r#"export default function Broken() { throw new Error("kaput"); }"#,
    );
    let RunOutcome::View { content, .. } = outcome else {
        panic!("expected a view, got {outcome:?}");
    };
    assert_eq!(content["type"], "detail");
    assert!(
        content["props"]["markdown"]
            .as_str()
            .unwrap_or_default()
            .contains("kaput")
    );
    let logs = recorder
        .logs
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(
        logs.iter()
            .any(|(_, level, message)| level == "error" && message.contains("kaput"))
    );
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
            "must render something",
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
        import { showHud } from "@spellbar/api";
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
            "import {{ showHud }} from '@spellbar/api'; export default () => showHud('{version}');"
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
        import { getPreferenceValues } from "@spellbar/api";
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
fn running_out_in_small_steps_is_running_out_too() {
    // Small allocations use up the last bytes, so QuickJS cannot even make its "out of
    // memory" error and throws `null` instead.
    let (host, _) = host();
    let bomb = "
        export default () => {
            const hoard = [];
            for (;;) hoard.push({ n: hoard.length });
        };
    ";
    let outcome = run_with(
        &host,
        "test.crumbs",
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
    // A plugin that throws `null` itself has not run out of anything.
    let outcome = run(
        &host,
        "test.null",
        CommandMode::NoView,
        "export default () => { throw null; };",
    );
    assert_eq!(failure(&outcome).0, RunErrorKind::Exception, "{outcome:?}");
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
    let crash = "export default () => { __spellbarTestAbort(); };";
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
        HostConfig::new("/nonexistent/spellbar-plugin-host"),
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
    let package = spellbar_plugin::Package::load(&root).expect("the example plugin is valid");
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
    let rows = all(&content, "list-item");
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[1]["props"]["title"], "Hallo");
    assert_eq!(all(&content, "search-dropdown").len(), 1);

    // The second example renders too, with its data from storage (none here).
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/issues");
    let package = spellbar_plugin::Package::load(&root).expect("the issues example is valid");
    let form = host
        .run(
            &package.manifest.id,
            "create-issue",
            CommandMode::View,
            package.read_command("create-issue").expect("module"),
            limits(),
            Launch::default(),
        )
        .expect("answer");
    let RunOutcome::View { content, .. } = form else {
        panic!("expected a view, got {form:?}");
    };
    assert_eq!(content["type"], "form");
    assert_eq!(all(&content, "text-field")[0]["props"]["id"], "title");
}

#[test]
fn the_widget_example_renders_at_every_size() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/widgets");
    let package = spellbar_plugin::Package::load(&root).expect("the widget example is valid");
    let plugin = package.manifest.id.clone();
    let (host, _recorder) = host();
    for (size, template) in [
        ("small", "widget-gauge"),
        ("medium", "widget-chart"),
        ("large", "widget-tiles"),
    ] {
        let outcome = host
            .run(
                &plugin,
                "widget:focus",
                RunMode::Widget,
                package.read_widget("focus").expect("module"),
                limits(),
                Launch {
                    arguments: json!({ "size": size })
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                },
            )
            .expect("answer");
        let RunOutcome::View { view, content } = outcome else {
            panic!("expected a widget, got {outcome:?}");
        };
        assert_eq!(content["type"], "widget", "{size}");
        assert_eq!(all(&content, template).len(), 1, "{size}: {content}");
        host.release(&plugin, view);
    }
}

#[test]
fn a_tool_answers_its_input_as_json() {
    let (host, _) = host();
    let source = r#"
        import { defineTool } from "@spellbar/api";
        export default defineTool({
            async run(input) {
                return { greeting: `Hello, ${input.name}`, at: 3 };
            },
        });
    "#;
    let outcome = host
        .run(
            &id("acme.tools"),
            "tool:greet",
            RunMode::Tool,
            source.to_owned(),
            limits(),
            Launch {
                arguments: json!({ "name": "Ada" })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            },
        )
        .expect("the host answers");
    assert_eq!(
        outcome,
        RunOutcome::Value {
            value: json!({ "greeting": "Hello, Ada", "at": 3 })
        }
    );
    // A tool that throws fails like a command; one that returns nothing answers null.
    let failing = "export default async () => { throw new Error('no network'); };";
    let outcome = host
        .run(
            &id("acme.tools"),
            "tool:fail",
            RunMode::Tool,
            failing.to_owned(),
            limits(),
            Launch::default(),
        )
        .expect("the host answers");
    assert!(failure(&outcome).1.contains("no network"));
    let nothing = "export default async () => {};";
    let outcome = host
        .run(
            &id("acme.tools"),
            "tool:nothing",
            RunMode::Tool,
            nothing.to_owned(),
            limits(),
            Launch::default(),
        )
        .expect("the host answers");
    assert_eq!(outcome, RunOutcome::Value { value: json!(null) });
}
