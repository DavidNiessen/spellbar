//! Benchmarks `SearchEngine::search` over 10,000 synthetic items.
//!
//! Besides criterion's statistics, the `latency` group prints p50/p95/p99 per query, measured
//! over many single searches, since the budget is about tail latency per keystroke.

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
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
    "telegram",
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

/// Deterministic xorshift, so every run indexes the same items.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::from(u32::MAX)).expect("fits")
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

fn engine() -> SearchEngine {
    let store = Store::open_in_memory().expect("store");
    let engine = SearchEngine::new(store, RankingSettings::default());
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let sources = [
        (
            "apps",
            SectionKind::Applications,
            ItemKind::Application,
            2_000,
        ),
        ("cmd", SectionKind::Commands, ItemKind::Command, 3_000),
        ("links", SectionKind::Quicklinks, ItemKind::Quicklink, 2_000),
        ("snip", SectionKind::Snippets, ItemKind::Snippet, 3_000),
    ];
    for (id, section, kind, count) in sources {
        engine.register(Arc::new(StaticProvider::new(
            id,
            section,
            items(id, kind, count, &mut rng),
        )));
    }
    engine.register(Arc::new(CalculatorProvider::default()));
    // Some learned history, so frecency and usage lookups are part of the measurement.
    for (query, key) in [
        ("t", "apps:1"),
        ("te", "apps:2"),
        ("ter", "cmd:3"),
        ("c", "snip:4"),
    ] {
        for _ in 0..3 {
            engine
                .record_selection(query, &ItemId::from(key))
                .expect("record");
        }
    }
    engine
}

const QUERIES: &[&str] = &[
    "t", "te", "ter", "term", "termi", "termin", "vsc", "cafe", "xqz", "vi co",
];

fn search(c: &mut Criterion) {
    let engine = engine();
    // Build the indexes before measuring.
    engine.search("warm up", 8);
    let mut group = c.benchmark_group("search_10k");
    for query in QUERIES {
        group.bench_function(*query, |b| b.iter(|| engine.search(black_box(query), 8)));
    }
    group.bench_function("empty_state", |b| b.iter(|| engine.empty_state()));
    group.finish();
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index]
}

fn latency(_: &mut Criterion) {
    let engine = engine();
    engine.search("warm up", 8);
    println!("\nlatency over 10,000 items, 8 results per section:");
    println!(
        "{:>8} {:>10} {:>10} {:>10} {:>8}",
        "query", "p50", "p95", "p99", "results"
    );
    for query in QUERIES {
        let mut samples: Vec<Duration> = (0..500)
            .map(|_| {
                let start = Instant::now();
                black_box(engine.search(black_box(query), 8));
                start.elapsed()
            })
            .collect();
        samples.sort();
        let results = engine.search(query, 8).items().count();
        println!(
            "{:>8} {:>10.2?} {:>10.2?} {:>10.2?} {:>8}",
            query,
            percentile(&samples, 0.5),
            percentile(&samples, 0.95),
            percentile(&samples, 0.99),
            results
        );
    }
    let start = Instant::now();
    let fresh = self::engine();
    fresh.search("x", 8);
    println!(
        "build engine + first search (indexing 10,000 items): {:.2?}",
        start.elapsed()
    );
}

criterion_group!(benches, search, latency);
criterion_main!(benches);
