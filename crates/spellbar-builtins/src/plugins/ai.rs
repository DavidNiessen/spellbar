//! AI answers for plugins (`AI.ask` and `AI.stream` in `@spellbar/api`): the app's AI layer
//! answers with the model the user chose for extensions in Settings › AI, and the plugin reads
//! the answer as it arrives.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use spellbar_ai::agent::Request;
use spellbar_ai::ipc::{Message, Outcome, Role};
use spellbar_ai::{Sink, StreamEvent};
use spellbar_plugin::PluginId;

use super::lock;
use super::streams::Inbox;

/// The feature plugins' requests name, for the per-feature provider choice.
pub const FEATURE: &str = "extensions";

/// Answers a plugin may wait for at once.
pub(super) const MAX_ANSWERS: usize = 4;

/// The longest prompt, in bytes.
const MAX_PROMPT: usize = 64 * 1024;

/// What a plugin asks.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Ask {
    pub prompt: String,
    /// Instructions that come before the prompt.
    #[serde(default)]
    pub system: Option<String>,
    /// From 0 (the same answer every time) to 2 (more varied); the provider's default when
    /// left out.
    #[serde(default)]
    pub creativity: Option<f32>,
}

impl Ask {
    /// The request for the AI layer.
    pub fn request(&self) -> Result<Request, String> {
        if self.prompt.trim().is_empty() {
            return Err("prompt must not be empty".into());
        }
        let length = self.prompt.len() + self.system.as_ref().map_or(0, String::len);
        if length > MAX_PROMPT {
            return Err(format!("a prompt can be up to {MAX_PROMPT} bytes"));
        }
        if let Some(creativity) = self.creativity
            && !(0.0..=2.0).contains(&creativity)
        {
            return Err("creativity must be from 0 to 2".into());
        }
        let mut messages = Vec::new();
        if let Some(system) = self.system.as_ref().filter(|text| !text.trim().is_empty()) {
            messages.push(Message::new(Role::System, system.as_str()));
        }
        messages.push(Message::new(Role::User, self.prompt.as_str()));
        let mut seed = [0u8; 4];
        let _ = getrandom::fill(&mut seed);
        Ok(Request {
            temperature: self.creativity,
            feature: Some(FEATURE.into()),
            ..Request::new(messages, u32::from_le_bytes(seed))
        })
    }
}

/// One answer on its way.
#[derive(Debug)]
struct Answer {
    plugin: PluginId,
    /// The AI layer's call, to cancel it.
    call: u64,
    inbox: Arc<Inbox>,
}

/// The answers plugins wait for.
#[derive(Debug, Default)]
pub(super) struct Answers {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Answer>>,
}

/// The sink that puts the AI layer's events into `inbox`.
pub(super) fn sink(inbox: Arc<Inbox>) -> Sink {
    Box::new(move |event| match event {
        StreamEvent::Token(text) => {
            inbox.push(json!({ "type": "text", "text": text }));
        }
        StreamEvent::Done(Outcome::Finished { .. }) => inbox.close(Some(json!({ "type": "done" }))),
        StreamEvent::Done(Outcome::Failed { error }) => {
            inbox.close(Some(json!({ "type": "error", "message": error })));
        }
    })
}

impl Answers {
    /// How many answers `plugin` waits for.
    pub fn count(&self, plugin: &PluginId) -> usize {
        lock(&self.open)
            .values()
            .filter(|answer| &answer.plugin == plugin)
            .count()
    }

    /// Starts an answer with `start`, which hands the AI layer its sink and returns the
    /// layer's call.
    pub fn start(
        &self,
        plugin: &PluginId,
        start: impl FnOnce(Sink) -> Result<u64, String>,
    ) -> Result<u64, String> {
        if self.count(plugin) >= MAX_ANSWERS {
            return Err(format!(
                "a plugin can wait for {MAX_ANSWERS} answers at once"
            ));
        }
        let inbox = Arc::new(Inbox::default());
        let call = start(sink(Arc::clone(&inbox)))?;
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.open).insert(
            id,
            Answer {
                plugin: plugin.clone(),
                call,
                inbox,
            },
        );
        Ok(id)
    }

    /// What arrived of answer `id`, waiting up to `wait`: the text so far in one piece, and
    /// whether it is complete. A failed answer is an error. A finished answer is forgotten.
    pub fn next(&self, plugin: &PluginId, id: u64, wait: Duration) -> Result<Value, String> {
        let inbox = lock(&self.open)
            .get(&id)
            .filter(|answer| &answer.plugin == plugin)
            .map(|answer| Arc::clone(&answer.inbox))
            .ok_or_else(|| format!("answer {id} is not on its way"))?;
        let taken = inbox.take(wait);
        if taken.closed {
            lock(&self.open).remove(&id);
        }
        let mut text = String::new();
        let mut done = false;
        for event in taken.events {
            match event["type"].as_str() {
                Some("text") => text.push_str(event["text"].as_str().unwrap_or_default()),
                Some("done") => done = true,
                _ => {
                    return Err(event["message"]
                        .as_str()
                        .unwrap_or("the model failed")
                        .to_owned());
                }
            }
        }
        Ok(json!({ "text": text, "done": done }))
    }

    /// Stops answer `id`; returns the AI layer's call to cancel.
    pub fn cancel(&self, plugin: &PluginId, id: u64) -> Option<u64> {
        let mut open = lock(&self.open);
        let owned = open.get(&id).is_some_and(|answer| &answer.plugin == plugin);
        owned.then(|| open.remove(&id)).flatten().map(|answer| {
            answer.inbox.close(None);
            answer.call
        })
    }

    /// Stops every answer of `plugin`; returns the AI layer's calls to cancel.
    pub fn cancel_all(&self, plugin: &PluginId) -> Vec<u64> {
        let mut calls = Vec::new();
        lock(&self.open).retain(|_, answer| {
            if &answer.plugin == plugin {
                answer.inbox.close(None);
                calls.push(answer.call);
                false
            } else {
                true
            }
        });
        calls
    }
}

#[cfg(test)]
mod tests {
    use spellbar_ai::ipc::{FinishReason, Usage};

    use super::*;

    fn plugin() -> PluginId {
        PluginId::parse("com.example.ai").expect("an ID")
    }

    fn ask(prompt: &str) -> Ask {
        Ask {
            prompt: prompt.into(),
            system: Some("Be brief.".into()),
            creativity: Some(0.5),
        }
    }

    #[test]
    fn builds_requests_for_the_extensions_feature() {
        let request = ask("Hello?").request().expect("a request");
        assert_eq!(request.feature.as_deref(), Some(FEATURE));
        assert_eq!(request.temperature, Some(0.5));
        assert_eq!(request.messages.len(), 2);
        assert_eq!(request.messages[0].role, Role::System);
        assert!(ask(" ").request().is_err());
        assert!(
            Ask {
                creativity: Some(3.0),
                ..ask("x")
            }
            .request()
            .is_err()
        );
        assert!(ask(&"x".repeat(MAX_PROMPT + 1)).request().is_err());
    }

    #[test]
    fn streams_an_answer_and_forgets_it_when_done() {
        let answers = Answers::default();
        let mut sinks = Vec::new();
        let id = answers
            .start(&plugin(), |sink| {
                sinks.push(sink);
                Ok(7)
            })
            .expect("started");
        let mut sink = sinks.pop().expect("a sink");
        sink(StreamEvent::Token("Hel".into()));
        sink(StreamEvent::Token("lo".into()));
        assert_eq!(
            answers.next(&plugin(), id, Duration::ZERO),
            Ok(json!({ "text": "Hello", "done": false }))
        );
        sink(StreamEvent::Done(Outcome::Finished {
            reason: FinishReason::Stop,
            usage: Usage::default(),
            tool_calls: Vec::new(),
        }));
        assert_eq!(
            answers.next(&plugin(), id, Duration::from_secs(1)),
            Ok(json!({ "text": "", "done": true }))
        );
        assert!(
            answers.next(&plugin(), id, Duration::ZERO).is_err(),
            "forgotten"
        );
    }

    #[test]
    fn failures_limits_and_cancelling() {
        let answers = Answers::default();
        let mut sinks = Vec::new();
        let id = answers
            .start(&plugin(), |sink| {
                sinks.push(sink);
                Ok(1)
            })
            .expect("started");
        (sinks.pop().expect("a sink"))(StreamEvent::Done(Outcome::Failed {
            error: "no model".into(),
        }));
        assert_eq!(
            answers.next(&plugin(), id, Duration::ZERO),
            Err("no model".into())
        );

        for call in 0..MAX_ANSWERS as u64 {
            answers.start(&plugin(), |_| Ok(call)).expect("started");
        }
        assert!(answers.start(&plugin(), |_| Ok(99)).is_err());
        let other = PluginId::parse("com.example.other").expect("an ID");
        assert_eq!(answers.cancel(&other, 2), None, "not its answer");
        assert_eq!(answers.cancel(&plugin(), 2), Some(0));
        let mut rest = answers.cancel_all(&plugin());
        rest.sort_unstable();
        assert_eq!(rest, [1, 2, 3]);
        assert_eq!(answers.count(&plugin()), 0);
        assert!(
            answers
                .start(&plugin(), |_| Err("AI is off".into()))
                .is_err()
        );
    }
}
