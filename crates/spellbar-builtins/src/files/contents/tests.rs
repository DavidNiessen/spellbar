use std::sync::atomic::AtomicUsize;

use spellbar_core::ViewController;
use spellbar_core::protocol::{ListView, View};
use spellbar_platform::content_search::Snippet;

use super::super::tests::{Fixture, fixture};
use super::*;

/// An index that finds the same files for every query and records what it was asked.
struct FakeIndex {
    available: bool,
    found: Vec<ContentMatch>,
    asked: Mutex<Vec<ContentQuery>>,
}

impl ContentIndex for FakeIndex {
    fn name(&self) -> &'static str {
        "The test index"
    }

    fn availability(&self) -> Availability {
        if self.available {
            Availability::Available
        } else {
            Availability::Unavailable("Install the test index.".into())
        }
    }

    fn search(
        &self,
        query: &ContentQuery,
        _cancel: &Cancel,
    ) -> spellbar_platform::Result<Vec<ContentMatch>> {
        lock(&self.asked).push(query.clone());
        Ok(self.found.clone())
    }
}

#[derive(Default)]
struct Host {
    changes: AtomicUsize,
}

impl ContentHost for Host {
    fn results_changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }
}

struct Setup {
    files: Fixture,
    index: Arc<FakeIndex>,
    host: Arc<Host>,
    service: Arc<ContentSearch>,
}

fn setup(available: bool, found: &[(&str, Option<&str>)]) -> Setup {
    let files = fixture(&[]);
    let found = found
        .iter()
        .map(|(name, snippet)| ContentMatch {
            path: files.path(name),
            modified: None,
            snippet: snippet.map(|text| Snippet {
                text: text.to_owned(),
                highlights: Vec::new(),
            }),
            recognized: false,
        })
        .collect();
    let index = Arc::new(FakeIndex {
        available,
        found,
        asked: Mutex::new(Vec::new()),
    });
    let host = Arc::new(Host::default());
    let service = ContentSearch::new(
        vec![index.clone() as Arc<dyn ContentIndex>],
        Arc::clone(&files.service),
        host.clone(),
    );
    Setup {
        files,
        index,
        host,
        service,
    }
}

/// Waits until the host heard of `count` changes.
fn wait_for_changes(host: &Host, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.changes.load(Ordering::SeqCst) < count {
        assert!(Instant::now() < deadline, "the lookup takes too long");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn titles(items: &[Item]) -> Vec<String> {
    items.iter().map(|item| item.title.clone()).collect()
}

#[test]
fn plain_words_are_looked_for_in_contents() {
    let request = Request::new("  quarterly marmalade \"annual report\" ", 10).expect("request");
    assert_eq!(request.key, "quarterly marmalade \"annual report\"");
    assert_eq!(request.query.words, ["quarterly", "marmalade"]);
    assert_eq!(request.query.phrases, ["annual report"]);
    assert!(request.names.is_empty());
    assert_eq!(request.query.limit, 30, "a phrase is an operator");
    assert_eq!(
        Request::new("marmalade", 10).expect("request").query.limit,
        15
    );
    assert!(Request::new("   ", 10).is_none());
    assert!(
        Request::new("kind:pdf", 10).is_none(),
        "nothing to look for"
    );
}

#[test]
fn content_operator_splits_contents_from_names() {
    let request = Request::new(
        r#"Invoice content:budget content:"annual report" ext:pdf in:~/Work"#,
        10,
    )
    .expect("request");
    assert_eq!(request.query.words, ["budget"]);
    assert_eq!(request.query.phrases, ["annual report"]);
    assert_eq!(request.names, ["invoice"]);
    assert_eq!(request.query.extensions, ["pdf"]);
    let home = std::env::home_dir().expect("home");
    assert_eq!(request.query.folders, [home.join("Work")]);
}

#[test]
fn content_queries_are_claimed_and_answered_later() {
    let s = setup(
        true,
        &[
            ("Reports/old.txt", Some("the marmalade budget")),
            ("Reports/budget review.pdf", None),
            ("gone.txt", None),
        ],
    );
    assert_eq!(
        s.service.claim_query("content:marmalade"),
        Some(String::new())
    );
    assert_eq!(
        s.service.claim_query("old content:marmalade"),
        Some("old".to_owned())
    );
    assert_eq!(s.service.claim_query("marmalade"), None);
    assert_eq!(s.service.claim_query("kind:pdf budget"), None);
    // File search leaves `content:` to content search.
    assert_eq!(s.files.service.claim_query("content:x kind:pdf"), None);

    assert!(
        s.service.query_items("content:marmalade").is_empty(),
        "still looking"
    );
    wait_for_changes(&s.host, 1);
    let items = s.service.query_items("content:marmalade");
    // The file that no longer exists is left out.
    assert_eq!(titles(&items), ["old.txt", "budget review.pdf"]);
    assert_eq!(items[0].subtitle.as_deref(), Some("the marmalade budget"));
    assert_eq!(
        items[1].subtitle.as_deref(),
        Some(format!("~{}Reports", std::path::MAIN_SEPARATOR).as_str())
    );
    assert!(items[0].id.to_string().starts_with("contents:"));

    // Name filters apply to what the index found.
    assert!(
        s.service
            .query_items("content:marmalade kind:pdf")
            .is_empty()
    );
    wait_for_changes(&s.host, 2);
    let items = s.service.query_items("content:marmalade kind:pdf");
    assert_eq!(titles(&items), ["budget review.pdf"]);
    assert!(s.service.query_items("review content:marmalade").is_empty());
    wait_for_changes(&s.host, 3);
    assert_eq!(
        titles(&s.service.query_items("review content:marmalade")),
        ["budget review.pdf"]
    );
    let asked = lock(&s.index.asked);
    assert_eq!(asked[0].words, ["marmalade"]);
}

#[test]
fn root_search_looks_in_contents_only_when_asked() {
    let s = setup(
        true,
        &[
            ("Reports/old.txt", Some("budget for the marmalade")),
            ("budget-notes.md", None),
        ],
    );
    assert!(s.service.query_items("budget").is_empty());
    std::thread::sleep(ROOT_DELAY + Duration::from_millis(100));
    assert!(lock(&s.index.asked).is_empty(), "off by default");

    s.service.set_in_root(true);
    assert!(s.service.query_items("budget").is_empty());
    wait_for_changes(&s.host, 1);
    // budget-notes.md is already in the Files section by its name.
    let items = s.service.query_items("budget");
    assert_eq!(titles(&items), ["old.txt"]);
    assert_eq!(items[0].keywords, ["budget"]);
    // Queries with operators belong to file search.
    assert!(s.service.query_items("budget kind:pdf").is_empty());

    // Through the engine: the content match joins the Files section.
    s.files.engine.register(s.service.clone());
    let response = s.files.engine.search("budget", 10);
    let files: Vec<String> = response
        .sections
        .iter()
        .flat_map(|section| section.items.iter())
        .map(|scored| scored.item.title.clone())
        .collect();
    assert!(files.contains(&"old.txt".to_owned()), "{files:?}");
    assert!(files.contains(&"budget-notes.md".to_owned()), "{files:?}");
}

#[test]
fn the_view_lists_matches_once_they_arrive() {
    let s = setup(true, &[("Reports/old.txt", Some("old marmalade"))]);
    let mut view = SearchContentsView::new(Arc::clone(&s.service));
    let list = |view: &mut SearchContentsView, query: &str| -> ListView {
        match view.render(query) {
            View::List(list) => *list,
            other => panic!("not a list: {other:?}"),
        }
    };
    let empty = list(&mut view, "");
    assert!(empty.sections.is_empty());
    assert_eq!(
        empty.empty.as_ref().map(|empty| empty.title.as_str()),
        Some("Search File Contents")
    );
    let first = list(&mut view, "marmalade");
    assert!(first.loading);
    assert!(first.sections.is_empty());
    let deadline = Instant::now() + Duration::from_secs(10);
    let done = loop {
        let list = list(&mut view, "marmalade");
        if !list.loading {
            break list;
        }
        assert!(Instant::now() < deadline, "the lookup takes too long");
        std::thread::sleep(Duration::from_millis(10));
    };
    let rows = &done.sections[0].items;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "old.txt");
    assert_eq!(rows[0].subtitle.as_deref(), Some("old marmalade"));
    let detail = rows[0].detail.as_ref().expect("detail");
    assert_eq!(
        detail.markdown.as_deref(),
        Some("> old marmalade\n\n*Found in the text of this file.*"),
        "why this result"
    );
    let outcome = view
        .perform(&rows[0].id, "copy-name", &ActionContext::default())
        .expect("copy");
    assert!(matches!(
        outcome.into_action(),
        Some(spellbar_core::ActionOutcome::CopyText { text }) if text == "old.txt"
    ));
}

#[test]
fn an_unavailable_index_says_why() {
    let s = setup(false, &[("Reports/old.txt", None)]);
    let mut view = SearchContentsView::new(Arc::clone(&s.service));
    let View::List(list) = view.render("") else {
        panic!("not a list");
    };
    let empty = list.empty.expect("empty view");
    assert_eq!(empty.title, "File Contents Not Available");
    assert_eq!(
        empty.description.as_deref(),
        Some("Install the test index.")
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let View::List(list) = view.render("marmalade") else {
            panic!("not a list");
        };
        if !list.loading {
            assert_eq!(
                list.empty.map(|empty| empty.title),
                Some("File Contents Not Available".to_owned())
            );
            break;
        }
        assert!(Instant::now() < deadline, "the lookup takes too long");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(lock(&s.index.asked).is_empty(), "never asked");
}

#[test]
fn snippets_from_text_files() {
    let terms = vec!["marmalade".to_owned(), "annual report".to_owned()];
    let found =
        snippet::find("intro\n  The Marmalade  plan: annual report\n", &terms).expect("a line");
    assert_eq!(found.text, "The Marmalade plan: annual report");
    let words: Vec<&str> = found
        .highlights
        .iter()
        .map(|range| &found.text[range.clone()])
        .collect();
    assert_eq!(words, ["Marmalade", "annual report"]);
    assert!(snippet::find("nothing here", &terms).is_none());
    let long = format!("{} marmalade {}", "x".repeat(300), "y".repeat(300));
    let cut = snippet::find(&long, &terms).expect("a line");
    assert!(cut.text.starts_with('…') && cut.text.ends_with('…'));
    assert!(cut.text.chars().count() <= 162);
    assert_eq!(&cut.text[cut.highlights[0].clone()], "marmalade");

    let s = setup(true, &[]);
    let path = s.files.path("budget-notes.md");
    std::fs::write(&path, "# Notes\nThe budget for marmalade.\n").expect("write");
    let query = ContentQuery::words("marmalade", 5);
    let read = snippet::read(&path, &query).expect("a snippet");
    assert_eq!(read.text, "The budget for marmalade.");
    assert!(snippet::read(&s.files.path("Budget 2026.xlsx"), &query).is_none());
}

#[test]
fn markdown_bolds_matches_and_escapes_the_rest() {
    let snippet = Snippet {
        text: "a *b* c_d".into(),
        highlights: vec![2..5, 6..7],
    };
    assert_eq!(view::marked(&snippet), "a **\\*b\\*** **c**\\_d");
}

#[test]
#[expect(clippy::single_range_in_vec_init, reason = "one highlight each")]
fn several_indexes_are_merged_each_file_once() {
    let first = setup(
        true,
        &[("old.txt", Some("marmalade jar")), ("notes.md", None)],
    );
    for name in ["old.txt", "notes.md"] {
        std::fs::write(first.files.path(name), "the marmalade").expect("write");
    }
    let found = |name: &str| ContentMatch {
        path: first.files.path(name),
        modified: None,
        snippet: Some(Snippet {
            text: "the marmalade".into(),
            highlights: vec![4..13],
        }),
        recognized: true,
    };
    let second = Arc::new(FakeIndex {
        available: true,
        found: vec![found("notes.md"), found("old.txt")],
        asked: Mutex::new(Vec::new()),
    });
    let off = Arc::new(FakeIndex {
        available: false,
        found: Vec::new(),
        asked: Mutex::new(Vec::new()),
    });
    first.service.set_indexes(vec![
        off.clone() as Arc<dyn ContentIndex>,
        first.index.clone(),
        second.clone(),
    ]);
    assert_eq!(
        first.service.index_name(),
        "The test index, The test index and The test index"
    );
    assert_eq!(first.service.availability(), Availability::Available);
    let request = Request::new("marmalade", 10).expect("request");
    let Found::Matches(matches) = first.service.shared.run(&request, &Cancel::new()) else {
        panic!("expected matches");
    };
    let names: Vec<_> = matches
        .iter()
        .map(|found| found.path.file_name().expect("name").to_owned())
        .collect();
    assert_eq!(
        names,
        ["old.txt", "notes.md"],
        "the first index's order, each once"
    );
    assert!(
        matches.iter().all(|found| !found.recognized),
        "the first index's match of a file wins"
    );
    assert!(
        lock(&off.asked).is_empty(),
        "an unavailable index is not asked"
    );
    assert_eq!(lock(&second.asked).len(), 1);

    let char_ranges: Vec<_> = char_ranges(&Snippet {
        text: "café marmalade".into(),
        highlights: vec![6..15],
    })
    .collect();
    assert_eq!(
        char_ranges,
        [5..14],
        "highlights count characters for the bar"
    );

    first.service.set_indexes(Vec::new());
    assert!(matches!(
        first.service.availability(),
        Availability::Unavailable(reason) if reason.contains("Settings › Files")
    ));
}
