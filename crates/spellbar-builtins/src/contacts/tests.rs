use std::sync::Mutex;

use spellbar_core::protocol::{Metadata, View};
use spellbar_core::{ActionContext, ActionOutcome, ViewController};
use spellbar_platform::contacts::{Birthday, Labeled};

use super::*;

#[derive(Default)]
struct FakeHost {
    opened: Mutex<Vec<String>>,
}

impl ContactsHost for FakeHost {
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.opened.lock().expect("opened").push(url.to_owned());
        Ok(())
    }
}

#[derive(Debug)]
struct FakeStore {
    name: &'static str,
    access: Access,
    contacts: Vec<Contact>,
}

impl ContactStore for FakeStore {
    fn name(&self) -> String {
        self.name.into()
    }

    fn access(&self) -> Access {
        self.access.clone()
    }

    fn contacts(&self) -> spellbar_platform::Result<Vec<Contact>> {
        Ok(self.contacts.clone())
    }

    fn open(&self, _contact: &Contact) -> spellbar_platform::Result<()> {
        Ok(())
    }
}

fn ada() -> Contact {
    Contact {
        id: "ada".into(),
        name: "Ada Lovelace".into(),
        given_name: "Ada".into(),
        family_name: "Lovelace".into(),
        nickname: "Countess".into(),
        organization: "Analytical Engines".into(),
        job_title: "Programmer".into(),
        emails: vec![
            Labeled::new("work", "ada@engines.example"),
            Labeled::new("home", "ada@home.example"),
        ],
        phones: vec![Labeled::new("mobile", "+44 20 7946 0018")],
        birthday: Some(Birthday {
            year: Some(1815),
            month: 12,
            day: 10,
        }),
        ..Contact::default()
    }
}

fn contact(id: &str, name: &str, email: &str) -> Contact {
    Contact {
        id: id.into(),
        name: name.into(),
        emails: vec![Labeled::new("", email)],
        ..Contact::default()
    }
}

fn service(stores: Vec<Contact>, files: &Path) -> (Arc<Contacts>, Arc<FakeHost>) {
    let host = Arc::new(FakeHost::default());
    let system: Arc<dyn ContactStore> = Arc::new(FakeStore {
        name: "Contacts",
        access: Access::Granted,
        contacts: stores,
    });
    let contacts = Contacts::new(host.clone(), Some(system), None);
    contacts.set_preferences(true, vec![files.display().to_string()]);
    contacts.reload();
    (contacts, host)
}

#[test]
fn contacts_from_the_system_and_files_show_once_by_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join("cards.vcf"),
        "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Ada Lovelace\r\nEMAIL:ADA@engines.example\r\nEND:VCARD\r\n\
         BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Charles Babbage\r\nTEL:+44 20 1234\r\nEND:VCARD\r\n",
    )
    .expect("write");
    let (contacts, _) = service(
        vec![ada(), contact("z", "zoe Example", "zoe@example.com")],
        dir.path(),
    );
    let names: Vec<String> = contacts
        .entries()
        .iter()
        .map(|entry| entry.contact.name.clone())
        .collect();
    assert_eq!(names, ["Ada Lovelace", "Charles Babbage", "zoe Example"]);
    // The system's card wins over the file's.
    assert_eq!(contacts.entries()[0].contact.nickname, "Countess");
    let sources = contacts.sources();
    assert_eq!(sources.len(), 2);
    assert_eq!(
        (sources[0].name.as_str(), sources[0].contacts),
        ("Contacts", 2)
    );
    assert_eq!(
        (sources[1].name.as_str(), sources[1].contacts),
        ("vCard Files", 2)
    );
}

#[test]
fn root_items_match_nickname_company_email_and_phone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (contacts, _) = service(vec![ada()], dir.path());
    let provider = ContactsProvider::new(&contacts);
    let items = provider.items();
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.title, "Ada Lovelace");
    assert_eq!(
        item.subtitle.as_deref(),
        Some("Programmer at Analytical Engines")
    );
    assert_eq!(item.kind, ItemKind::Contact);
    for keyword in [
        "Countess",
        "Analytical Engines",
        "ada@engines.example",
        "+44 20 7946 0018",
        "+442079460018",
    ] {
        assert!(item.keywords.iter().any(|k| k == keyword), "{keyword}");
    }
    assert_eq!(provider.section(), SectionKind::Contacts);
}

#[test]
fn actions_write_call_copy_and_show() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (contacts, host) = service(vec![ada()], dir.path());
    let provider = ContactsProvider::new(&contacts);
    let item = provider.items()[0].clone();
    let ids: Vec<&str> = item.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "show",
            "email:0",
            "email:1",
            "call:0",
            "copy-email:0",
            "copy-email:1",
            "copy-phone:0",
            "copy-name",
            "open"
        ]
    );
    assert_eq!(item.actions[1].title, "Send Email to ada@engines.example");
    assert_eq!(item.actions[3].title, "Call");
    let context = ActionContext::default();
    provider.perform(&item, "email:1", &context).expect("email");
    provider.perform(&item, "call:0", &context).expect("call");
    assert_eq!(
        *host.opened.lock().expect("opened"),
        ["mailto:ada@home.example", "tel:+442079460018"]
    );
    let copied = provider
        .perform(&item, "copy-phone:0", &context)
        .expect("copy")
        .into_action();
    assert_eq!(
        copied,
        Some(ActionOutcome::CopyText {
            text: "+44 20 7946 0018".into()
        })
    );
    assert!(provider.perform(&item, "email:7", &context).is_err());
    let Ok(Outcome::Push(mut view)) = provider.perform(&item, "show", &context) else {
        panic!("show pushes the contact");
    };
    let View::Detail(detail) = view.render("") else {
        panic!("a detail view");
    };
    let token = &contacts.entries()[0].token;
    assert!(
        detail
            .markdown
            .starts_with(&format!("![Ada Lovelace](media:contact/{token})"))
    );
    assert!(detail.markdown.contains("Programmer · Analytical Engines"));
    assert!(detail.metadata.contains(&Metadata::Link {
        title: "Mobile".into(),
        text: "+44 20 7946 0018".into(),
        url: "tel:+442079460018".into(),
    }));
    assert!(detail.metadata.contains(&Metadata::Label {
        title: "Birthday".into(),
        text: "December 10, 1815".into(),
    }));
}

#[test]
fn avatars_are_photos_or_initials() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut with_photo = contact("p", "Pia Photo", "pia@example.com");
    with_photo.photo = Photo::sniff(b"\x89PNG\r\n\x1a\nrest".to_vec());
    let (contacts, _) = service(vec![ada(), with_photo], dir.path());
    let entries = contacts.entries();
    let (mime, svg) = contacts.avatar(&entries[0].token).expect("ada");
    assert_eq!(mime, "image/svg+xml");
    assert!(String::from_utf8(svg).expect("svg").contains(">AL</text>"));
    let (mime, png) = contacts.avatar(&entries[1].token).expect("pia");
    assert_eq!(mime, "image/png");
    assert!(png.starts_with(b"\x89PNG"));
    assert!(contacts.avatar("0000").is_none());
}

#[test]
fn initials_take_the_first_and_last_word() {
    assert_eq!(initials("Ada King Lovelace"), "AL");
    assert_eq!(initials("cher"), "C");
    assert_eq!(initials("(Acme) Support"), "S");
    assert_eq!(initials(""), "");
}

#[test]
fn tokens_are_stable_and_differ_by_store() {
    assert_eq!(token("Contacts", "1"), token("Contacts", "1"));
    assert_ne!(token("Contacts", "1"), token("vCard Files", "1"));
    assert_eq!(token("a", "b").len(), 16);
}

#[test]
fn turning_contacts_off_empties_root_search() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (contacts, _) = service(vec![ada()], dir.path());
    contacts.set_preferences(false, vec![dir.path().display().to_string()]);
    assert!(ContactsProvider::new(&contacts).items().is_empty());
    contacts.reload();
    assert!(contacts.entries().is_empty());
}

#[test]
fn the_search_view_lists_contacts_with_details() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (contacts, _) = service(vec![ada()], dir.path());
    let mut view = ContactsView::new(Arc::clone(&contacts));
    let View::List(list) = view.render("") else {
        panic!("a list");
    };
    assert!(list.show_detail);
    let row = &list.sections[0].items[0];
    assert_eq!(row.title, "Ada Lovelace");
    assert!(row.detail.is_some());
    assert_eq!(row.actions[0].id, "email:0");
    let outcome = view
        .perform("0", "copy-email:0", &ActionContext::default())
        .expect("copy")
        .into_action();
    assert_eq!(
        outcome,
        Some(ActionOutcome::CopyText {
            text: "ada@engines.example".into()
        })
    );
}

#[test]
fn every_glyph_exists() {
    let glyphs = crate::testing::known_glyphs();
    for name in ["user", "users", "lock"] {
        assert!(glyphs.contains(name), "{name}");
    }
}

#[test]
fn files_default_to_the_usual_sync_folders() {
    let folders = default_folders(Some(Path::new("/home/ada")));
    assert_eq!(
        folders,
        [
            PathBuf::from("/home/ada/.contacts"),
            PathBuf::from("/home/ada/.local/share/contacts")
        ]
    );
    assert!(default_folders(None).is_empty());
}
