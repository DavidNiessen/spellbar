//! Crawl, save, load and query times on a synthetic tree.
//!
//! `cargo bench -p spellbar-index` builds a tree of 200,000 files (set `SPELLBAR_BENCH_FILES` for
//! another size) in a temporary folder, indexes it, reloads the saved index and runs a mix of
//! queries. The tree is deleted afterwards.

#![allow(
    clippy::cast_precision_loss,
    reason = "timings are reported approximately"
)]

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use spellbar_index::{FileIndex, IndexPhase, IndexPreferences, Query};

const WORDS: &[&str] = &[
    "report",
    "invoice",
    "budget",
    "photo",
    "notes",
    "draft",
    "final",
    "project",
    "meeting",
    "summary",
    "design",
    "backup",
    "music",
    "video",
    "archive",
    "client",
    "release",
    "plan",
    "resume",
    "letter",
    "contract",
    "scan",
    "screenshot",
    "travel",
    "family",
    "taxes",
    "recipe",
    "lecture",
    "thesis",
    "chapter",
];
const EXTENSIONS: &[&str] = &[
    "pdf", "docx", "txt", "md", "jpg", "png", "xlsx", "rs", "ts", "json", "mp3", "zip",
];
const QUERIES: &[&str] = &[
    "r",
    "re",
    "rep",
    "report",
    "invoice 2024",
    "budget final",
    "photo travel jpg",
    "tax",
    "screenshot",
    "nothingmatches",
    "contract client pdf",
    "md",
];

/// A small deterministic generator, so every run builds the same tree.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % (1 << 31)).unwrap_or_default()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.next() % items.len()]
    }
}

fn build(root: &Path, files: usize) -> usize {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut created = 0;
    let mut folders = 0;
    while created < files {
        let depth = 1 + rng.next() % 4;
        let mut dir = root.to_path_buf();
        for level in 0..depth {
            dir.push(format!(
                "{} {}",
                rng.pick(WORDS),
                2018 + (rng.next() + level) % 8
            ));
        }
        fs::create_dir_all(&dir).expect("create folder");
        folders += 1;
        for _ in 0..(5 + rng.next() % 40).min(files - created) {
            let name = format!(
                "{}-{}_{}.{}",
                rng.pick(WORDS),
                rng.pick(WORDS),
                rng.next() % 1000,
                rng.pick(EXTENSIONS)
            );
            fs::write(dir.join(name), b"").expect("create file");
            created += 1;
        }
    }
    folders
}

fn wait(index: &FileIndex, done: impl Fn(IndexPhase) -> bool) {
    while !done(index.status().phase) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn main() {
    let files: usize = std::env::var("SPELLBAR_BENCH_FILES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(200_000);
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("home");
    let saved = dir.path().join("index.bin");

    let started = Instant::now();
    let folders = build(&root, files);
    println!(
        "built {files} files in {folders} folder paths in {:.1?}",
        started.elapsed()
    );
    let prefs = IndexPreferences {
        roots: vec![root.clone()],
        ..IndexPreferences::for_home(&root)
    };

    let started = Instant::now();
    let index = FileIndex::new(&prefs, "", Some(saved.clone()));
    index.start().expect("start");
    wait(&index, |phase| phase == IndexPhase::Ready);
    let status = index.status();
    println!(
        "crawl:  {:.2?} for {} entries, {:.1} MB in memory ({:.0} bytes per entry)",
        started.elapsed(),
        status.entries,
        status.memory as f64 / 1e6,
        status.memory as f64 / status.entries as f64
    );
    drop(index);
    let size = fs::metadata(&saved).expect("saved index").len();
    println!("saved:  {:.1} MB on disk", size as f64 / 1e6);

    let started = Instant::now();
    let index = FileIndex::new(&prefs, "", Some(saved));
    index.start().expect("start");
    wait(&index, |phase| phase != IndexPhase::Loading);
    let loaded = started.elapsed();
    wait(&index, |phase| phase == IndexPhase::Ready);
    println!(
        "reload: searchable after {loaded:.2?}, checked against the disk after {:.2?}",
        started.elapsed()
    );

    println!("queries (50 runs each, limit 50):");
    for text in QUERIES {
        let query = Query::new(text);
        let mut times = Vec::with_capacity(50);
        let mut total = 0;
        for _ in 0..50 {
            let started = Instant::now();
            total = index.search(&query, 50).total;
            times.push(started.elapsed());
        }
        times.sort();
        println!(
            "  {:<22} {:>7} matches  p50 {:>9.2?}  p95 {:>9.2?}",
            format!("{text:?}"),
            total,
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}
