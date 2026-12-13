//! Widgets of plugins (EXT-5): the widgets the loaded plugins offer, rendered in the plugin
//! host and kept mounted, one runtime view per placed widget.
//!
//! A template widget runs `dist/widgets/<name>.js` in the `widget` run mode with the size of
//! its placement. Its view stays mounted, so the plugin renders it again on its own (a timer,
//! data that loaded) and the app hears about it through [`Plugins::on_widget_changed`]; the
//! widget service also renders it afresh on its interval. Renders run like scheduled
//! background commands: they may not ask for permissions, and their toasts are dropped. An
//! action the user picks on a card runs as the user, like a view's.
//!
//! A canvas widget has no module: the app serves its HTML entry in a sandboxed frame, and the
//! frame reaches the plugin's storage, preferences and the network (through the broker) with
//! [`Plugins::canvas_call`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

use serde_json::{Map, Value};
use spellbar_core::protocol::widget::{CanvasBody, WidgetContent, WidgetInfo, WidgetSize};
use spellbar_core::{ActionOutcome, Icon, Outcome};
use spellbar_plugin::ipc::{ApiError, ApiErrorCode, Launch, RunMode, RunOutcome};
use spellbar_plugin::manifest::WidgetKind;
use spellbar_plugin::{ApiHandler as _, Package, PluginId};

use super::controller::{ViewKind, ViewState};
use super::view::RowAction;
use super::widget::{PluginWidget, parse_widget};
use super::{Entry, Plugins, lock};

/// Prefix of the widget IDs of plugins: `plugin:<plugin ID>/<widget>`.
pub const WIDGET_PREFIX: &str = "plugin:";
/// Prefix of the name a widget runs under in the plugin host and its preference scope.
pub const RUN_PREFIX: &str = "widget:";

/// A placed widget's view in the plugin host.
#[derive(Debug, Clone)]
pub(super) struct Mount {
    pub plugin: PluginId,
    pub widget: String,
    pub size: WidgetSize,
    pub view: u64,
}

/// Called with a placed widget's instance when the plugin rendered it again or it must be
/// rendered again (its plugin was reloaded or turned off).
pub(super) type WidgetListener = Arc<dyn Fn(&str) + Send + Sync>;

/// The host API calls a canvas widget's frame may make.
const CANVAS_METHODS: &[&str] = &[
    "storage.get",
    "storage.set",
    "storage.remove",
    "storage.all",
    "preferences",
    "environment",
    "fetch",
    "system.stats",
    "open",
];

/// The ID of a plugin's widget.
pub fn widget_id(plugin: &PluginId, widget: &str) -> String {
    format!("{WIDGET_PREFIX}{plugin}/{widget}")
}

/// The plugin and widget name of an ID from [`widget_id`].
pub fn parse_widget_id(id: &str) -> Option<(PluginId, &str)> {
    let (plugin, widget) = id.strip_prefix(WIDGET_PREFIX)?.split_once('/')?;
    Some((PluginId::parse(plugin).ok()?, widget))
}

impl Plugins {
    /// The widgets of the loaded plugins that are turned on, in plugin order.
    pub fn widget_catalog(&self) -> Vec<WidgetInfo> {
        let mut widgets = Vec::new();
        for entry in self.entries().iter() {
            let Entry::Ready(package) = entry else {
                continue;
            };
            let manifest = &package.manifest;
            if self.is_disabled(&manifest.id) {
                continue;
            }
            let icon = manifest.icon.as_ref().map_or_else(
                || Icon::Glyph {
                    name: "blocks".into(),
                },
                |icon| Icon::Image {
                    path: package.asset(icon).to_string_lossy().into_owned(),
                },
            );
            for widget in &manifest.widgets {
                let mut sizes = widget.sizes.clone();
                sizes.sort();
                widgets.push(WidgetInfo {
                    id: widget_id(&manifest.id, &widget.name),
                    title: widget.title.clone(),
                    description: widget.description.clone(),
                    source: manifest.name.clone(),
                    sizes,
                    icon: icon.clone(),
                    canvas: widget.kind == WidgetKind::Canvas,
                });
            }
        }
        widgets
    }

    /// How often a plugin's widget renders afresh, if it asks to.
    pub fn widget_interval(&self, plugin: &PluginId, widget: &str) -> Option<std::time::Duration> {
        self.package(plugin)?
            .manifest
            .widget(widget)?
            .interval
            .map(spellbar_plugin::manifest::Interval::duration)
    }

    /// Calls `listener` with a placed widget's instance whenever it should be drawn again.
    pub fn on_widget_changed(&self, listener: impl Fn(&str) + Send + Sync + 'static) {
        *self
            .inner
            .widget_listener
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(listener));
    }

    /// The content of the widget placed as `instance`: its latest rendering, or a new one
    /// when it is not mounted, its size changed or `fresh` asks for one. A widget that
    /// cannot render shows why.
    pub fn render_widget(
        &self,
        instance: &str,
        plugin: &PluginId,
        widget: &str,
        size: WidgetSize,
        fresh: bool,
    ) -> WidgetContent {
        let Some(package) = self.package(plugin) else {
            lock(&self.inner.unloaded_widgets).insert(instance.to_owned());
            return problem(format!("{plugin} is not loaded"));
        };
        let name = &package.manifest.name;
        if self.is_disabled(plugin) {
            return problem(format!("{name} is turned off"));
        }
        if let Some(reason) = self.inner.host.disabled_reason(plugin) {
            return problem(format!("{name}: {reason}"));
        }
        let Some(declared) = package.manifest.widget(widget) else {
            return problem(format!("{name} has no widget “{widget}” any more"));
        };
        if declared.kind == WidgetKind::Canvas {
            let Some(entry) = &declared.entry else {
                return problem(format!("{name}: the widget has no entry"));
            };
            let file = entry.rsplit(['/', '\\']).next().unwrap_or(entry);
            return WidgetContent::new(CanvasBody {
                path: format!("{plugin}/{widget}/{file}"),
            });
        }
        if !declared.sizes.contains(&size) {
            return problem(format!("{} has no {} size", declared.title, size.as_str()));
        }
        let run_name = format!("{RUN_PREFIX}{widget}");
        if !self
            .inner
            .api
            .preferences
            .missing(&package, Some(&run_name))
            .is_empty()
        {
            return WidgetContent::message(
                format!("Set up {} in Settings › Extensions", declared.title),
                Icon::Glyph {
                    name: "settings".into(),
                },
            );
        }
        if !fresh && let Some(content) = self.mounted_content(instance, size) {
            return content;
        }
        self.mount_widget(instance, &package, widget, size)
    }

    /// The latest rendering of a mounted widget at `size`.
    fn mounted_content(&self, instance: &str, size: WidgetSize) -> Option<WidgetContent> {
        let mount = lock(&self.inner.widgets).get(instance).cloned()?;
        if mount.size != size {
            return None;
        }
        let state = lock(&self.inner.api.views)
            .get(&(mount.plugin.clone(), mount.view))
            .cloned()?;
        Some(match parse_widget(&state.content(), &state.root) {
            Ok(PluginWidget { content, .. }) => content,
            Err(error) => problem(format!("The widget is not valid: {error}")),
        })
    }

    /// Runs a widget's module and keeps its view in place of the one before.
    fn mount_widget(
        &self,
        instance: &str,
        package: &Package,
        widget: &str,
        size: WidgetSize,
    ) -> WidgetContent {
        let plugin = &package.manifest.id;
        let name = &package.manifest.name;
        let run_name = format!("{RUN_PREFIX}{widget}");
        let source = match package.read_widget(widget) {
            Ok(source) => source,
            Err(error) => return problem(format!("{name}: {error}")),
        };
        let api = &self.inner.api;
        let started = Instant::now();
        api.begin(plugin, &run_name, true);
        let mut arguments = Map::new();
        arguments.insert("size".into(), Value::String(size.as_str().into()));
        let result = self.inner.host.run(
            plugin,
            &run_name,
            RunMode::Widget,
            source,
            self.inner.limits,
            Launch { arguments },
        );
        api.end(plugin);
        let (content, view, error) = match result {
            Ok(RunOutcome::View { view, content }) => {
                let state = Arc::new(ViewState::new(
                    content.clone(),
                    ViewKind::Widget,
                    package.root.clone(),
                ));
                lock(&api.views).insert((plugin.clone(), view), state);
                let shown = match parse_widget(&content, &package.root) {
                    Ok(PluginWidget { content, .. }) => content,
                    Err(error) => problem(format!("The widget is not valid: {error}")),
                };
                (shown, Some(view), None)
            }
            Ok(RunOutcome::Done | RunOutcome::Value { .. }) => {
                let message = format!("{name}: the widget rendered nothing");
                (problem(message.clone()), None, Some(message))
            }
            Ok(RunOutcome::Failed { error }) => {
                let message = self.failure_message(plugin, name, &error);
                (problem(message.clone()), None, Some(message))
            }
            Err(error) => {
                let message = self.host_failure_message(plugin, name, &error);
                (problem(message.clone()), None, Some(message))
            }
        };
        self.record_run(plugin, &run_name, started, error);
        let previous = {
            let mut mounts = lock(&self.inner.widgets);
            match view {
                Some(view) => mounts.insert(
                    instance.to_owned(),
                    Mount {
                        plugin: plugin.clone(),
                        widget: widget.to_owned(),
                        size,
                        view,
                    },
                ),
                None => mounts.remove(instance),
            }
        };
        if let Some(previous) = previous {
            self.close_view(&previous.plugin, previous.view);
        }
        content
    }

    /// The widget placed as `instance` was removed: the plugin unmounts it.
    pub fn release_widget(&self, instance: &str) {
        let removed = lock(&self.inner.widgets).remove(instance);
        if let Some(mount) = removed {
            self.close_view(&mount.plugin, mount.view);
        }
    }

    /// Runs action `action` of row `row` (`""` for the card) of the widget placed as
    /// `instance`, as the user. `None` when the action is gone or asked for nothing.
    pub fn widget_action(&self, instance: &str, row: &str, action: &str) -> Option<Outcome> {
        let mount = lock(&self.inner.widgets).get(instance).cloned()?;
        let state = lock(&self.inner.api.views)
            .get(&(mount.plugin.clone(), mount.view))
            .cloned()?;
        let parsed = parse_widget(&state.content(), &state.root).ok()?;
        let target = parsed
            .actions
            .get(&(row.to_owned(), action.to_owned()))
            .cloned()?;
        let run_name = format!("{RUN_PREFIX}{}", mount.widget);
        let plugin = &mount.plugin;
        match target {
            RowAction::Handler(handler) => {
                self.run_in_view(plugin, &run_name, mount.view, handler, Vec::new())
            }
            RowAction::Copy(text) => Some(ActionOutcome::CopyText { text }.into()),
            RowAction::Paste(text) => Some(ActionOutcome::PasteText { text }.into()),
            RowAction::OpenUrl(target) | RowAction::Open(target) => {
                Some(self.open_for(plugin, &run_name, &target, false))
            }
            RowAction::Reveal(path) => Some(self.open_for(plugin, &run_name, &path, true)),
        }
    }

    /// Tells the widget service about a view of a mounted widget the plugin rendered again.
    pub(super) fn widget_rendered(&self, plugin: &PluginId, view: u64) {
        let instance = lock(&self.inner.widgets)
            .iter()
            .find(|(_, mount)| &mount.plugin == plugin && mount.view == view)
            .map(|(instance, _)| instance.clone());
        if let Some(instance) = instance {
            self.notify_widget(&instance);
        }
    }

    /// Forgets the mounted widgets of `plugins` (reloaded or turned off) and has them drawn
    /// again.
    pub(super) fn reset_widgets(&self, plugins: &dyn Fn(&PluginId) -> bool) {
        let gone: Vec<(String, Mount)> = {
            let mut mounts = lock(&self.inner.widgets);
            let gone = mounts
                .iter()
                .filter(|(_, mount)| plugins(&mount.plugin))
                .map(|(instance, mount)| (instance.clone(), mount.clone()))
                .collect::<Vec<_>>();
            for (instance, _) in &gone {
                mounts.remove(instance);
            }
            gone
        };
        for (instance, mount) in gone {
            lock(&self.inner.api.views).remove(&(mount.plugin.clone(), mount.view));
            self.notify_widget(&instance);
        }
    }

    /// Has the widgets drawn before their plugin was loaded drawn again.
    pub(super) fn redraw_unloaded_widgets(&self) {
        let waiting = std::mem::take(&mut *lock(&self.inner.unloaded_widgets));
        for instance in waiting {
            self.notify_widget(&instance);
        }
    }

    fn notify_widget(&self, instance: &str) {
        let listener = self
            .inner
            .widget_listener
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            listener(instance);
        }
    }

    /// The folder a canvas widget's frame is served from (the folder of its entry), if
    /// `widget` is a canvas widget of a loaded plugin that is turned on.
    pub fn canvas_folder(&self, plugin: &PluginId, widget: &str) -> Option<PathBuf> {
        if self.is_disabled(plugin) {
            return None;
        }
        let package = self.package(plugin)?;
        let declared = package.manifest.widget(widget)?;
        if declared.kind != WidgetKind::Canvas {
            return None;
        }
        let entry = package.asset(declared.entry.as_deref()?);
        entry.parent().map(std::path::Path::to_path_buf)
    }

    /// A host API call of a canvas widget's frame: storage, preferences, environment, `fetch`
    /// (checked by the broker against the plugin's `network` capability) and opening links.
    /// Calls run like a scheduled run: they never ask for permissions.
    pub fn canvas_call(
        &self,
        plugin: &PluginId,
        widget: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if !CANVAS_METHODS.contains(&method) {
            return Err(format!("{method} is not available to canvas widgets"));
        }
        if self.canvas_folder(plugin, widget).is_none() {
            return Err(format!("{plugin} has no canvas widget “{widget}”"));
        }
        let run_name = format!("{RUN_PREFIX}{widget}");
        let api = &self.inner.api;
        api.begin(plugin, &run_name, true);
        let result = if method == "open" {
            // Only web and mail links: a frame never opens the user's files.
            match params.get("url").and_then(Value::as_str) {
                Some(url) if super::view::is_web_link(url) => api
                    .ui
                    .open_url(url)
                    .map(|()| Value::Null)
                    .map_err(|error| ApiError::new(ApiErrorCode::Failed, error)),
                _ => Err(ApiError::new(
                    ApiErrorCode::InvalidArgument,
                    "only http, https and mailto links open",
                )),
            }
        } else {
            api.call(plugin, method, params)
        };
        api.end(plugin);
        result.map_err(|error| format!("{}: {}", error_code(&error), error.message))
    }

    /// The mounted widgets: the widget ID and size of each instance.
    pub fn widget_mounts(&self) -> HashMap<String, (String, WidgetSize)> {
        lock(&self.inner.widgets)
            .iter()
            .map(|(instance, mount)| {
                (
                    instance.clone(),
                    (widget_id(&mount.plugin, &mount.widget), mount.size),
                )
            })
            .collect()
    }
}

fn error_code(error: &ApiError) -> &'static str {
    match error.code {
        ApiErrorCode::PermissionDenied => "PermissionDenied",
        ApiErrorCode::InvalidArgument => "InvalidArgument",
        ApiErrorCode::Unsupported => "Unsupported",
        ApiErrorCode::Failed => "Failed",
    }
}

/// A card that says what went wrong.
fn problem(message: String) -> WidgetContent {
    WidgetContent::message(
        message,
        Icon::Glyph {
            name: "alert".into(),
        },
    )
}
