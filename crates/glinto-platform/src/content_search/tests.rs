use std::path::{Path, PathBuf};

use super::*;

fn content(words: &[&str], phrases: &[&str]) -> ContentQuery {
    ContentQuery {
        words: words.iter().map(|w| (*w).to_owned()).collect(),
        phrases: phrases.iter().map(|p| (*p).to_owned()).collect(),
        limit: 50,
        ..ContentQuery::default()
    }
}

#[test]
fn terms_drop_query_syntax() {
    let q = content(&["bud\"get*", "***", "a\\b"], &["  annual   report "]);
    let terms: Vec<Term> = q.terms().collect();
    assert_eq!(
        terms,
        vec![
            Term {
                text: "bud get".into(),
                phrase: false
            },
            Term {
                text: "a b".into(),
                phrase: false
            },
            Term {
                text: "annual report".into(),
                phrase: true
            },
        ]
    );
    assert!(content(&["*", "\"\""], &[]).is_empty());
    assert!(!ContentQuery::words("hello world", 5).is_empty());
}

#[test]
fn limits_and_extensions_are_cleaned() {
    let mut q = content(&["x"], &[]);
    q.limit = 0;
    assert_eq!(q.clamped_limit(), 1);
    q.limit = 100_000;
    assert_eq!(q.clamped_limit(), MAX_LIMIT);
    q.extensions = vec![
        ".PDF".into(),
        "md".into(),
        "pdf".into(),
        "'; x".into(),
        String::new(),
    ];
    assert_eq!(q.clean_extensions(), vec!["md", "pdf", "x"]);
}

#[test]
fn snippets_lose_markers_and_keep_ranges() {
    let snippet = Snippet::from_marked("  …the [marmalade]\n launch [plan]…  ", "[", "]");
    assert_eq!(snippet.text, "…the marmalade launch plan…");
    let words: Vec<&str> = snippet
        .highlights
        .iter()
        .map(|range| &snippet.text[range.clone()])
        .collect();
    assert_eq!(words, vec!["marmalade", "plan"]);
    // An unclosed marker highlights nothing; empty matches are dropped.
    let snippet = Snippet::from_marked("a [] b [c", "[", "]");
    assert_eq!(snippet.text, "a b c");
    assert!(snippet.highlights.is_empty());
    let plain = Snippet::from_marked("no marks", "\u{E000}", "\u{E001}");
    assert_eq!(plain.text, "no marks");
}

#[test]
fn cancel_is_shared_by_clones() {
    let cancel = Cancel::new();
    let clone = cancel.clone();
    assert!(!clone.is_cancelled());
    cancel.cancel();
    assert!(clone.is_cancelled());
}

mod macos {
    use super::super::macos_query::query_string;
    use super::*;

    #[test]
    fn words_match_text_or_name() {
        let mut q = content(&["budget", "Q3"], &["annual report"]);
        q.extensions = vec!["pdf".into(), "key".into()];
        assert_eq!(
            query_string(&q).expect("valid"),
            "(kMDItemTextContent == \"budget*\"cdw || kMDItemDisplayName == \"*budget*\"cd) && \
             (kMDItemTextContent == \"Q3*\"cdw || kMDItemDisplayName == \"*Q3*\"cd) && \
             kMDItemTextContent == \"annual report\"cdw && \
             (kMDItemFSName == \"*.key\"c || kMDItemFSName == \"*.pdf\"c) && \
             kMDItemContentType != \"public.folder\""
        );
    }

    #[test]
    fn quotes_cannot_end_a_value() {
        let q = content(&["a\"||kMDItemFSName==\"*"], &[]);
        let text = query_string(&q).expect("valid");
        assert!(text.starts_with("(kMDItemTextContent == \"a ||kMDItemFSName==*\"cdw"));
        assert_eq!(text.matches('"').count() % 2, 0);
        assert_eq!(query_string(&content(&["\""], &[])), None);
    }
}

mod windows {
    use super::super::windows_sql::sql;
    use super::*;

    #[test]
    fn contains_scopes_and_extensions() {
        let mut q = content(&["budget", "o'neil"], &["annual report"]);
        q.extensions = vec!["docx".into()];
        q.limit = 20;
        let folders = [
            PathBuf::from(r"C:\Users\Ada"),
            PathBuf::from(r"D:\Shared Docs"),
        ];
        assert_eq!(
            sql(&q, &folders).expect("valid"),
            "SELECT TOP 20 System.ItemPathDisplay, System.DateModified FROM SystemIndex WHERE \
             CONTAINS(*, '\"budget*\" AND \"o''neil*\" AND \"annual report\"') AND \
             (SCOPE='file:C:/Users/Ada' OR SCOPE='file:D:/Shared Docs') AND \
             (System.FileExtension = '.docx') AND System.ItemType <> 'Directory' \
             ORDER BY System.Search.Rank DESC"
        );
    }

    #[test]
    fn nothing_to_find_builds_nothing() {
        assert_eq!(sql(&content(&[], &[]), &[]), None);
        let only = sql(&content(&["x"], &[]), &[]).expect("valid");
        assert!(!only.contains("SCOPE"));
    }

    #[test]
    fn scope_quotes_are_doubled() {
        let q = content(&["x"], &[]);
        let text = sql(&q, &[PathBuf::from(r"C:\Users\O'Brien")]).expect("valid");
        assert!(text.contains("SCOPE='file:C:/Users/O''Brien'"));
    }
}

mod linux {
    use super::super::sparql::*;
    use super::*;

    #[test]
    fn match_text_puts_the_typed_word_last() {
        let q = content(&["budget", "mar"], &["annual report"]);
        assert_eq!(
            fts_text(&q).as_deref(),
            Some("\"annual report\" budget mar")
        );
        assert_eq!(fts_text(&content(&["*"], &[])), None);
    }

    #[test]
    fn user_text_goes_in_arguments() {
        let mut q = content(&["} DROP"], &[]);
        q.extensions = vec!["md".into(), "pdf".into()];
        q.limit = 7;
        let built = query(
            &q,
            &[PathBuf::from("/home/ada"), PathBuf::from("/srv/my docs/")],
        );
        let built = built.expect("valid");
        assert!(!built.text.contains("DROP"));
        assert!(built.text.contains("fts:match ~match"));
        assert!(
            built
                .text
                .contains("STRSTARTS(?url, ~folder0) || STRSTARTS(?url, ~folder1)")
        );
        assert!(
            built
                .text
                .contains("STRENDS(LCASE(?url), ~ext0) || STRENDS(LCASE(?url), ~ext1)")
        );
        assert!(built.text.contains("\\uE000"));
        assert!(built.text.ends_with("LIMIT 7"));
        assert_eq!(
            built.arguments,
            vec![
                ("match".to_owned(), "DROP".to_owned()),
                ("folder0".to_owned(), "file:///home/ada/".to_owned()),
                ("folder1".to_owned(), "file:///srv/my%20docs/".to_owned()),
                ("ext0".to_owned(), ".md".to_owned()),
                ("ext1".to_owned(), ".pdf".to_owned()),
            ]
        );
    }

    #[test]
    fn urls_round_trip() {
        let path = Path::new("/home/ada/Notes & Ideas/über 100%.md");
        let url = file_url(path);
        assert_eq!(
            url,
            "file:///home/ada/Notes%20&%20Ideas/%C3%BCber%20100%25.md"
        );
        assert_eq!(path_from_url(&url).as_deref(), Some(path));
        assert_eq!(
            path_from_url("file://localhost/tmp/a").as_deref(),
            Some(Path::new("/tmp/a"))
        );
        assert_eq!(path_from_url("https://example.com/a"), None);
        assert_eq!(path_from_url("file://server/share"), None);
        // A broken escape stays as written.
        assert_eq!(
            path_from_url("file:///a%2").as_deref(),
            Some(Path::new("/a%2"))
        );
    }

    /// A cursor as the endpoint writes it.
    fn cursor(rows: &[&[Option<&str>]]) -> Vec<u8> {
        let mut out = Vec::new();
        for row in rows {
            let count = i32::try_from(row.len()).expect("valid");
            out.extend_from_slice(&count.to_ne_bytes());
            for value in *row {
                let kind: i32 = if value.is_some() { 3 } else { 0 };
                out.extend_from_slice(&kind.to_ne_bytes());
            }
            let mut offset = -1_i32;
            for value in *row {
                offset += i32::try_from(value.unwrap_or("").len()).expect("valid") + 1;
                out.extend_from_slice(&offset.to_ne_bytes());
            }
            for value in *row {
                out.extend_from_slice(value.unwrap_or("").as_bytes());
                out.push(0);
            }
        }
        out
    }

    #[test]
    fn parses_cursor_rows() {
        let bytes = cursor(&[
            &[
                Some("file:///home/ada/a.txt"),
                Some("2026-12-01T10:00:00Z"),
                Some("the \u{E000}marmalade\u{E001} plan"),
            ],
            &[Some("file:///home/ada/b.md"), None, Some("")],
        ]);
        let rows = parse_cursor(&bytes).expect("valid");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0].as_deref(), Some("file:///home/ada/a.txt"));
        assert_eq!(rows[1][1], None);
        assert_eq!(rows[1][2].as_deref(), Some(""));
        assert_eq!(parse_cursor(&[]).expect("valid").len(), 0);
    }

    #[test]
    fn rejects_broken_cursors() {
        let mut bytes = cursor(&[&[Some("file:///a")]]);
        bytes.truncate(bytes.len() - 3);
        assert!(parse_cursor(&bytes).is_err());
        assert!(parse_cursor(&[1, 0]).is_err());
        assert!(parse_cursor(&(-1_i32).to_ne_bytes()).is_err());
    }

    #[test]
    fn snippets_use_the_query_markers() {
        let found = snippet("…the \u{E000}marmalade\u{E001} plan").expect("valid");
        assert_eq!(found.text, "…the marmalade plan");
        assert_eq!(&found.text[found.highlights[0].clone()], "marmalade");
        assert_eq!(snippet("  "), None);
    }
}
