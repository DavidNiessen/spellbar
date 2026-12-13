//! The built-in AI commands (AI-4): writing tools that work on the selected text.

use spellbar_ai::ipc::{Message, Role};

/// What a built-in command does with its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Rewrites the text: the answer can replace it, and the changes are shown.
    Rewrite,
    /// Answers about the text, such as a summary.
    About,
}

/// A built-in AI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// The command's name in its item ID: `ai:fix-grammar`.
    pub id: &'static str,
    /// Its title.
    pub title: &'static str,
    /// Its subtitle.
    pub subtitle: &'static str,
    /// Glyph.
    pub icon: &'static str,
    /// Search keywords.
    pub keywords: &'static [&'static str],
    /// What it does with the text.
    pub kind: Kind,
    /// The instruction, before the text. `{1}` is the command's argument.
    pub instruction: &'static str,
    /// Its argument: a name and its choices (free text when empty), with the default.
    pub argument: Option<(&'static str, &'static [&'static str], &'static str)>,
}

/// Instructions for rewrites.
pub const REWRITE_SYSTEM: &str = "You are a careful writing assistant. The user gives you a \
    text and says how to change it. Reply with the changed text only: no introduction, no \
    quotes around it, no explanation. Keep the language of the text unless asked to translate, \
    and keep its formatting: line breaks, lists and Markdown.";

/// Instructions for answers about a text.
pub const ABOUT_SYSTEM: &str = "You are a helpful assistant running privately on the user's \
    computer. Answer about the text the user gives you, clearly and briefly, in the language of \
    the request. Use Markdown for lists and code.";

/// The tones Change Tone offers.
const TONES: &[&str] = &["Professional", "Friendly", "Casual", "Confident", "Direct"];

/// Every built-in command, in the order they are listed.
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "fix-grammar",
        title: "Fix Spelling and Grammar",
        subtitle: "AI · Corrects mistakes in the selected text",
        icon: "spell-check",
        keywords: &["proofread", "typos", "correct", "grammar", "spelling"],
        kind: Kind::Rewrite,
        instruction: "Fix the spelling, grammar and punctuation of this text. Change nothing \
            else: keep the wording, tone and formatting.",
        argument: None,
    },
    Builtin {
        id: "improve-writing",
        title: "Improve Writing",
        subtitle: "AI · Clearer, smoother wording",
        icon: "sparkles",
        keywords: &["rewrite", "rephrase", "polish", "edit"],
        kind: Kind::Rewrite,
        instruction: "Improve this text: make it clearer and read more smoothly, fix any \
            mistakes, and keep its meaning, tone and length about the same.",
        argument: None,
    },
    Builtin {
        id: "make-shorter",
        title: "Make Shorter",
        subtitle: "AI · Says the same in fewer words",
        icon: "minimize",
        keywords: &["shorten", "concise", "condense", "trim"],
        kind: Kind::Rewrite,
        instruction: "Make this text shorter: about half as long, keeping every important \
            point and its tone.",
        argument: None,
    },
    Builtin {
        id: "make-longer",
        title: "Make Longer",
        subtitle: "AI · Expands the text with more detail",
        icon: "maximize",
        keywords: &["expand", "elaborate", "lengthen", "more detail"],
        kind: Kind::Rewrite,
        instruction: "Make this text longer: about twice as long, adding useful detail and \
            examples in the same tone. Do not invent facts about real people or events.",
        argument: None,
    },
    Builtin {
        id: "change-tone",
        title: "Change Tone",
        subtitle: "AI · Professional, friendly, casual…",
        icon: "message-circle",
        keywords: &["tone", "formal", "friendly", "casual", "polite", "rewrite"],
        kind: Kind::Rewrite,
        instruction: "Rewrite this text in a {1} tone. Keep its meaning and roughly its length.",
        argument: Some(("Tone", TONES, "Professional")),
    },
    Builtin {
        id: "summarize",
        title: "Summarize",
        subtitle: "AI · The key points of the selected text",
        icon: "list",
        keywords: &["summary", "tldr", "key points", "digest"],
        kind: Kind::About,
        instruction: "Summarize this text in a few short bullet points with the key points.",
        argument: None,
    },
    Builtin {
        id: "explain",
        title: "Explain",
        subtitle: "AI · Explains the selected text or code simply",
        icon: "lightbulb",
        keywords: &["explain", "what does this mean", "clarify", "eli5", "code"],
        kind: Kind::About,
        instruction: "Explain this simply, as to a smart person new to the topic. For code, \
            say what it does and how.",
        argument: None,
    },
    Builtin {
        id: "translate",
        title: "Translate Selection",
        subtitle: "AI · Into your language, or the one you pick",
        icon: "languages",
        keywords: &[
            "translate",
            "translation",
            "language",
            "english",
            "german",
            "french",
            "spanish",
        ],
        kind: Kind::Rewrite,
        instruction: "Translate this text into {1}. Keep its formatting.",
        argument: Some(("Language", &[], "Your language")),
    },
];

impl Builtin {
    /// The built-in command named `id`.
    pub fn find(id: &str) -> Option<&'static Self> {
        BUILTINS.iter().find(|builtin| builtin.id == id)
    }

    /// The conversation that asks the model to do this to `text`, with `argument` (or the
    /// default) in the instruction.
    pub fn messages(&self, text: &str, argument: Option<&str>) -> Vec<Message> {
        let value = argument
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or(self.argument.map(|(_, _, default)| default))
            .unwrap_or_default();
        let instruction = self.instruction.replace("{1}", value);
        let system = match self.kind {
            Kind::Rewrite => REWRITE_SYSTEM,
            Kind::About => ABOUT_SYSTEM,
        };
        vec![
            Message::new(Role::System, system),
            Message::new(
                Role::User,
                format!("{instruction}\n\nText:\n\"\"\"\n{text}\n\"\"\""),
            ),
        ]
    }
}

/// Instructions for questions from root search and new chats.
pub const ASSISTANT_SYSTEM: &str = "You are Spellbar's assistant, running privately on the \
    user's computer. Answer accurately and concisely. Use Markdown for lists, tables and code \
    when it helps. If you are not sure, say so.";

/// The conversation for a question asked in root search.
pub fn question(text: &str) -> Vec<Message> {
    vec![
        Message::new(Role::System, ASSISTANT_SYSTEM),
        Message::new(Role::User, text.trim()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instructions_take_the_argument_or_its_default() {
        let tone = Builtin::find("change-tone").expect("built in");
        let messages = tone.messages("hey there", Some("Friendly"));
        assert!(
            messages[1]
                .content
                .starts_with("Rewrite this text in a Friendly tone.")
        );
        assert!(messages[1].content.ends_with("\"\"\"\nhey there\n\"\"\""));
        let messages = tone.messages("hey", None);
        assert!(messages[1].content.contains("Professional"));
        assert_eq!(messages[0].content, REWRITE_SYSTEM);
        let summary = Builtin::find("summarize").expect("built in");
        assert_eq!(summary.messages("x", None)[0].content, ABOUT_SYSTEM);
    }

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<_> = BUILTINS.iter().map(|builtin| builtin.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), BUILTINS.len());
    }
}
