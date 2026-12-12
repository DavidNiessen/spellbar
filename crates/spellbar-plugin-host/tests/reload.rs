//! Hot reload of a development plugin as `spellbar-plugin dev` drives it, against the real
//! `spellbar-plugin-host` binary: the open view renders the new code in place, a view the
//! plugin pushed is closed with a toast, and what the plugin logs reaches the session.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use spellbar_broker::Broker;
use spellbar_builtins::plugins::{MemorySecrets, PluginUi, Plugins, Stores};
use spellbar_core::{ActionContext, ActionOutcome, Provider as _, ToastStyle, ViewHost, ViewId};
use spellbar_plugin::HostConfig;

/// Records what the plugins ask of the app.
#[derive(Default)]
struct Ui {
    closed: Mutex<Vec<(Vec<ViewId>, ToastStyle, String)>>,
}

impl PluginUi for Ui {
    fn show_hud(&self, _message: &str) {}
    fn show_failure(&self, _message: &str) {}
    fn copy_text(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }
    fn read_text(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn open_url(&self, _url: &str) -> Result<(), String> {
        Ok(())
    }
    fn plugins_changed(&self) {}
    fn close_views(&self, views: &[ViewId], style: ToastStyle, message: &str) {
        self.closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((views.to_vec(), style, message.to_owned()));
    }
}

const MANIFEST: &str = r#"{
  "id": "acme.counter",
  "name": "Counter",
  "version": "1.0.0",
  "description": "Counts.",
  "author": "acme",
  "engine": "^1.0.0",
  "commands": [{ "name": "counter", "title": "Counter", "mode": "view" }]
}"#;

/// The command's module as a build writes it: a list whose row says `label`, with an action
/// that pushes a detail view.
fn module(label: &str) -> String {
    format!(
        r#"import {{ Action, ActionPanel, Detail, List }} from "@spellbar/api";
import {{ jsx }} from "react/jsx-runtime";
export default function Counter() {{
  console.log("rendering {label}");
  return jsx(List, {{ children: jsx(List.Item, {{ id: "row", title: "{label}",
    actions: jsx(ActionPanel, {{ children: jsx(Action.Push, {{ title: "Open",
      target: jsx(Detail, {{ markdown: "{label} detail" }}) }}) }}) }}) }});
}}
"#
    )
}

fn write(folder: &Path, label: &str) {
    std::fs::create_dir_all(folder.join("dist")).expect("dist");
    std::fs::write(folder.join("spellbar.json"), MANIFEST).expect("manifest");
    std::fs::write(folder.join("dist").join("counter.js"), module(label)).expect("module");
}

fn json(view: &spellbar_core::View) -> String {
    serde_json::to_string(view).expect("view")
}

/// The ID of the row action titled `title` in a rendered view.
fn action_id(view: &spellbar_core::View, title: &str) -> String {
    fn search(value: &Value, title: &str) -> Option<String> {
        match value {
            Value::Object(map) => {
                if map.get("title").and_then(Value::as_str) == Some(title)
                    && let Some(id) = map.get("id").and_then(Value::as_str)
                {
                    return Some(id.to_owned());
                }
                map.values().find_map(|value| search(value, title))
            }
            Value::Array(items) => items.iter().find_map(|value| search(value, title)),
            _ => None,
        }
    }
    search(&serde_json::to_value(view).expect("view"), title).expect("action")
}

/// Plugins run by the real host, with their data in `dir`.
fn plugins(dir: &Path, ui: Arc<Ui>) -> Plugins {
    Plugins::new(
        HostConfig::new(env!("CARGO_BIN_EXE_spellbar-plugin-host")),
        Arc::new(Broker::open(&dir.join("data"), dir.into()).expect("broker")),
        ui,
        Stores {
            data: dir.join("data"),
            cache: dir.join("cache"),
            secrets: Arc::new(MemorySecrets::default()),
        },
    )
}

#[test]
fn a_reload_renders_the_open_view_again_and_closes_pushed_views() {
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = dir.path().join("counter");
    write(&folder, "One");
    let ui = Arc::new(Ui::default());
    let plugins = plugins(dir.path(), ui.clone());

    let session = plugins.develop(&folder).expect("develop");
    let status = session.status();
    assert_eq!(
        status.plugin.as_ref().map(|p| p.name.as_str()),
        Some("Counter")
    );
    assert!(status.problems.is_empty());

    // Open the command in the bar.
    let provider = plugins.provider();
    let item = provider
        .items()
        .iter()
        .find(|item| item.id.to_string() == "plugins:acme.counter/counter")
        .cloned()
        .expect("command item");
    let outcome = provider
        .perform(&item, "run", &ActionContext::default())
        .expect("run");
    let bar = ViewHost::default();
    let ActionOutcome::Push { view: opened } = bar.resolve(outcome) else {
        panic!("the command opened no view");
    };
    assert!(json(&opened.view).contains("\"One\""));
    let log = session
        .logs()
        .recv_timeout(Duration::from_secs(5))
        .expect("log");
    assert_eq!(
        (log.level.as_str(), log.message.as_str()),
        ("log", "rendering One")
    );

    // A rebuild: the open view shows the new code without being opened again.
    write(&folder, "Two");
    let status = session.reload();
    assert_eq!((status.rendered, status.closed), (1, 0));
    let view = bar.search(opened.id, "").expect("view");
    assert!(json(&view).contains("\"Two\""), "{}", json(&view));
    assert!(ui.closed.lock().expect("lock").is_empty());

    // Its actions run in the new runtime: push a detail view.
    let open = action_id(&view, "Open");
    let pushed = bar
        .perform(opened.id, "row", &open, &ActionContext::default())
        .expect("push");
    let ActionOutcome::Push { view: detail } = pushed else {
        panic!("no pushed view: {pushed:?}");
    };
    assert!(json(&detail.view).contains("Two detail"));

    // A pushed view cannot be opened again: the bar closes it with a toast; the command's
    // view below renders again.
    write(&folder, "Three");
    let status = session.reload();
    assert_eq!((status.rendered, status.closed), (1, 1));
    let closed = ui.closed.lock().expect("lock").clone();
    assert_eq!(
        closed,
        [(
            vec![detail.id],
            ToastStyle::Success,
            "Reloaded Counter".to_owned()
        )]
    );
    bar.close(detail.id);
    assert!(json(&bar.search(opened.id, "").expect("view")).contains("\"Three\""));

    // A broken manifest: the plugin's view is closed with the reason.
    std::fs::write(folder.join("spellbar.json"), "{").expect("manifest");
    let status = session.reload();
    assert!(status.plugin.is_none());
    assert!(
        status.problems[0].contains("not valid JSON"),
        "{:?}",
        status.problems
    );
    assert_eq!(status.closed, 1);
    let last = ui
        .closed
        .lock()
        .expect("lock")
        .last()
        .cloned()
        .expect("closed");
    assert_eq!(
        (last.0, last.1, last.2.as_str()),
        (
            vec![opened.id],
            ToastStyle::Failure,
            "acme.counter cannot load; see its problems"
        )
    );

    // Ending the session unloads the folder.
    drop(session);
    assert!(plugins.loaded().is_empty());
    assert!(plugins.problems().is_empty());
}

#[test]
fn a_folder_without_a_manifest_is_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let plugins = plugins(dir.path(), Arc::new(Ui::default()));
    let error = plugins.develop(dir.path()).expect_err("no manifest");
    assert!(error.ends_with("has no spellbar.json"), "{error}");
    assert!(plugins.develop(&dir.path().join("missing")).is_err());
}
