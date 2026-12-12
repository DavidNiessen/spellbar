//! Contacts (CONTACT-1): the address book of this system and vCard files on disk, in root
//! search and in "Search Contacts".
//!
//! Contacts are read from the system's store (see [`spellbar_platform::contacts`]) and from the
//! `.vcf` files below the folders of the settings (`[contacts] folders`), or below the folders
//! sync tools usually keep them in. They are read when Spellbar starts, every few minutes, and
//! when "Search Contacts" opens. A contact found in several sources shows once.
//!
//! The system's store is only asked for permission when the user opens "Search Contacts" or
//! grants it in the settings, never in the background.
//!
//! A contact opens in a detail view with its picture (served by the app at
//! `media:contact/<token>`, see [`Contacts::avatar`]), and offers to write an email, call,
//! copy addresses and numbers, and show it in the system's contacts app.

#[cfg(test)]
mod tests;
mod view;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use spellbar_core::protocol::{ActionSpec as Action, Icon, ItemDetail, Metadata};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemId, ItemKind, Outcome, Provider,
    SectionKind, ViewNotifier,
};
use spellbar_platform::contacts::{Access, Contact, ContactStore, Photo, VcardFolders};

pub use view::{ContactView, ContactsView};

/// Provider ID of contacts in root search.
pub const PROVIDER: &str = "contacts";
/// Provider ID of "Search Contacts".
pub const COMMANDS: &str = "contact-commands";
/// Contacts are read again this often.
const RELOAD_EVERY: Duration = Duration::from_mins(10);
/// Folders below the home folder read when the settings name none.
const DEFAULT_FOLDERS: &[&str] = &[".contacts", ".local/share/contacts"];
/// Email addresses and phone numbers that get actions of their own, at most.
const MAX_ADDRESS_ACTIONS: usize = 4;
/// Open lists refreshed when contacts arrive; older ones are forgotten.
const MAX_NOTIFIERS: usize = 8;

/// What contact commands need from the app.
pub trait ContactsHost: Send + Sync {
    /// Opens a `mailto:` or `tel:` link with the system's handler.
    ///
    /// # Errors
    ///
    /// When it cannot, as a message for the user.
    fn open_url(&self, url: &str) -> Result<(), String>;
}

/// The folders read when the settings name none.
pub fn default_folders(home: Option<&Path>) -> Vec<PathBuf> {
    home.map(|home| DEFAULT_FOLDERS.iter().map(|dir| home.join(dir)).collect())
        .unwrap_or_default()
}

/// A contact and where it came from.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The contact.
    pub contact: Contact,
    /// Its store.
    pub store: Arc<dyn ContactStore>,
    /// Names it in IDs and `media:` paths: hexadecimal, stable across runs.
    pub token: String,
}

/// A source of contacts, for the settings window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its name: "Contacts", "vCard Files".
    pub name: String,
    /// Whether Spellbar may read it.
    pub access: Access,
    /// Contacts read from it.
    pub contacts: usize,
    /// Why it could not be read, if it could not.
    pub problem: Option<String>,
}

struct State {
    enabled: bool,
    /// The folders as the settings write them.
    folders: Vec<String>,
    files: Arc<VcardFolders>,
    entries: Arc<Vec<Entry>>,
    items: Arc<[Item]>,
    sources: Vec<Source>,
    read_at: Option<Instant>,
}

/// The contacts of this computer.
pub struct Contacts {
    host: Arc<dyn ContactsHost>,
    system: Option<Arc<dyn ContactStore>>,
    home: Option<PathBuf>,
    state: Mutex<State>,
    /// Held while reading, so reads do not pile up.
    reading: Mutex<()>,
    notifiers: Mutex<Vec<ViewNotifier>>,
}

impl std::fmt::Debug for Contacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contacts").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Contacts {
    /// Contacts from `system`, the address book of this system if any, and the vCard files
    /// below the default folders of `home` until [`set_preferences`](Self::set_preferences)
    /// names others. Nothing is read until [`reload`](Self::reload) or
    /// [`start`](Self::start).
    pub fn new(
        host: Arc<dyn ContactsHost>,
        system: Option<Arc<dyn ContactStore>>,
        home: Option<PathBuf>,
    ) -> Arc<Self> {
        let files = Arc::new(VcardFolders::new(default_folders(home.as_deref())));
        Arc::new(Self {
            host,
            system,
            home,
            state: Mutex::new(State {
                enabled: true,
                folders: Vec::new(),
                files,
                entries: Arc::new(Vec::new()),
                items: Arc::from(Vec::new()),
                sources: Vec::new(),
                read_at: None,
            }),
            reading: Mutex::new(()),
            notifiers: Mutex::new(Vec::new()),
        })
    }

    /// Reads the contacts now and every few minutes on a thread of its own, which ends when
    /// the contacts are dropped.
    pub fn start(self: &Arc<Self>) {
        let weak: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("contacts".into())
            .spawn(move || {
                loop {
                    let Some(contacts) = weak.upgrade() else {
                        return;
                    };
                    if contacts.enabled() {
                        contacts.reload();
                    }
                    drop(contacts);
                    std::thread::sleep(RELOAD_EVERY);
                }
            });
        if let Err(error) = spawned {
            log::warn!("contacts are unavailable: {error}");
        }
    }

    /// Applies the settings: whether contacts are wanted, and the folders of vCard files as
    /// the settings write them (`~` for the home folder; empty for the default ones).
    pub fn set_preferences(self: &Arc<Self>, enabled: bool, folders: Vec<String>) {
        let read = {
            let mut state = lock(&self.state);
            let changed_folders = state.folders != folders;
            if state.enabled == enabled && !changed_folders {
                return;
            }
            if changed_folders {
                state.files = Arc::new(VcardFolders::new(self.expand(&folders)));
                state.folders = folders;
            }
            state.enabled = enabled;
            if !enabled {
                state.entries = Arc::new(Vec::new());
                state.items = Arc::from(Vec::new());
                state.read_at = None;
            }
            enabled && state.read_at.is_some()
        };
        if read {
            self.reload_in_background();
        }
    }

    /// The folders of vCard files read.
    pub fn folders(&self) -> Vec<PathBuf> {
        lock(&self.state).files.folders().to_vec()
    }

    fn expand(&self, folders: &[String]) -> Vec<PathBuf> {
        if folders.is_empty() {
            return default_folders(self.home.as_deref());
        }
        folders
            .iter()
            .map(|folder| crate::general::expand_root(folder, self.home.as_deref()))
            .collect()
    }

    /// Whether the settings want contacts.
    pub fn enabled(&self) -> bool {
        lock(&self.state).enabled
    }

    /// Asks the user for access to the system's address book where the system asks, then
    /// reads the contacts again.
    pub fn request_access(self: &Arc<Self>) -> Option<Access> {
        let access = self.system.as_ref().map(|system| system.request_access());
        self.reload_in_background();
        access
    }

    /// Reads every source. Blocking: call it off the UI thread.
    pub fn reload(&self) {
        let _reading = lock(&self.reading);
        let files: Arc<dyn ContactStore> = lock(&self.state).files.clone();
        let stores: Vec<Arc<dyn ContactStore>> =
            self.system.iter().cloned().chain([files]).collect();
        let mut sources = Vec::new();
        let mut entries = Vec::new();
        for store in stores {
            let access = store.access();
            let mut source = Source {
                name: store.name(),
                access: access.clone(),
                contacts: 0,
                problem: None,
            };
            if access.is_granted() {
                match store.contacts() {
                    Ok(contacts) => {
                        source.contacts = contacts.len();
                        let name = store.name();
                        entries.extend(contacts.into_iter().map(|contact| Entry {
                            token: token(&name, &contact.id),
                            contact,
                            store: Arc::clone(&store),
                        }));
                    }
                    Err(error) => {
                        log::debug!("could not read {}: {error}", source.name);
                        source.problem = Some(error.to_string());
                    }
                }
            }
            sources.push(source);
        }
        let entries = Arc::new(arrange(entries));
        let items: Arc<[Item]> = entries.iter().map(contact_item).collect();
        {
            let mut state = lock(&self.state);
            if state.enabled {
                state.entries = entries;
                state.items = items;
            }
            state.sources = sources;
            state.read_at = Some(Instant::now());
        }
        for notifier in lock(&self.notifiers).iter() {
            notifier.notify();
        }
    }

    fn reload_in_background(self: &Arc<Self>) {
        let contacts = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("contacts-reload".into())
            .spawn(move || contacts.reload());
        if let Err(error) = spawned {
            log::warn!("could not read the contacts again: {error}");
        }
    }

    /// The contacts read last, by name.
    pub fn entries(&self) -> Arc<Vec<Entry>> {
        Arc::clone(&lock(&self.state).entries)
    }

    /// Whether the contacts were read at least once.
    pub fn loaded(&self) -> bool {
        lock(&self.state).read_at.is_some()
    }

    /// The sources, and how reading them went last.
    pub fn sources(&self) -> Vec<Source> {
        lock(&self.state).sources.clone()
    }

    /// The contact with `token`.
    pub fn entry(&self, token: &str) -> Option<Entry> {
        lock(&self.state)
            .entries
            .iter()
            .find(|entry| entry.token == token)
            .cloned()
    }

    /// The picture of the contact with `token` as its type and bytes: its photo, else its
    /// initials on a colored circle as SVG.
    pub fn avatar(&self, token: &str) -> Option<(&'static str, Vec<u8>)> {
        let entry = self.entry(token)?;
        Some(match &entry.contact.photo {
            Some(Photo { mime, data }) => (*mime, data.to_vec()),
            None => (
                "image/svg+xml",
                initials_svg(&entry.contact.name, token).into_bytes(),
            ),
        })
    }

    pub(crate) fn host(&self) -> &dyn ContactsHost {
        self.host.as_ref()
    }

    /// Whether the system's address book still waits for the user's permission.
    pub(crate) fn needs_access(&self) -> bool {
        self.system
            .as_ref()
            .is_some_and(|system| system.access() == Access::NotDetermined)
    }

    pub(crate) fn attach(&self, notifier: ViewNotifier) {
        let mut notifiers = lock(&self.notifiers);
        notifiers.push(notifier);
        let excess = notifiers.len().saturating_sub(MAX_NOTIFIERS);
        notifiers.drain(..excess);
    }
}

/// FNV-1a of the store's name and the contact's ID, as 16 hexadecimal digits.
fn token(store: &str, id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in store.bytes().chain([0]).chain(id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Sorts by name and keeps each person once: the first of the contacts with the same name
/// and first email address (or phone number) wins, so the system's address book comes before
/// files. Contacts without a name are left out.
pub(crate) fn arrange(entries: Vec<Entry>) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut kept: Vec<Entry> = entries
        .into_iter()
        .filter(|entry| !entry.contact.name.trim().is_empty())
        .filter(|entry| {
            let contact = &entry.contact;
            let reach = contact
                .emails
                .first()
                .map(|email| email.value.to_lowercase())
                .or_else(|| contact.phones.first().map(|phone| digits(&phone.value)));
            reach.is_none_or(|reach| seen.insert((contact.name.to_lowercase(), reach)))
        })
        .collect();
    kept.sort_by_cached_key(|entry| entry.contact.name.to_lowercase());
    kept
}

/// The digits of a phone number, with a leading `+`.
fn digits(number: &str) -> String {
    number
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect()
}

/// "Engineer at Acme", "Acme", or the first email address.
fn summary(contact: &Contact) -> String {
    match (contact.job_title.trim(), contact.organization.trim()) {
        ("", "") => contact
            .emails
            .first()
            .or_else(|| contact.phones.first())
            .map(|first| first.value.clone())
            .unwrap_or_default(),
        ("", organization) => organization.to_owned(),
        (job, "") => job.to_owned(),
        (job, organization) => format!("{job} at {organization}"),
    }
}

fn keywords(contact: &Contact) -> Vec<String> {
    let mut keywords = vec![
        contact.nickname.clone(),
        contact.organization.clone(),
        contact.given_name.clone(),
        contact.family_name.clone(),
    ];
    keywords.extend(contact.emails.iter().map(|email| email.value.clone()));
    for phone in &contact.phones {
        keywords.push(phone.value.clone());
        keywords.push(digits(&phone.value));
    }
    keywords.retain(|keyword| !keyword.trim().is_empty());
    keywords
}

fn contact_item(entry: &Entry) -> Item {
    let contact = &entry.contact;
    let mut item = Item::new(
        ItemId::from(format!("{PROVIDER}:{}", entry.token)),
        contact.name.clone(),
    )
    .with_subtitle(summary(contact))
    .with_kind(ItemKind::Contact)
    .with_icon(Icon::Glyph {
        name: "user".into(),
    })
    .with_keywords(keywords(contact))
    .with_action(Action::new(SHOW, "Show Contact").with_shortcut("Enter"));
    for action in actions(entry) {
        item = item.with_action(action);
    }
    item.payload = Some(entry.token.clone().into());
    item
}

const SHOW: &str = "show";
const EMAIL: &str = "email";
const COPY_EMAIL: &str = "copy-email";
const CALL: &str = "call";
const COPY_PHONE: &str = "copy-phone";
const COPY_NAME: &str = "copy-name";
const OPEN: &str = "open";

/// What can be done with a contact; the first action is the likeliest.
pub(crate) fn actions(entry: &Entry) -> Vec<Action> {
    let contact = &entry.contact;
    let emails = &contact.emails[..contact.emails.len().min(MAX_ADDRESS_ACTIONS)];
    let phones = &contact.phones[..contact.phones.len().min(MAX_ADDRESS_ACTIONS)];
    let mut actions = Vec::new();
    for (at, email) in emails.iter().enumerate() {
        let title = if emails.len() == 1 {
            "Send Email".to_owned()
        } else {
            format!("Send Email to {}", email.value)
        };
        actions.push(Action::new(format!("{EMAIL}:{at}"), title));
    }
    for (at, phone) in phones.iter().enumerate() {
        let title = if phones.len() == 1 {
            "Call".to_owned()
        } else {
            format!("Call {}", labeled(&phone.label, &phone.value))
        };
        actions.push(Action::new(format!("{CALL}:{at}"), title));
    }
    for (at, email) in emails.iter().enumerate() {
        let mut action = Action::new(
            format!("{COPY_EMAIL}:{at}"),
            format!("Copy {}", email.value),
        );
        if at == 0 {
            action = action.with_shortcut("mod+shift+c");
        }
        actions.push(action);
    }
    for (at, phone) in phones.iter().enumerate() {
        let mut action = Action::new(
            format!("{COPY_PHONE}:{at}"),
            format!("Copy {}", phone.value),
        );
        if at == 0 {
            action = action.with_shortcut("mod+shift+p");
        }
        actions.push(action);
    }
    actions.push(Action::new(COPY_NAME, "Copy Name").with_shortcut("mod+shift+n"));
    let open = if contact.file.is_some() {
        "Open vCard File"
    } else {
        "Open in Contacts"
    };
    actions.push(Action::new(OPEN, open).with_shortcut("mod+o"));
    actions
}

/// "mobile +49 151 …" or the bare value.
fn labeled(label: &str, value: &str) -> String {
    if label.is_empty() {
        value.to_owned()
    } else {
        format!("{label} {value}")
    }
}

/// Runs a contact action other than [`SHOW`].
pub(crate) fn perform(
    host: &dyn ContactsHost,
    entry: &Entry,
    action_id: &str,
) -> Result<Outcome, ActionError> {
    let contact = &entry.contact;
    let unsupported = || ActionError::Unsupported {
        item: contact.name.clone(),
        action: action_id.into(),
    };
    let (kind, at) = match action_id.split_once(':') {
        Some((kind, at)) => (kind, at.parse::<usize>().map_err(|_| unsupported())?),
        None => (action_id, 0),
    };
    let email = || contact.emails.get(at).ok_or_else(unsupported);
    let phone = || contact.phones.get(at).ok_or_else(unsupported);
    match kind {
        EMAIL => {
            let address = &email()?.value;
            host.open_url(&format!("mailto:{}", address.trim()))
                .map_err(ActionError::Failed)?;
            Ok(ActionOutcome::Close.into())
        }
        CALL => {
            host.open_url(&format!("tel:{}", digits(&phone()?.value)))
                .map_err(ActionError::Failed)?;
            Ok(ActionOutcome::Close.into())
        }
        COPY_EMAIL => Ok(ActionOutcome::CopyText {
            text: email()?.value.clone(),
        }
        .into()),
        COPY_PHONE => Ok(ActionOutcome::CopyText {
            text: phone()?.value.clone(),
        }
        .into()),
        COPY_NAME => Ok(ActionOutcome::CopyText {
            text: contact.name.clone(),
        }
        .into()),
        OPEN => {
            entry
                .store
                .open(contact)
                .map_err(|error| ActionError::Failed(error.to_string()))?;
            Ok(ActionOutcome::Close.into())
        }
        _ => Err(unsupported()),
    }
}

/// The contact's picture, name and role as Markdown.
pub(crate) fn markdown(entry: &Entry) -> String {
    let contact = &entry.contact;
    let mut text = format!(
        "![{}](media:contact/{})\n\n## {}\n",
        escape(&contact.name),
        entry.token,
        escape(&contact.name)
    );
    let role = match (contact.job_title.trim(), contact.organization.trim()) {
        ("", "") => String::new(),
        ("", organization) => organization.to_owned(),
        (job, "") => job.to_owned(),
        (job, organization) => format!("{job} · {organization}"),
    };
    if !role.is_empty() {
        let _ = write!(text, "\n{}\n", escape(&role));
    }
    if !contact.note.trim().is_empty() {
        let _ = write!(text, "\n{}\n", escape(contact.note.trim()));
    }
    text
}

/// Markdown that shows `text` as it is.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '<' | '>' | '|' | '!'
        ) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn label_or(label: &str, fallback: &str) -> String {
    let label = label.trim();
    if label.is_empty() {
        fallback.to_owned()
    } else {
        let mut chars = label.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    }
}

/// The contact's addresses, numbers and dates as label and value pairs.
pub(crate) fn metadata(contact: &Contact) -> Vec<Metadata> {
    let mut metadata = Vec::new();
    for email in &contact.emails {
        metadata.push(Metadata::Link {
            title: label_or(&email.label, "Email"),
            text: email.value.clone(),
            url: format!("mailto:{}", email.value.trim()),
        });
    }
    for phone in &contact.phones {
        metadata.push(Metadata::Link {
            title: label_or(&phone.label, "Phone"),
            text: phone.value.clone(),
            url: format!("tel:{}", digits(&phone.value)),
        });
    }
    if !metadata.is_empty() {
        metadata.push(Metadata::Separator);
    }
    if !contact.nickname.is_empty() {
        metadata.push(Metadata::Label {
            title: "Nickname".into(),
            text: contact.nickname.clone(),
        });
    }
    for address in &contact.addresses {
        metadata.push(Metadata::Label {
            title: label_or(&address.label, "Address"),
            text: address.value.clone(),
        });
    }
    for url in &contact.urls {
        let link = if url.value.contains("://") {
            url.value.clone()
        } else {
            format!("https://{}", url.value)
        };
        metadata.push(Metadata::Link {
            title: label_or(&url.label, "Website"),
            text: url.value.clone(),
            url: link,
        });
    }
    if let Some(birthday) = contact.birthday {
        metadata.push(Metadata::Label {
            title: "Birthday".into(),
            text: birthday_text(birthday),
        });
    }
    if metadata.last() == Some(&Metadata::Separator) {
        metadata.pop();
    }
    metadata
}

fn birthday_text(birthday: spellbar_platform::contacts::Birthday) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = usize::try_from(birthday.month - 1)
        .ok()
        .and_then(|at| MONTHS.get(at))
        .copied()
        .unwrap_or("");
    match birthday.year {
        Some(year) => format!("{month} {}, {year}", birthday.day),
        None => format!("{month} {}", birthday.day),
    }
}

/// The detail pane of a contact in lists.
pub(crate) fn detail(entry: &Entry) -> ItemDetail {
    ItemDetail {
        markdown: Some(markdown(entry)),
        metadata: metadata(&entry.contact),
    }
}

/// Up to two initials of `name`.
fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|word| word.chars().next().is_some_and(char::is_alphanumeric))
        .collect();
    let picked: Vec<&str> = match words.as_slice() {
        [] => Vec::new(),
        [only] => vec![only],
        [first, .., last] => vec![first, last],
    };
    picked
        .iter()
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

/// A colored circle with the initials of `name`; the color follows from `token`.
fn initials_svg(name: &str, token: &str) -> String {
    const COLORS: [&str; 8] = [
        "#5b8def", "#e5734a", "#3fae6a", "#b46fd8", "#d9a227", "#36a3b4", "#e05780", "#7a8699",
    ];
    let pick = token
        .bytes()
        .fold(0usize, |sum, byte| sum.wrapping_add(usize::from(byte)))
        % COLORS.len();
    let text: String = initials(name)
        .chars()
        .map(|c| match c {
            '<' | '>' | '&' | '"' | '\'' => ' ',
            other => other,
        })
        .collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160" viewBox="0 0 160 160"><circle cx="80" cy="80" r="80" fill="{}"/><text x="80" y="80" dy=".35em" text-anchor="middle" font-family="system-ui, sans-serif" font-size="64" font-weight="600" fill="#fff">{text}</text></svg>"##,
        COLORS[pick]
    )
}

/// Contacts in root search.
#[derive(Debug)]
pub struct ContactsProvider {
    contacts: Arc<Contacts>,
}

impl ContactsProvider {
    /// Root search over `contacts`.
    pub fn new(contacts: &Arc<Contacts>) -> Self {
        Self {
            contacts: Arc::clone(contacts),
        }
    }
}

impl Provider for ContactsProvider {
    fn id(&self) -> &str {
        PROVIDER
    }

    fn section(&self) -> SectionKind {
        SectionKind::Contacts
    }

    fn items(&self) -> Arc<[Item]> {
        Arc::clone(&lock(&self.contacts.state).items)
    }

    fn min_score(&self) -> f64 {
        0.3
    }

    fn min_query_chars(&self) -> usize {
        2
    }

    fn perform(
        &self,
        item: &Item,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let entry = item
            .payload
            .as_deref()
            .and_then(|token| self.contacts.entry(token))
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        if action_id == SHOW {
            return Ok(Outcome::Push(Box::new(ContactView::new(
                Arc::clone(&self.contacts),
                entry,
            ))));
        }
        perform(self.contacts.host(), &entry, action_id)
    }
}

/// "Search Contacts".
pub fn commands(contacts: &Arc<Contacts>) -> CommandsProvider {
    let search = {
        let contacts = Arc::clone(contacts);
        Command::new(
            "search",
            "Search Contacts",
            move |_: &str, _: &ActionContext| {
                Ok(Outcome::Push(Box::new(ContactsView::new(Arc::clone(
                    &contacts,
                )))))
            },
        )
        .with_subtitle("People in your address book")
        .with_icon(Icon::Glyph {
            name: "users".into(),
        })
        .with_keywords(&["address book", "people", "email", "phone", "call"])
        .with_action(Action::new("open", "Open Command").with_shortcut("Enter"))
    };
    CommandsProvider::new(COMMANDS, SectionKind::Commands, vec![search])
}
