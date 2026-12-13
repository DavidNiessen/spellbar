//! The tools the model may call in the desktop app (AI-5): Spellbar's own, reaching the
//! app's features through [`DesktopServices`], and the plugins' once plugins have started.

use std::sync::Arc;

use spellbar_builtins::ai::tools::ToolHub;
use spellbar_builtins::ai::tools::builtin::{Services, SpellbarTools};
use spellbar_builtins::plugins::Plugins;
use spellbar_builtins::plugins::tools::PluginTools;
use spellbar_builtins::snippets::SnippetFields;
use spellbar_builtins::timers::{self, Status};
use spellbar_index::Query;
use spellbar_store::ClipKind;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Longest clip text handed to the model, in characters.
const MAX_CLIP_CHARS: usize = 2_000;

/// Spellbar's features as the tools reach them. The app's state is looked up on each call,
/// since the tools exist before it does.
pub struct DesktopServices(pub AppHandle);

impl DesktopServices {
    fn state(&self) -> Result<tauri::State<'_, AppState>, String> {
        self.0
            .try_state::<AppState>()
            .ok_or_else(|| "Spellbar is still starting.".to_owned())
    }
}

impl Services for DesktopServices {
    fn search_files(&self, query: &str, limit: usize) -> Result<Vec<String>, String> {
        let state = self.state()?;
        let files = state
            .files
            .as_ref()
            .ok_or_else(|| "File search is not available.".to_owned())?;
        Ok(files
            .index
            .search(&Query::new(query), limit)
            .matches
            .into_iter()
            .map(|found| {
                let path = found.path.display().to_string();
                if found.is_dir {
                    format!("{path}/")
                } else {
                    path
                }
            })
            .collect())
    }

    fn clipboard_history(&self, count: usize) -> Result<Vec<String>, String> {
        let state = self.state()?;
        let clipboard = state
            .clipboard
            .as_ref()
            .ok_or_else(|| "Clipboard history is off.".to_owned())?;
        Ok(clipboard
            .recent(count)
            .into_iter()
            .map(|(id, title, kind)| match kind {
                ClipKind::Text | ClipKind::Link | ClipKind::Color | ClipKind::Html => {
                    let text = clipboard.text_of(id).unwrap_or(title);
                    text.chars().take(MAX_CLIP_CHARS).collect()
                }
                ClipKind::Image => format!("(an image: {title})"),
                ClipKind::Files => format!("(files: {title})"),
            })
            .collect())
    }

    fn calendar_today(&self) -> Result<Vec<String>, String> {
        let state = self.state()?;
        let calendars = &state.pim.calendars;
        if !calendars.enabled() {
            return Err("Calendars are turned off in Settings.".into());
        }
        let schedule = calendars.schedule();
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(schedule.zone.clone())
            .date();
        let Some(day) = schedule.days().into_iter().find(|day| day.date == today) else {
            return Ok(Vec::new());
        };
        Ok(day
            .events
            .iter()
            .filter_map(|&index| schedule.events.get(index))
            .map(|event| {
                let mut line = format!(
                    "{}: {}",
                    spellbar_builtins::calendar::time_text(event, &day, &schedule.zone),
                    event.title
                );
                if !event.location.is_empty() {
                    line.push_str(" (");
                    line.push_str(&event.location);
                    line.push(')');
                }
                line
            })
            .collect())
    }

    fn quicklinks(&self) -> Vec<(String, String)> {
        let Ok(state) = self.state() else {
            return Vec::new();
        };
        state
            .quicklinks
            .as_ref()
            .map(|runtime| {
                runtime
                    .quicklinks
                    .store()
                    .entries()
                    .iter()
                    .map(|quicklink| (quicklink.name.clone(), quicklink.link.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn open_quicklink(&self, name: &str, arguments: &[String]) -> Result<String, String> {
        let state = self.state()?;
        let runtime = state
            .quicklinks
            .as_ref()
            .ok_or_else(|| "Quicklinks are not available.".to_owned())?;
        runtime.quicklinks.open_named(name, arguments)
    }

    fn create_snippet(&self, name: &str, text: &str, keyword: &str) -> Result<String, String> {
        let state = self.state()?;
        let snippets = state
            .snippets
            .as_ref()
            .ok_or_else(|| "Snippets are not available.".to_owned())?;
        snippets
            .store
            .add(&SnippetFields {
                name: name.to_owned(),
                keyword: keyword.to_owned(),
                text: text.to_owned(),
            })
            .map(|snippet| snippet.name)
            .map_err(|error| error.to_string())
    }

    fn timers(&self) -> Vec<String> {
        let Ok(state) = self.state() else {
            return Vec::new();
        };
        let Some(timers) = state.timers() else {
            return Vec::new();
        };
        let now = timers.now();
        timers
            .list()
            .iter()
            .map(|timer| {
                let status = match timer.status() {
                    Status::Running => "running",
                    Status::Paused => "paused",
                    Status::Finished => "finished",
                };
                let time = timer.remaining_ms(now).map_or_else(
                    || {
                        format!(
                            "{} elapsed",
                            timers::model::clock(timer.elapsed_ms(now), false)
                        )
                    },
                    |left| format!("{} left", timers::model::clock(left, true)),
                );
                format!("{}: {status}, {time}", timer.title())
            })
            .collect()
    }

    fn start_timer(&self, request: &str) -> Result<String, String> {
        let state = self.state()?;
        let timers = state
            .timers()
            .ok_or_else(|| "Timers are not available.".to_owned())?;
        let parsed = timers::parse::parse(request).ok_or_else(|| {
            format!("“{request}” names no duration or time, such as “10 minutes tea”.")
        })?;
        let timer = timers.start(&parsed)?;
        let left = timer.remaining_ms(timers.now()).unwrap_or_default();
        Ok(format!(
            "Started “{}”, ending in {}.",
            timer.title(),
            timers::model::describe(left)
        ))
    }
}

/// Offers Spellbar's own tools.
pub fn add_spellbar_tools(app: &AppHandle, hub: &ToolHub) {
    let services: Arc<dyn Services> = Arc::new(DesktopServices(app.clone()));
    hub.add_provider(Arc::new(SpellbarTools(services)));
}

/// Offers the plugins' tools and records every tool call in the plugins' audit log.
pub fn add_plugin_tools(hub: &ToolHub, plugins: &Plugins) {
    hub.add_provider(Arc::new(PluginTools(plugins.clone())));
    hub.set_audit(Arc::new(plugins.clone()));
}
