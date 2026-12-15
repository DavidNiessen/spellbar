//! Spellbar's own tools: what the model may do with Spellbar's features.

use std::sync::Arc;

use serde_json::{Value, json};
use spellbar_ai::agent::CancelToken;
use spellbar_ai::ipc::ToolSpec;

use super::{Policy, Tool, ToolProvider, ToolRunner, ToolSource};

/// A Spellbar tool: `spellbar:<id>`, named `name` for the model, allowed by default (see
/// [`Tool::with_policy`]).
pub fn tool(
    id: &str,
    name: &str,
    title: &str,
    description: &str,
    input_schema: Value,
    runner: impl ToolRunner + 'static,
) -> Tool {
    Tool {
        key: format!("spellbar:{id}"),
        spec: ToolSpec {
            name: name.into(),
            description: description.into(),
            input_schema,
        },
        title: title.into(),
        summary: None,
        source: ToolSource::Spellbar,
        default_policy: Policy::Allow,
        capabilities: Vec::new(),
        runner: Arc::new(runner),
        consent: None,
    }
}

/// The current date and time, with the time zone.
pub fn current_time() -> Tool {
    tool(
        "current-time",
        "current_time",
        "Current Date and Time",
        "The current local date, time, weekday and time zone.",
        json!({ "type": "object", "properties": {} }),
        |_: &Value, _: &CancelToken| {
            let zone = jiff::tz::TimeZone::system();
            let now = jiff::Timestamp::now().to_zoned_datetime(zone.clone());
            Ok(format!(
                "{} ({}), time zone {}",
                now.strftime("%Y-%m-%d %H:%M"),
                now.strftime("%A"),
                zone.iana_name().unwrap_or("local")
            ))
        },
    )
    .with_summary("Tells the AI today's date, the time and your time zone.")
}

/// What Spellbar's tools reach in the app. Each answers text for the model or a message
/// saying what went wrong.
pub trait Services: Send + Sync {
    /// Paths of indexed files and folders matching `query` (the file search's syntax), best
    /// first.
    ///
    /// # Errors
    ///
    /// When file search is off or not ready.
    fn search_files(&self, query: &str, limit: usize) -> Result<Vec<String>, String>;

    /// The text of the latest clips, newest first.
    ///
    /// # Errors
    ///
    /// When clipboard history is off.
    fn clipboard_history(&self, count: usize) -> Result<Vec<String>, String>;

    /// Today's events, one line each: time, title, location.
    ///
    /// # Errors
    ///
    /// When calendars are off or cannot be read.
    fn calendar_today(&self) -> Result<Vec<String>, String>;

    /// The quicklinks: name and link.
    fn quicklinks(&self) -> Vec<(String, String)>;

    /// Opens the quicklink named `name` with `arguments`; answers what was opened.
    ///
    /// # Errors
    ///
    /// When there is no such quicklink or it cannot be opened.
    fn open_quicklink(&self, name: &str, arguments: &[String]) -> Result<String, String>;

    /// Adds a snippet; answers its name.
    ///
    /// # Errors
    ///
    /// When it cannot be saved.
    fn create_snippet(&self, name: &str, text: &str, keyword: &str) -> Result<String, String>;

    /// Running and finished timers, one line each.
    fn timers(&self) -> Vec<String>;

    /// Starts a timer from text such as `10 minutes tea` or `at 15:30 call`; answers when it
    /// ends.
    ///
    /// # Errors
    ///
    /// When the text names no duration or time.
    fn start_timer(&self, request: &str) -> Result<String, String>;
}

fn text(arguments: &Value, key: &str) -> String {
    arguments[key]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn lines(items: &[String], none: &str) -> String {
    if items.is_empty() {
        none.to_owned()
    } else {
        items.join("\n")
    }
}

/// Spellbar's tools over `services`, with their default policies: reading files, today's
/// calendar and timers needs no approval; clipboard history asks each time; opening links,
/// adding snippets and starting timers ask the first time in a chat.
pub fn spellbar_tools(services: &Arc<dyn Services>) -> Vec<Tool> {
    let makers: [fn(Arc<dyn Services>) -> Tool; 7] = [
        search_files,
        clipboard_history,
        calendar_today,
        open_quicklink,
        create_snippet,
        list_timers,
        start_timer,
    ];
    std::iter::once(current_time())
        .chain(makers.iter().map(|make| make(Arc::clone(services))))
        .collect()
}

fn search_files(s: Arc<dyn Services>) -> Tool {
    tool(
        "search-files",
        "search_files",
        "Search Files",
        "Finds files and folders on this computer by name. Supports words, `ext:pdf`, \
         `kind:image`, `in:Documents` and `modified:today`. Answers their paths.",
        json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "What to look for" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
            },
            "required": ["query"]
        }),
        move |arguments: &Value, _: &CancelToken| {
            let query = text(arguments, "query");
            if query.is_empty() {
                return Err("Give a query.".into());
            }
            let limit = arguments["limit"].as_u64().unwrap_or(10).clamp(1, 50);
            let limit = usize::try_from(limit).unwrap_or(10);
            Ok(lines(&s.search_files(&query, limit)?, "No files found."))
        },
    )
    .with_summary("Finds files and folders on this computer by name.")
    .with_capabilities(&["Search the file index"])
}

fn clipboard_history(s: Arc<dyn Services>) -> Tool {
    tool(
        "clipboard-history",
        "read_clipboard_history",
        "Read Clipboard History",
        "Reads the text of the most recently copied items, newest first.",
        json!({
            "type": "object",
            "properties": {
                "count": { "type": "integer", "minimum": 1, "maximum": 20 }
            }
        }),
        move |arguments: &Value, _: &CancelToken| {
            let count = arguments["count"].as_u64().unwrap_or(5).clamp(1, 20);
            let clips = s.clipboard_history(usize::try_from(count).unwrap_or(5))?;
            let numbered: Vec<String> = clips
                .into_iter()
                .enumerate()
                .map(|(index, clip)| format!("{}. {clip}", index + 1))
                .collect();
            Ok(lines(&numbered, "Clipboard history is empty."))
        },
    )
    .with_summary("Reads the text of what you copied most recently.")
    .with_policy(Policy::Ask)
    .with_capabilities(&["Read clipboard history"])
}

fn calendar_today(s: Arc<dyn Services>) -> Tool {
    tool(
        "calendar-today",
        "calendar_today",
        "Today's Calendar",
        "Lists today's events from the user's calendars: time, title and location.",
        json!({ "type": "object", "properties": {} }),
        move |_: &Value, _: &CancelToken| Ok(lines(&s.calendar_today()?, "No events today.")),
    )
    .with_summary("Reads today's events from your calendars.")
    .with_capabilities(&["Read your calendars"])
}

fn open_quicklink(s: Arc<dyn Services>) -> Tool {
    let names: Vec<String> = s.quicklinks().into_iter().map(|(name, _)| name).collect();
    let description = if names.is_empty() {
        "Opens one of the user's quicklinks (saved links and searches) by name.".to_owned()
    } else {
        format!(
            "Opens one of the user's quicklinks (saved links and searches) by name, with \
             values for its arguments. Quicklinks: {}.",
            names.join(", ")
        )
    };
    tool(
        "open-quicklink",
        "open_quicklink",
        "Open Quicklink",
        &description,
        json!({
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "arguments": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["name"]
        }),
        move |arguments: &Value, _: &CancelToken| {
            let values: Vec<String> = arguments["arguments"]
                .as_array()
                .map(|values| {
                    values
                        .iter()
                        .filter_map(|value| value.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            s.open_quicklink(&text(arguments, "name"), &values)
        },
    )
    .with_summary("Opens one of your quicklinks by its name.")
    .with_policy(Policy::AskOnce)
    .with_capabilities(&["Open links and apps"])
}

fn create_snippet(s: Arc<dyn Services>) -> Tool {
    tool(
        "create-snippet",
        "create_snippet",
        "Create Snippet",
        "Saves a text snippet the user can paste later, optionally expanded from a keyword.",
        json!({
            "type": "object",
            "properties": {
                "name": { "type": "string" },
                "text": { "type": "string" },
                "keyword": { "type": "string", "description": "Typed to expand it; optional" }
            },
            "required": ["name", "text"]
        }),
        move |arguments: &Value, _: &CancelToken| {
            let name = s.create_snippet(
                &text(arguments, "name"),
                arguments["text"].as_str().unwrap_or_default(),
                &text(arguments, "keyword"),
            )?;
            Ok(format!("Saved the snippet “{name}”."))
        },
    )
    .with_summary("Saves a new snippet for you, with a keyword if you ask for one.")
    .with_policy(Policy::AskOnce)
    .with_capabilities(&["Add to your snippets"])
}

fn list_timers(s: Arc<dyn Services>) -> Tool {
    tool(
        "list-timers",
        "list_timers",
        "List Timers",
        "Lists the user's timers and stopwatches with their time left.",
        json!({ "type": "object", "properties": {} }),
        move |_: &Value, _: &CancelToken| Ok(lines(&s.timers(), "No timers.")),
    )
    .with_summary("Reads your timers and stopwatches and the time they have left.")
}

fn start_timer(s: Arc<dyn Services>) -> Tool {
    tool(
        "start-timer",
        "start_timer",
        "Start Timer",
        "Starts a timer: a duration and an optional label (`10 minutes tea`, `1h30m`) or \
         an end time (`at 15:30 call Sam`).",
        json!({
            "type": "object",
            "properties": { "request": { "type": "string" } },
            "required": ["request"]
        }),
        move |arguments: &Value, _: &CancelToken| s.start_timer(&text(arguments, "request")),
    )
    .with_summary("Starts a timer for you, for a length of time or until a time of day.")
    .with_policy(Policy::AskOnce)
    .with_capabilities(&["Start timers"])
}

/// Spellbar's tools, made anew each time so they follow the app (the quicklinks' names).
pub struct SpellbarTools(pub Arc<dyn Services>);

impl std::fmt::Debug for SpellbarTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SpellbarTools")
    }
}

impl ToolProvider for SpellbarTools {
    fn tools(&self) -> Vec<Tool> {
        spellbar_tools(&self.0)
    }
}

/// A fixed set of Spellbar tools.
#[derive(Debug, Default)]
pub struct BuiltinTools(pub Vec<Tool>);

impl ToolProvider for BuiltinTools {
    fn tools(&self) -> Vec<Tool> {
        self.0.clone()
    }
}
