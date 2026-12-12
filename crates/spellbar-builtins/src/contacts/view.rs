//! "Search Contacts" and the view of one contact.

use std::sync::Arc;

use spellbar_core::protocol::{
    DetailView, EmptyView, Icon, ListItem, ListSection, ListView, SearchBar, View,
};
use spellbar_core::{ActionContext, ActionError, Outcome, ViewController, ViewNotifier};

use super::{Contacts, Entry, actions, detail, keywords, markdown, metadata, perform, summary};

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

/// "Search Contacts": every contact by name, with its details beside the list.
#[derive(Debug)]
pub struct ContactsView {
    contacts: Arc<Contacts>,
    /// The contacts as rendered last, by row ID.
    shown: Arc<Vec<Entry>>,
}

impl ContactsView {
    /// The contacts read last; they are read again when the view opens.
    pub fn new(contacts: Arc<Contacts>) -> Self {
        let shown = contacts.entries();
        Self { contacts, shown }
    }
}

impl ViewController for ContactsView {
    fn title(&self) -> String {
        "Contacts".into()
    }

    fn render(&mut self, _query: &str) -> View {
        self.shown = self.contacts.entries();
        let items: Vec<ListItem> = self
            .shown
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                let mut item = ListItem::new(at.to_string(), entry.contact.name.clone())
                    .with_subtitle(summary(&entry.contact))
                    .with_icon(glyph("user"))
                    .with_keywords(keywords(&entry.contact))
                    .with_detail(detail(entry));
                for action in actions(entry) {
                    item = item.with_action(action);
                }
                item
            })
            .collect();
        let empty = if self.contacts.needs_access() {
            EmptyView {
                title: "Allow Access to Contacts".into(),
                description: Some(
                    "Spellbar asked for your permission to read the address book. Allow it, or add folders of vCard files in Settings › Contacts & Calendar."
                        .into(),
                ),
                icon: glyph("lock"),
            }
        } else if self.shown.is_empty() {
            EmptyView {
                title: "No Contacts".into(),
                description: Some(
                    "Spellbar reads the system's address book and vCard files. Add folders of vCard files in Settings › Contacts & Calendar."
                        .into(),
                ),
                icon: glyph("users"),
            }
        } else {
            EmptyView {
                title: "No Matching Contacts".into(),
                description: Some("Search by name, company, email address or phone number.".into()),
                icon: glyph("users"),
            }
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Search contacts…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: if items.is_empty() {
                Vec::new()
            } else {
                vec![ListSection { title: None, items }]
            },
            empty: Some(empty),
            show_detail: true,
            loading: self.shown.is_empty() && !self.contacts.loaded(),
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let entry = item_id
            .parse::<usize>()
            .ok()
            .and_then(|at| self.shown.get(at))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        perform(self.contacts.host(), entry, action_id)
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.contacts.attach(notifier);
        // Asks for access the first time, where the system asks, and reads again.
        self.contacts.request_access();
    }
}

/// One contact, opened from root search.
#[derive(Debug)]
pub struct ContactView {
    contacts: Arc<Contacts>,
    entry: Entry,
}

impl ContactView {
    /// The view of `entry`.
    pub fn new(contacts: Arc<Contacts>, entry: Entry) -> Self {
        Self { contacts, entry }
    }
}

impl ViewController for ContactView {
    fn title(&self) -> String {
        self.entry.contact.name.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        DetailView {
            markdown: markdown(&self.entry),
            metadata: metadata(&self.entry.contact),
            actions: actions(&self.entry),
            loading: false,
        }
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        perform(self.contacts.host(), &self.entry, action_id)
    }
}
