use std::io::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use spellbar_core::protocol::View;
use spellbar_core::{ActionContext, ActionOutcome, Outcome, Provider, ViewController};

use std::fmt::Write as _;

use super::*;

/// A tiny dictionary in the WordNet database format: `mouse` (noun), `run` (verb and
/// noun), `quick` (adjective), `quickly` (adverb).
fn files() -> Vec<(&'static str, String)> {
    let header = "  1 This is a test database.  \n  2 It is not WordNet.  \n";
    // Data files: the header, then one synset per line at a known offset.
    let data = |lines: &[&str]| -> (String, Vec<u64>) {
        let mut text = header.to_owned();
        let mut offsets = Vec::new();
        for line in lines {
            offsets.push(text.len() as u64);
            let at = text.len();
            let _ = writeln!(text, "{at:08} {line}  ");
        }
        (text, offsets)
    };
    let (noun, noun_at) = data(&[
        "05 n 02 mouse 0 computer_mouse 0 000 | a hand-operated pointing device; \"move the mouse\"",
        "05 n 01 mouse 0 000 | a small rodent; \"the mouse ran away\"",
        "04 n 01 run 0 000 | a score in baseball",
    ]);
    let (verb, verb_at) = data(&["38 v 02 run 0 go 0 000 | move fast on foot; \"don't run\""]);
    let (adjective, adjective_at) = data(&["00 a 02 quick 0 speedy(a) 0 000 | moving fast"]);
    let (adverb, adverb_at) = data(&["02 r 01 quickly 0 000 | with speed"]);
    let index = |lines: Vec<String>| format!("{header}{}\n", lines.join("\n"));
    vec![
        (
            "index.noun",
            index(vec![
                format!("mouse n 2 1 @ 2 0 {:08} {:08}", noun_at[0], noun_at[1]),
                format!("run n 1 0 1 0 {:08}", noun_at[2]),
            ]),
        ),
        ("data.noun", noun),
        (
            "index.verb",
            index(vec![format!("run v 1 0 1 0 {:08}", verb_at[0])]),
        ),
        ("data.verb", verb),
        (
            "index.adj",
            index(vec![format!("quick a 1 0 1 0 {:08}", adjective_at[0])]),
        ),
        ("data.adj", adjective),
        (
            "index.adv",
            index(vec![format!("quickly r 1 0 1 0 {:08}", adverb_at[0])]),
        ),
        ("data.adv", adverb),
        ("noun.exc", "mice mouse\n".into()),
        ("verb.exc", "ran run\n".into()),
        ("adj.exc", String::new()),
        ("adv.exc", String::new()),
    ]
}

/// The files as the release packs them: a zip with a folder.
fn archive() -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip.add_directory("oewn2024/", options).expect("folder");
    for (name, text) in files() {
        zip.start_file(format!("oewn2024/{name}"), options)
            .expect("file");
        zip.write_all(text.as_bytes()).expect("write");
    }
    zip.start_file("oewn2024/lexnames", options).expect("file");
    zip.finish().expect("finish").into_inner()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[derive(Default)]
struct FakeHost {
    system: Option<String>,
    archive: Vec<u8>,
    downloads: Mutex<u32>,
}

impl DictionaryHost for FakeHost {
    fn system_definition(&self, word: &str) -> Option<String> {
        (word == "spellbar").then(|| self.system.clone()).flatten()
    }

    fn download(&self, _url: &str, progress: &dyn Fn(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        *self.downloads.lock().expect("downloads") += 1;
        let total = self.archive.len() as u64;
        progress(total / 2, Some(total));
        progress(total, Some(total));
        Ok(self.archive.clone())
    }
}

fn installed(dir: &Path) -> Arc<Dictionary> {
    let archive = archive();
    let checksum = sha256(&archive);
    let host = Arc::new(FakeHost {
        system: Some("spellbar | ˈglintō | noun a launcher.".into()),
        archive,
        downloads: Mutex::new(0),
    });
    let dictionary =
        Dictionary::with_source(host, dir.to_path_buf(), "https://example/x.zip", &checksum);
    dictionary.download();
    assert!(dictionary.is_installed());
    dictionary
}

#[test]
fn recognises_definition_queries() {
    assert_eq!(word_of_query("define serendipity"), Some("serendipity"));
    assert_eq!(word_of_query("Define  ice cream "), Some("ice cream"));
    assert_eq!(word_of_query("meaning of déjà-vu"), Some("déjà-vu"));
    assert_eq!(word_of_query("ephemeral definition"), Some("ephemeral"));
    assert_eq!(word_of_query("define"), None);
    assert_eq!(word_of_query("define 2+2"), None);
    assert_eq!(word_of_query("define a very long phrase here"), None);
    assert_eq!(word_of_query("serendipity"), None);
}

#[test]
fn downloads_checks_and_installs_the_dictionary() {
    let dir = tempfile::tempdir().expect("dir");
    let archive = archive();
    let host = Arc::new(FakeHost {
        archive: archive.clone(),
        ..FakeHost::default()
    });
    let wrong = Dictionary::with_source(host.clone(), dir.path().to_path_buf(), "u", "00");
    assert_eq!(
        wrong.lookup("mouse"),
        Lookup::NoDictionary {
            word: "mouse".into()
        }
    );
    wrong.download();
    assert_eq!(
        wrong.download_state(),
        Download::Failed("The downloaded dictionary is not the expected file.".into())
    );
    assert!(!wrong.is_installed());
    assert!(!pack::location(dir.path()).exists());

    let dictionary =
        Dictionary::with_source(host, dir.path().to_path_buf(), "u", &sha256(&archive));
    dictionary.download();
    assert_eq!(dictionary.download_state(), Download::Idle);
    assert!(dictionary.is_installed());
    // Opened again later, from the data folder alone.
    let again = Dictionary::new(Arc::new(FakeHost::default()), dir.path().to_path_buf());
    assert!(again.is_installed());
}

#[test]
fn defines_words_and_their_inflections() {
    let dir = tempfile::tempdir().expect("dir");
    let dictionary = installed(dir.path());
    let Lookup::WordNet(mouse) = dictionary.lookup("Mice") else {
        panic!("expected a definition");
    };
    assert_eq!(mouse.word, "mouse");
    assert_eq!(mouse.meanings.len(), 2);
    assert_eq!(
        mouse.meanings[0].definition,
        "a hand-operated pointing device"
    );
    assert_eq!(mouse.meanings[0].examples, vec!["move the mouse"]);
    assert_eq!(mouse.meanings[0].synonyms, vec!["computer mouse"]);

    let Lookup::WordNet(run) = dictionary.lookup("runs") else {
        panic!("expected a definition");
    };
    let parts: Vec<PartOfSpeech> = run.meanings.iter().map(|m| m.pos).collect();
    assert_eq!(parts, vec![PartOfSpeech::Noun, PartOfSpeech::Verb]);
    let Lookup::WordNet(ran) = dictionary.lookup("ran") else {
        panic!("expected a definition");
    };
    assert_eq!(ran.word, "run");
    let Lookup::WordNet(quick) = dictionary.lookup("quickest") else {
        panic!("expected a definition");
    };
    assert_eq!(quick.meanings[0].synonyms, vec!["speedy"]);
}

#[test]
fn suggests_spellings_for_unknown_words() {
    let dir = tempfile::tempdir().expect("dir");
    let dictionary = installed(dir.path());
    assert_eq!(
        dictionary.lookup("mouce"),
        Lookup::NotFound {
            word: "mouce".into(),
            suggestions: vec!["mouse".into()],
        }
    );
    assert_eq!(
        dictionary.lookup("quikly"),
        Lookup::NotFound {
            word: "quikly".into(),
            suggestions: vec!["quickly".into()],
        }
    );
}

#[test]
fn the_system_dictionary_comes_first() {
    let dir = tempfile::tempdir().expect("dir");
    let dictionary = installed(dir.path());
    assert_eq!(
        dictionary.lookup("spellbar"),
        Lookup::System {
            word: "spellbar".into(),
            text: "spellbar | ˈglintō | noun a launcher.".into()
        }
    );
}

#[test]
fn answers_definition_queries_in_root_search() {
    let dir = tempfile::tempdir().expect("dir");
    let dictionary = installed(dir.path());
    let provider = DictionaryProvider::new(&dictionary);
    let answer = provider.answer("define mice").expect("answer");
    assert_eq!(answer.title, "a hand-operated pointing device");
    assert_eq!(answer.subtitle.as_deref(), Some("mouse · noun"));
    let system = provider.answer("spellbar meaning").expect("answer");
    assert_eq!(system.title, "noun a launcher.");
    assert!(provider.answer("define xyzzyq").is_none());
    assert!(provider.answer("mice").is_none());

    let copied = provider
        .perform(&answer, "copy", &ActionContext::default())
        .expect("copy")
        .into_action();
    assert_eq!(
        copied,
        Some(ActionOutcome::CopyText {
            text: "mouse\n1. (noun) a hand-operated pointing device\n2. (noun) a small rodent"
                .into()
        })
    );
    let Outcome::Push(mut view) = provider
        .perform(&answer, "show", &ActionContext::default())
        .expect("show")
    else {
        panic!("expected the definition");
    };
    let View::Detail(detail) = view.render("") else {
        panic!("expected a detail view");
    };
    assert!(
        detail
            .markdown
            .starts_with("# mouse\n\n## noun\n\n1. a hand-operated")
    );
    // Examples break onto lines of their own.
    assert!(detail.markdown.contains("device\\\n   *“move the mouse”*"));
}

#[test]
fn offers_the_download_without_a_dictionary() {
    let dir = tempfile::tempdir().expect("dir");
    let archive = archive();
    let checksum = sha256(&archive);
    let host = Arc::new(FakeHost {
        archive,
        ..FakeHost::default()
    });
    let dictionary =
        Dictionary::with_source(host.clone(), dir.path().to_path_buf(), "u", &checksum);
    // Root search leads there too.
    let provider = DictionaryProvider::new(&dictionary);
    let answer = provider.answer("define mouse").expect("answer");
    assert_eq!(answer.title, "Download Dictionary");
    assert_eq!(answer.subtitle.as_deref(), Some("mouse"));
    assert_eq!(answer.actions.len(), 1);
    let mut view = DefinitionView::new(Arc::clone(&dictionary), "mouse");
    let View::Detail(offer) = view.render("") else {
        panic!("expected the offer");
    };
    assert_eq!(offer.actions[0].id, "download");
    assert!(offer.markdown.contains("CC BY 4.0"));
    view.perform("", "download", &ActionContext::default())
        .expect("download");
    // The download runs on its own thread; wait for it.
    for _ in 0..200 {
        if dictionary.is_installed() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(dictionary.is_installed());
    assert!(
        matches!(view.render(""), View::Detail(detail) if detail.markdown.contains("small rodent"))
    );
    assert_eq!(*host.downloads.lock().expect("downloads"), 1);
    let answer = provider.answer("define mouse").expect("answer");
    assert_eq!(answer.title, "a hand-operated pointing device");
}

#[test]
fn unknown_words_offer_suggestions_to_open() {
    let dir = tempfile::tempdir().expect("dir");
    let dictionary = installed(dir.path());
    let mut view = DefinitionView::new(dictionary, "mouce");
    let View::List(list) = view.render("") else {
        panic!("expected suggestions");
    };
    assert_eq!(list.sections[0].items[0].title, "mouse");
    let outcome = view
        .perform("mouse", "define", &ActionContext::default())
        .expect("define");
    assert!(matches!(outcome, Outcome::Push(_)));
}

#[test]
fn glyphs_are_known() {
    assert!(crate::testing::known_glyphs().contains("book"));
}

#[test]
fn answers_leave_out_the_subject_a_definition_opens_with() {
    assert_eq!(
        without_domain("(American football) a play in which a player runs"),
        "a play in which a player runs"
    );
    assert_eq!(without_domain("(of a person) quick"), "quick");
    assert_eq!(without_domain("a small rodent"), "a small rodent");
    assert_eq!(without_domain("(unclosed"), "(unclosed");
}
