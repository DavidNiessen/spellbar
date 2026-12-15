use std::fs;
use std::time::{Duration, Instant};

use spellbar_index::IndexPreferences;

use super::*;
use crate::extract::tests::{FakeRecognizer, pdf, zip};

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn settings() -> ContentSettings {
    ContentSettings {
        pause_on_battery: false,
        ..ContentSettings::default()
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
    files: Arc<FileIndex>,
    index: ContentIndexer,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("home");
    fs::create_dir_all(root.join("docs/deep")).expect("mkdir");
    fs::create_dir_all(root.join("private")).expect("mkdir");
    fs::write(root.join("docs/notes.md"), "Buy marmalade and tea.").expect("write");
    fs::write(
        root.join("docs/deep/report.pdf"),
        pdf("Quarterly marmalade report"),
    )
    .expect("write");
    zip(
        &root.join("docs/budget.docx"),
        &[(
            "word/document.xml",
            "<w:document xmlns:w=\"w\"><w:p><w:r><w:t>Annual budget</w:t></w:r></w:p></w:document>",
        )],
    );
    fs::write(root.join("docs/shot.png"), vec![0_u8; 2048]).expect("write");
    fs::write(root.join("docs/shot.ocr"), "Invoice number 42").expect("write");
    fs::write(root.join("docs/broken.pdf"), "%PDF-1.4 broken").expect("write");
    fs::write(root.join("private/diary.txt"), "secret marmalade").expect("write");
    fs::write(root.join("movie.mp4"), "marmalade").expect("write");
    let files = Arc::new(FileIndex::new(
        &IndexPreferences {
            roots: vec![root.clone()],
            excluded: Vec::new(),
            excluded_names: Vec::new(),
            include_hidden: false,
            max_entries: 10_000,
        },
        "",
        None,
    ));
    files.start().expect("start files");
    let data = dir.path().join("content-index");
    let index = ContentIndexer::new(
        data.clone(),
        Arc::clone(&files),
        ContentSettings {
            excluded: vec![root.join("private")],
            ..settings()
        },
        Arc::new(FakeRecognizer { available: true }),
    );
    index.start().expect("start content");
    Fixture {
        _dir: dir,
        root,
        data,
        files,
        index,
    }
}

fn find(index: &ContentIndexer, words: &str) -> Vec<String> {
    let mut found: Vec<String> = index
        .search(&ContentQuery::words(words, 20), &Cancel::new())
        .expect("search")
        .into_iter()
        .map(|found| {
            found
                .path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    found.sort();
    found
}

fn ready(index: &ContentIndexer) -> bool {
    index.status().phase == ContentPhase::Ready
}

#[test]
fn indexes_follows_changes_and_searches() {
    let fx = fixture();
    let index = &fx.index;
    wait_for("the first pass", || {
        ready(index) && index.status().indexed == 5
    });
    let status = index.status();
    assert_eq!(status.failed, 1, "the broken PDF");
    assert!(status.disk_bytes > 0);
    assert_eq!(index.availability(), Availability::Available);

    assert_eq!(find(index, "marmalade"), ["notes.md", "report.pdf"]);
    assert_eq!(find(index, "marm"), ["notes.md", "report.pdf"], "prefixes");
    assert_eq!(find(index, "MARMALADE quarterly"), ["report.pdf"]);
    assert_eq!(find(index, "budget"), ["budget.docx"]);
    assert_eq!(find(index, "invoice 42"), ["shot.png"]);
    assert_eq!(find(index, "report"), ["report.pdf"], "names count too");
    assert!(
        find(index, "secret").is_empty(),
        "excluded folders are left out"
    );

    let found = index
        .search(
            &ContentQuery {
                phrases: vec!["buy marmalade".into()],
                extensions: vec!["md".into()],
                ..ContentQuery::default()
            },
            &Cancel::new(),
        )
        .expect("search");
    assert_eq!(found.len(), 1);
    let snippet = found[0].snippet.clone().expect("snippet");
    assert_eq!(
        &snippet.text[snippet.highlights[0].clone()],
        "Buy marmalade"
    );
    assert!(!found[0].recognized);
    let image = index
        .search(&ContentQuery::words("invoice", 5), &Cancel::new())
        .expect("search");
    assert!(image[0].recognized);

    let in_deep = index
        .search(
            &ContentQuery {
                words: vec!["marmalade".into()],
                folders: vec![fx.root.join("docs/deep")],
                limit: 10,
                ..ContentQuery::default()
            },
            &Cancel::new(),
        )
        .expect("search");
    assert_eq!(in_deep.len(), 1);
    // However the folder is written: with the other separator or a trailing one.
    for folder in ["docs/deep/", "docs\\deep"] {
        let folder = fx.root.join(folder);
        if folder.is_dir() {
            let query = ContentQuery {
                words: vec!["marmalade".into()],
                folders: vec![folder],
                limit: 10,
                ..ContentQuery::default()
            };
            let found = index.search(&query, &Cancel::new()).expect("search");
            assert_eq!(found.len(), 1, "{query:?}");
        }
    }

    // A change to a file's contents, a new file and a removed one.
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(fx.root.join("docs/notes.md"), "Buy honey instead.").expect("write");
    fs::write(fx.root.join("docs/new.txt"), "fresh honey").expect("write");
    fs::remove_file(fx.root.join("docs/budget.docx")).expect("remove");
    wait_for("the changes", || {
        find(index, "honey") == ["new.txt", "notes.md"] && find(index, "budget").is_empty()
    });
    assert_eq!(find(index, "marmalade"), ["report.pdf"]);

    // A folder removed with everything in it.
    fs::remove_dir_all(fx.root.join("docs/deep")).expect("remove");
    wait_for("the removed folder", || find(index, "quarterly").is_empty());
    assert_eq!(fx.files.status().phase, IndexPhase::Ready);
}

#[test]
fn settings_rebuild_and_turning_off() {
    let fx = fixture();
    let index = &fx.index;
    wait_for("the first pass", || {
        ready(index) && index.status().indexed == 5
    });

    // Images no longer read: their entries go.
    index.configure(ContentSettings {
        kinds: vec![ContentKind::Text, ContentKind::Pdf, ContentKind::Office],
        ..settings()
    });
    wait_for("the new kinds", || {
        find(index, "invoice").is_empty() && ready(index)
    });
    assert_eq!(
        find(index, "secret"),
        ["diary.txt"],
        "the exclusion went away"
    );

    index.rebuild();
    wait_for("the rebuild", || {
        ready(index) && index.status().indexed == 5
    });

    index.configure(ContentSettings {
        enabled: false,
        ..settings()
    });
    wait_for("turning off", || index.status().phase == ContentPhase::Off);
    assert!(!fx.data.exists(), "turning off deletes the index");
    assert!(matches!(index.availability(), Availability::Unavailable(_)));
    assert!(
        index
            .search(&ContentQuery::words("tea", 5), &Cancel::new())
            .is_err()
    );

    index.configure(settings());
    wait_for("turning on", || ready(index) && index.status().indexed == 6);
}

#[test]
fn reopens_without_reading_files_again() {
    let fx = fixture();
    wait_for("the first pass", || {
        ready(&fx.index) && fx.index.status().indexed == 5
    });
    let data = fx.data.clone();
    let files = Arc::clone(&fx.files);
    drop(fx.index);
    // A recognizer that is gone: the image keeps its text from before.
    let index = ContentIndexer::new(
        data,
        files,
        ContentSettings {
            excluded: vec![fx.root.join("private")],
            ..settings()
        },
        Arc::new(FakeRecognizer { available: false }),
    );
    index.start().expect("start");
    wait_for("reopening", || ready(&index));
    assert_eq!(find(&index, "invoice"), ["shot.png"]);
    assert_eq!(index.status().indexed, 5);
}
