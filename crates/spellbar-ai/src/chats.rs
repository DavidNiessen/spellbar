//! Conversations of the chat window (AI-3), kept in SQLite in the data folder
//! (`ai-chats.sqlite`). Nothing leaves the computer.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::ipc::{Message, Role, ToolCall};

/// The schema version this code writes.
const SCHEMA: i64 = 3;

/// Longest title, in characters.
const TITLE_CHARS: usize = 60;

/// Text attached to a message: the selection, the clipboard, a file's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Attachment {
    /// Shown on the attachment's chip, such as "Selected text".
    pub title: String,
    /// The text the model reads.
    pub text: String,
}

/// A message as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ChatMessage {
    /// Its ID. Below 2^32: the window gets it as a number.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub id: i64,
    /// Who wrote it.
    pub role: Role,
    /// Its text (Markdown for answers).
    pub content: String,
    /// What was attached to it.
    pub attachments: Vec<Attachment>,
    /// The tools an answer called.
    pub tool_calls: Vec<ToolCall>,
    /// For a tool's result (`content`): which call it answers and how it went.
    pub tool: Option<ToolRun>,
    /// When, in milliseconds since 1970.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub created: i64,
}

/// A tool call that ran or was refused, kept with its result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ToolRun {
    /// The call's ID in the answer.
    pub call_id: String,
    /// The tool's name, as the model saw it.
    pub name: String,
    /// Its title for people.
    pub title: String,
    /// Where it comes from: Spellbar, a plugin's name or an MCP server's.
    pub source: String,
    /// The arguments, as JSON text.
    pub arguments: String,
    /// How it went.
    pub status: ToolStatus,
}

/// How a tool call went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ToolStatus {
    /// It ran.
    Done,
    /// It ran and failed.
    Failed,
    /// The user, or the tool's policy, refused it.
    Denied,
}

/// What a message holds beyond its text, as stored.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Extra {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<ToolRun>,
}

/// A conversation in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ChatSummary {
    /// Its ID. Below 2^32: the window gets it as a number.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub id: i64,
    /// Its title.
    pub title: String,
    /// The start of its last message.
    pub preview: String,
    /// Last change, in milliseconds since 1970.
    #[cfg_attr(feature = "specta", specta(type = f64))]
    pub updated: i64,
}

/// A whole conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Chat {
    /// Its ID. Below 2^32: the window gets it as a number.
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub id: i64,
    /// Its title.
    pub title: String,
    /// Instructions for the model in this chat; empty for the preset's or the default ones.
    pub system_prompt: String,
    /// The preset that answers, by ID; the default assistant when `None`.
    pub preset: Option<String>,
    /// Its messages, oldest first.
    pub messages: Vec<ChatMessage>,
}

impl Chat {
    /// The conversation as the model reads it: the system prompt (this chat's or
    /// `default_system`), then every message with its attachments in front of it.
    pub fn transcript(&self, default_system: &str) -> Vec<Message> {
        let system = if self.system_prompt.trim().is_empty() {
            default_system
        } else {
            &self.system_prompt
        };
        let mut messages = vec![Message::new(Role::System, system)];
        messages.extend(self.messages.iter().map(|message| {
            let content = with_attachments(&message.content, &message.attachments);
            match (&message.tool, message.role) {
                (Some(run), Role::Tool) => Message::tool_result(run.call_id.clone(), content),
                _ => Message {
                    tool_calls: message.tool_calls.clone(),
                    ..Message::new(message.role, content)
                },
            }
        }));
        messages
    }
}

/// `text` with the attachments in front of it, each in a fenced block under its title.
pub fn with_attachments(text: &str, attachments: &[Attachment]) -> String {
    if attachments.is_empty() {
        return text.to_owned();
    }
    let mut out = String::new();
    for attachment in attachments {
        out.push_str(&attachment.title);
        out.push_str(":\n```\n");
        out.push_str(attachment.text.trim_end());
        out.push_str("\n```\n\n");
    }
    out.push_str(text);
    out
}

/// Why the chat store failed.
#[derive(Debug, thiserror::Error)]
#[error("chat history: {0}")]
pub struct ChatError(String);

impl From<rusqlite::Error> for ChatError {
    fn from(error: rusqlite::Error) -> Self {
        Self(error.to_string())
    }
}

/// The conversations.
#[derive(Debug)]
pub struct ChatStore {
    connection: Mutex<Connection>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A title from the first words of `text`.
pub fn title_from(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("New Chat");
    if line.chars().count() <= TITLE_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE_CHARS).collect();
    let cut = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(head, _)| head)
        .trim_end_matches([',', '.', ':', ';']);
    format!("{cut}…")
}

fn role_name(role: Role) -> &'static str {
    role.as_str()
}

fn parse_role(text: &str) -> Role {
    match text {
        "system" => Role::System,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        _ => Role::User,
    }
}

impl ChatStore {
    /// Opens (creating) the store at `path`.
    ///
    /// # Errors
    ///
    /// When the file cannot be opened or migrated.
    pub fn open(path: &Path) -> Result<Self, ChatError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| ChatError(error.to_string()))?;
        }
        Self::setup(Connection::open(path)?)
    }

    /// A store in memory, for tests.
    ///
    /// # Errors
    ///
    /// Never in practice.
    pub fn in_memory() -> Result<Self, ChatError> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(connection: Connection) -> Result<Self, ChatError> {
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "journal_mode", "wal")?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version > SCHEMA {
            return Err(ChatError(format!(
                "written by a newer Spellbar (schema {version})"
            )));
        }
        if version < 1 {
            connection.execute_batch(
                "CREATE TABLE conversations (
                    id INTEGER PRIMARY KEY,
                    title TEXT NOT NULL,
                    system_prompt TEXT NOT NULL DEFAULT '',
                    created INTEGER NOT NULL,
                    updated INTEGER NOT NULL
                );
                CREATE TABLE messages (
                    id INTEGER PRIMARY KEY,
                    conversation INTEGER NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                    role TEXT NOT NULL,
                    content TEXT NOT NULL,
                    attachments TEXT NOT NULL DEFAULT '[]',
                    created INTEGER NOT NULL
                );
                CREATE INDEX messages_by_conversation ON messages(conversation, id);
                PRAGMA user_version = 1;",
            )?;
        }
        if version < 2 {
            connection.execute_batch(
                "ALTER TABLE messages ADD COLUMN extra TEXT NOT NULL DEFAULT '{}';
                PRAGMA user_version = 2;",
            )?;
        }
        if version < 3 {
            connection.execute_batch(
                "ALTER TABLE conversations ADD COLUMN preset TEXT;
                PRAGMA user_version = 3;",
            )?;
        }
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Conversations, last changed first; with `query`, those whose title or messages
    /// contain it (case-insensitive for ASCII).
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn list(&self, query: &str) -> Result<Vec<ChatSummary>, ChatError> {
        let connection = self.lock();
        let pattern = format!(
            "%{}%",
            query
                .trim()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut statement = connection.prepare(
            "SELECT c.id, c.title, c.updated,
                COALESCE((SELECT substr(content, 1, 160) FROM messages m
                          WHERE m.conversation = c.id ORDER BY m.id DESC LIMIT 1), '')
             FROM conversations c
             WHERE ?1 = '%%' OR c.title LIKE ?1 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM messages m WHERE m.conversation = c.id
                           AND m.content LIKE ?1 ESCAPE '\\')
             ORDER BY c.updated DESC, c.id DESC",
        )?;
        let rows = statement.query_map(params![pattern], |row| {
            let preview: String = row.get(3)?;
            Ok(ChatSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                updated: row.get(2)?,
                preview: preview.split_whitespace().collect::<Vec<_>>().join(" "),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Starts a conversation.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn create(&self, title: &str, system_prompt: &str) -> Result<i64, ChatError> {
        let connection = self.lock();
        let now = now_ms();
        connection.execute(
            "INSERT INTO conversations (title, system_prompt, created, updated)
             VALUES (?1, ?2, ?3, ?3)",
            params![title, system_prompt, now],
        )?;
        Ok(connection.last_insert_rowid())
    }

    /// A conversation with its messages.
    ///
    /// # Errors
    ///
    /// When it does not exist or the database fails.
    pub fn get(&self, id: i64) -> Result<Chat, ChatError> {
        let connection = self.lock();
        let (title, system_prompt, preset) = connection
            .query_row(
                "SELECT title, system_prompt, preset FROM conversations WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?
            .ok_or_else(|| ChatError("this chat was deleted".into()))?;
        let mut statement = connection.prepare(
            "SELECT id, role, content, attachments, created, extra FROM messages
             WHERE conversation = ?1 ORDER BY id",
        )?;
        let messages = statement
            .query_map(params![id], |row| {
                let attachments: String = row.get(3)?;
                let extra: Extra =
                    serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default();
                Ok(ChatMessage {
                    id: row.get(0)?,
                    role: parse_role(&row.get::<_, String>(1)?),
                    content: row.get(2)?,
                    attachments: serde_json::from_str(&attachments).unwrap_or_default(),
                    tool_calls: extra.calls,
                    tool: extra.run,
                    created: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Chat {
            id,
            title,
            system_prompt,
            preset,
            messages,
        })
    }

    /// Adds a message; answers its ID.
    ///
    /// # Errors
    ///
    /// When the conversation does not exist or the database fails.
    pub fn append(
        &self,
        conversation: i64,
        role: Role,
        content: &str,
        attachments: &[Attachment],
    ) -> Result<i64, ChatError> {
        self.insert(conversation, role, content, attachments, &Extra::default())
    }

    /// Adds an answer that calls tools; answers its ID.
    ///
    /// # Errors
    ///
    /// When the conversation does not exist or the database fails.
    pub fn append_calls(
        &self,
        conversation: i64,
        content: &str,
        calls: &[ToolCall],
    ) -> Result<i64, ChatError> {
        let extra = Extra {
            calls: calls.to_vec(),
            run: None,
        };
        self.insert(conversation, Role::Assistant, content, &[], &extra)
    }

    /// Adds a tool's result; answers its ID.
    ///
    /// # Errors
    ///
    /// When the conversation does not exist or the database fails.
    pub fn append_result(
        &self,
        conversation: i64,
        run: &ToolRun,
        result: &str,
    ) -> Result<i64, ChatError> {
        let extra = Extra {
            calls: Vec::new(),
            run: Some(run.clone()),
        };
        self.insert(conversation, Role::Tool, result, &[], &extra)
    }

    fn insert(
        &self,
        conversation: i64,
        role: Role,
        content: &str,
        attachments: &[Attachment],
        extra: &Extra,
    ) -> Result<i64, ChatError> {
        let connection = self.lock();
        let now = now_ms();
        let attachments = serde_json::to_string(attachments).unwrap_or_else(|_| "[]".into());
        let extra = serde_json::to_string(extra).unwrap_or_else(|_| "{}".into());
        connection.execute(
            "INSERT INTO messages (conversation, role, content, attachments, created, extra)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                conversation,
                role_name(role),
                content,
                attachments,
                now,
                extra
            ],
        )?;
        let id = connection.last_insert_rowid();
        connection.execute(
            "UPDATE conversations SET updated = ?2 WHERE id = ?1",
            params![conversation, now],
        )?;
        Ok(id)
    }

    /// Deletes the message `from` and every later one of its conversation, for regenerating
    /// an answer or editing a question.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn truncate(&self, conversation: i64, from: i64) -> Result<(), ChatError> {
        self.lock().execute(
            "DELETE FROM messages WHERE conversation = ?1 AND id >= ?2",
            params![conversation, from],
        )?;
        Ok(())
    }

    /// Renames a conversation.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn rename(&self, id: i64, title: &str) -> Result<(), ChatError> {
        let title = title.trim();
        let title = if title.is_empty() { "New Chat" } else { title };
        self.lock().execute(
            "UPDATE conversations SET title = ?2 WHERE id = ?1",
            params![id, title],
        )?;
        Ok(())
    }

    /// Makes preset `preset` answer in conversation `id`; the default assistant for `None`.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn set_preset(&self, id: i64, preset: Option<&str>) -> Result<(), ChatError> {
        self.lock().execute(
            "UPDATE conversations SET preset = ?2 WHERE id = ?1",
            params![id, preset],
        )?;
        Ok(())
    }

    /// Changes a conversation's instructions.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn set_system_prompt(&self, id: i64, system_prompt: &str) -> Result<(), ChatError> {
        self.lock().execute(
            "UPDATE conversations SET system_prompt = ?2 WHERE id = ?1",
            params![id, system_prompt],
        )?;
        Ok(())
    }

    /// Deletes a conversation.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn delete(&self, id: i64) -> Result<(), ChatError> {
        self.lock()
            .execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Deletes every conversation.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn clear(&self) -> Result<(), ChatError> {
        self.lock().execute("DELETE FROM conversations", [])?;
        Ok(())
    }

    /// How many conversations there are.
    ///
    /// # Errors
    ///
    /// When the database fails.
    pub fn count(&self) -> Result<u64, ChatError> {
        let count: i64 =
            self.lock()
                .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_remembers_its_preset() {
        let store = ChatStore::in_memory().expect("store");
        let id = store.create("Review", "").expect("created");
        assert_eq!(store.get(id).expect("chat").preset, None);
        store.set_preset(id, Some("reviewer")).expect("set");
        assert_eq!(
            store.get(id).expect("chat").preset.as_deref(),
            Some("reviewer")
        );
        store.set_preset(id, None).expect("cleared");
        assert_eq!(store.get(id).expect("chat").preset, None);
    }

    #[test]
    fn conversations_keep_their_messages_in_order() {
        let store = ChatStore::in_memory().expect("store");
        let id = store.create("Trip", "").expect("created");
        let selection = Attachment {
            title: "Selected text".into(),
            text: "Lisbon, 3 days".into(),
        };
        store
            .append(id, Role::User, "Plan it", std::slice::from_ref(&selection))
            .expect("appended");
        let answer = store
            .append(id, Role::Assistant, "Day 1: Alfama", &[])
            .expect("appended");
        let chat = store.get(id).expect("chat");
        assert_eq!(chat.messages.len(), 2);
        assert_eq!(chat.messages[0].attachments, vec![selection]);
        let transcript = chat.transcript("Be helpful.");
        assert_eq!(transcript[0], Message::new(Role::System, "Be helpful."));
        assert_eq!(
            transcript[1].content,
            "Selected text:\n```\nLisbon, 3 days\n```\n\nPlan it"
        );

        store.truncate(id, answer).expect("truncated");
        assert_eq!(store.get(id).expect("chat").messages.len(), 1);
        store
            .set_system_prompt(id, "Answer in French.")
            .expect("set");
        assert_eq!(
            store.get(id).expect("chat").transcript("x")[0].content,
            "Answer in French."
        );
    }

    #[test]
    fn tool_calls_and_results_are_kept() {
        let store = ChatStore::in_memory().expect("store");
        let id = store.create("Files", "").expect("created");
        store
            .append(id, Role::User, "Find my notes", &[])
            .expect("appended");
        let call = ToolCall {
            id: "call_1".into(),
            name: "search_files".into(),
            arguments: r#"{"query":"notes"}"#.into(),
        };
        store
            .append_calls(id, "", std::slice::from_ref(&call))
            .expect("appended");
        let run = ToolRun {
            call_id: "call_1".into(),
            name: "search_files".into(),
            title: "Search Files".into(),
            source: "Spellbar".into(),
            arguments: call.arguments.clone(),
            status: ToolStatus::Done,
        };
        store
            .append_result(id, &run, "~/notes.md")
            .expect("appended");
        let chat = store.get(id).expect("chat");
        assert_eq!(chat.messages[1].tool_calls, vec![call.clone()]);
        assert_eq!(chat.messages[2].tool, Some(run));
        let transcript = chat.transcript("x");
        assert_eq!(transcript[2], Message::calling("", vec![call]));
        assert_eq!(transcript[3], Message::tool_result("call_1", "~/notes.md"));
    }

    #[test]
    fn listing_searches_titles_and_messages() {
        let store = ChatStore::in_memory().expect("store");
        let a = store.create("Recipes", "").expect("created");
        store
            .append(a, Role::User, "Pasta with 100% tomatoes", &[])
            .expect("appended");
        let b = store.create("Rust help", "").expect("created");
        store
            .append(b, Role::User, "Borrow checker", &[])
            .expect("appended");
        assert_eq!(store.list("").expect("listed").len(), 2);
        let found = store.list("tomato").expect("listed");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Recipes");
        assert_eq!(store.list("100%").expect("listed").len(), 1);
        assert_eq!(store.list("rust").expect("listed")[0].id, b);
        assert!(store.list("_").expect("listed").is_empty());

        store.rename(a, "  ").expect("renamed");
        assert_eq!(store.get(a).expect("chat").title, "New Chat");
        store.delete(a).expect("deleted");
        assert!(store.get(a).is_err());
        assert_eq!(store.count().expect("counted"), 1);
        store.clear().expect("cleared");
        assert_eq!(store.count().expect("counted"), 0);
    }

    #[test]
    fn titles_come_from_the_first_line() {
        assert_eq!(title_from("\n  What is Rust?  \nMore"), "What is Rust?");
        let long = "Explain the difference between a mutex and a semaphore in operating systems";
        let title = title_from(long);
        assert!(title.ends_with('…') && title.chars().count() <= TITLE_CHARS + 1);
        assert_eq!(title_from(""), "New Chat");
    }

    #[test]
    fn the_store_survives_reopening() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("ai-chats.sqlite");
        let id = {
            let store = ChatStore::open(&path).expect("store");
            store.create("Kept", "").expect("created")
        };
        let store = ChatStore::open(&path).expect("store");
        assert_eq!(store.get(id).expect("chat").title, "Kept");
    }
}
