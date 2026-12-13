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
        source: ToolSource::Spellbar,
        default_policy: Policy::Allow,
        capabilities: Vec::new(),
        runner: Arc::new(runner),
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
}

/// A fixed set of Spellbar tools.
#[derive(Debug, Default)]
pub struct BuiltinTools(pub Vec<Tool>);

impl ToolProvider for BuiltinTools {
    fn tools(&self) -> Vec<Tool> {
        self.0.clone()
    }
}
