//! A synthetic root search corpus: apps, commands, quicklinks and snippets with titles,
//! subtitles and keywords drawn from common launcher words, the same for every run.

use std::sync::Arc;

use spellbar_core::providers::CalculatorProvider;
use spellbar_core::{
    Item, ItemId, ItemKind, RankingSettings, SearchEngine, SectionKind, StaticProvider,
};
use spellbar_store::Store;

const WORDS: &[&str] = &[
    "terminal",
    "text",
    "editor",
    "visual",
    "studio",
    "code",
    "calendar",
    "calculator",
    "mail",
    "music",
    "player",
    "photo",
    "viewer",
    "system",
    "settings",
    "monitor",
    "disk",
    "utility",
    "network",
    "manager",
    "file",
    "browser",
    "notes",
    "reminder",
    "weather",
    "clock",
    "timer",
    "screen",
    "capture",
    "recorder",
    "video",
    "audio",
    "mixer",
    "chat",
    "office",
    "writer",
    "sheet",
    "slides",
    "draw",
    "paint",
    "image",
    "scanner",
    "printer",
    "backup",
    "archive",
    "password",
    "keychain",
    "font",
    "book",
    "map",
    "camera",
    "game",
    "chess",
    "solitaire",
    "dictionary",
    "translate",
    "café",
    "résumé",
    "日本語",
    "入力",
    "über",
    "toolbox",
    "launcher",
    "server",
    "client",
    "database",
    "query",
    "console",
    "debug",
    "profiler",
];

/// What a keystroke benchmark types: each query is typed a character at a time.
pub const TYPED: &[&str] = &[
    "terminal",
    "visual studio",
    "vsc",
    "cafe",
    "set disk",
    "xqzzy",
    "2+2*3",
    "résumé",
];

/// Deterministic xorshift, so every run builds the same corpus.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::from(u32::MAX)).unwrap_or(0)
    }

    fn word(&mut self) -> &'static str {
        WORDS[self.next() % WORDS.len()]
    }
}

fn title_case(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn items(provider: &str, kind: ItemKind, count: usize, rng: &mut Rng) -> Vec<Item> {
    (0..count)
        .map(|i| {
            let words = 1 + rng.next() % 4;
            let title: Vec<String> = (0..words).map(|_| title_case(rng.word())).collect();
            let mut item = Item::new(ItemId::new(provider, &i.to_string()), title.join(" "))
                .with_kind(kind)
                .with_keywords((0..rng.next() % 3).map(|_| rng.word().to_owned()));
            if rng.next().is_multiple_of(2) {
                item.subtitle = Some(format!("{} {}", rng.word(), rng.word()));
            }
            item
        })
        .collect()
}

/// An engine over `size` items split like a real root search (a fifth apps, three tenths
/// commands, a fifth quicklinks, three tenths snippets), the calculator and some history.
///
/// # Panics
///
/// When the in-memory store cannot be opened.
pub fn engine(size: usize) -> SearchEngine {
    let store = Store::open_in_memory().expect("an in-memory store");
    let engine = SearchEngine::new(store, RankingSettings::default());
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let sources = [
        ("apps", SectionKind::Applications, ItemKind::Application, 2),
        ("cmd", SectionKind::Commands, ItemKind::Command, 3),
        ("links", SectionKind::Quicklinks, ItemKind::Quicklink, 2),
        ("snip", SectionKind::Snippets, ItemKind::Snippet, 3),
    ];
    for (id, section, kind, tenths) in sources {
        engine.register(Arc::new(StaticProvider::new(
            id,
            section,
            items(id, kind, size * tenths / 10, &mut rng),
        )));
    }
    engine.register(Arc::new(CalculatorProvider::default()));
    for (query, key) in [
        ("t", "apps:1"),
        ("te", "apps:2"),
        ("ter", "cmd:3"),
        ("c", "snip:4"),
    ] {
        for _ in 0..3 {
            if let Err(error) = engine.record_selection(query, &ItemId::from(key)) {
                eprintln!("could not record history: {error}");
            }
        }
    }
    engine
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_same_corpus_of_the_asked_size() {
        let engine = engine(1_000);
        let first = engine.search("term", 8);
        assert!(first.items().count() > 0);
        let again = super::engine(1_000).search("term", 8);
        let titles = |response: &spellbar_core::SearchResponse| {
            response
                .items()
                .map(|scored| scored.item.title.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&first), titles(&again));
    }
}
