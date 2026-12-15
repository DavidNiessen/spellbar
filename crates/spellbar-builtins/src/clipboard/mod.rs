//! Clipboard history (CLIP-1, CLIP-2): everything the user copies, kept encrypted on disk,
//! searchable, filterable by type, pinnable, and pasted back with one key.
//!
//! [`ClipboardService`] connects the pieces: the platform's clipboard [watcher](Watcher)
//! reports copies, the service turns them into clips in the store's encrypted
//! [`ClipboardHistory`], and keeps a decrypted copy of each clip's text in memory to search,
//! since the store cannot search encrypted content. The "Clipboard History" command opens a
//! [`ClipboardView`] over the service.
//!
//! Copied images are read in the background (CLIP-3, [`image_text`]): the text in them,
//! through the system's text recognition, and their QR codes are stored with the clip,
//! encrypted, so image clips are found by their words, copied as text and their codes opened.
//!
//! Privacy: copies that password managers mark as concealed or transient are never read
//! (the watcher checks the marks first), and copies made while an
//! [excluded application](ClipboardService::set_excluded_apps) is in front are not read
//! either. The default exclusions are common password managers.

mod content;
pub mod image_text;
mod sequence;
mod view;

use std::collections::HashMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, Weak};

use spellbar_core::protocol::{ActionSpec as Action, Icon};
use spellbar_core::providers::{Command, CommandsProvider};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, SectionKind, ToastStyle,
    ViewNotifier,
};
use spellbar_platform::clipboard::{Change, Contents, SourceApp, Watcher};
use spellbar_store::{ClipKind, ClipMeta, ClipboardHistory, NewClip};

pub use content::parse_color;
pub use image_text::{SystemTextRecognizer, TextRecognizer};
pub use sequence::{SETTLE as SEQUENCE_SETTLE, SequenceStatus};
pub use view::ClipboardView;

/// Characters of a clip's text kept in memory for searching and previews. Longer copies are
/// still kept whole and pasted whole; only search and the preview look at this much.
const SEARCH_CHARS: usize = 16 * 1024;
/// Size format: the image's dimensions as `"<width>x<height>"`, so listing images does not
/// need to decrypt them.
const IMAGE_SIZE: &str = "image/size";
/// Images read when recognition is turned on, of those copied before: the most recent.
const BACKLOG_IMAGES: usize = 50;

/// Applications whose copies are not read by default: password managers, which do not all
/// mark their copies as concealed. Matched against the source application's identifier or
/// name, ignoring case.
pub const DEFAULT_EXCLUDED_APPS: &[&str] = &[
    // macOS bundle identifiers.
    "com.1password.1password",
    "com.agilebits.onepassword7",
    "com.bitwarden.desktop",
    "org.keepassxc.keepassxc",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    // Windows executables and X11 window classes.
    "1Password",
    "Bitwarden",
    "KeePassXC",
    "KeePass",
    "Enpass",
    "seahorse",
];

/// Puts clips back on the clipboard and into applications. The app implements it with its
/// clipboard and paste shortcut.
pub trait ClipboardOutput: Send + Sync {
    /// Puts `contents` on the clipboard.
    fn copy(&self, contents: &Contents) -> Result<(), String>;
    /// Hides the bar, puts `contents` on the clipboard and pastes them into the frontmost
    /// application.
    fn paste(&self, contents: &Contents) -> Result<(), String>;
    /// Shows a short message in the HUD, such as the end of a paste sequence.
    fn notify(&self, message: &str);
    /// Shows a short message in the HUD, styled as a failure.
    fn notify_failure(&self, message: &str);
    /// Whether one of the app's own windows has the keyboard focus. Pastes there do not move
    /// a paste sequence on.
    fn has_focus(&self) -> bool;
}

/// A clip as the view shows it: metadata plus what was decrypted for searching.
#[derive(Debug, Clone)]
pub(crate) struct Clip {
    pub meta: ClipMeta,
    /// The text (or file paths), at most [`SEARCH_CHARS`] characters.
    pub text: Option<Arc<str>>,
    /// Whether `text` was cut short.
    pub text_truncated: bool,
    pub title: String,
    /// Lower-cased title, text and source application name, to search.
    pub haystack: Arc<str>,
    pub files: Vec<PathBuf>,
    pub image_size: Option<(u32, u32)>,
    /// `#rrggbb[aa]` for colors.
    pub color: Option<String>,
    /// The text recognised in an image; `None` until it was read.
    pub recognized: Option<Arc<str>>,
    /// The contents of the QR codes in an image; `None` until it was looked at.
    pub codes: Option<Vec<String>>,
}

/// The clipboard history service. Share it with an `Arc`.
pub struct ClipboardService {
    history: ClipboardHistory,
    output: Arc<dyn ClipboardOutput>,
    clips: RwLock<Vec<Clip>>,
    /// Held while the clips are read again, so two reloads (a copy and the image worker) can't
    /// finish out of order and put back an older list.
    reloading: Mutex<()>,
    /// Lower-cased identifiers and names of applications whose copies are not read.
    excluded: RwLock<Vec<String>>,
    /// Whether a watcher feeds the history, so the view can say when it cannot.
    watching: AtomicBool,
    /// Read copies marked as concealed or transient: the user turned "ignore passwords" off.
    read_marked: Arc<AtomicBool>,
    /// Hash of the identity of what the service last put on the clipboard itself. The
    /// watcher reports that copy like any other; it is not recorded again, so the clip keeps
    /// its source application.
    own_write: Mutex<Option<u64>>,
    /// The running paste sequence, see [`sequence`].
    sequence: Mutex<Option<sequence::Sequence>>,
    /// Reads the text in copied images; `None` when the user turned it off.
    recognizer: RwLock<Option<Arc<dyn TextRecognizer>>>,
    /// Image clips to read, for the worker thread.
    image_jobs: Mutex<Option<Sender<i64>>>,
    /// Open history views, told when an image was read.
    views: Mutex<Vec<ViewNotifier>>,
    /// Told the text of each copy made elsewhere, such as workflows with a clipboard
    /// trigger.
    copy_listeners: Mutex<Vec<CopyListener>>,
}

/// Hears the text of a copy.
type CopyListener = Arc<dyn Fn(&str) + Send + Sync>;

impl fmt::Debug for ClipboardService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardService")
            .field("clips", &read(&self.clips).len())
            .field("watching", &self.watching.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl ClipboardService {
    /// A service over `history`, loaded from it.
    pub fn new(history: ClipboardHistory, output: Arc<dyn ClipboardOutput>) -> Arc<Self> {
        let service = Arc::new(Self {
            history,
            output,
            clips: RwLock::new(Vec::new()),
            reloading: Mutex::new(()),
            excluded: RwLock::new(Vec::new()),
            watching: AtomicBool::new(false),
            read_marked: Arc::new(AtomicBool::new(false)),
            own_write: Mutex::new(None),
            sequence: Mutex::new(None),
            recognizer: RwLock::new(None),
            image_jobs: Mutex::new(None),
            views: Mutex::new(Vec::new()),
            copy_listeners: Mutex::new(Vec::new()),
        });
        service.set_excluded_apps(DEFAULT_EXCLUDED_APPS.iter().copied());
        service.reload();
        service.start_image_worker();
        service
    }

    /// Starts the thread that reads copied images one after another.
    fn start_image_worker(self: &Arc<Self>) {
        let (sender, receiver) = mpsc::channel::<i64>();
        let service: Weak<Self> = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("clipboard-images".into())
            .spawn(move || {
                spellbar_platform::thread::lower_current_thread_priority();
                while let Ok(id) = receiver.recv() {
                    let Some(service) = service.upgrade() else {
                        break;
                    };
                    service.read_image(id);
                }
            });
        match spawned {
            Ok(_) => *lock(&self.image_jobs) = Some(sender),
            Err(error) => log::warn!("copied images are not read: {error}"),
        }
    }

    /// Reads the text and QR codes in copied images with `recognizer`, or not at all with
    /// `None`. Turning it on reads the most recent images copied before.
    pub fn set_recognizer(&self, recognizer: Option<Arc<dyn TextRecognizer>>) {
        let on = recognizer.is_some();
        *self
            .recognizer
            .write()
            .unwrap_or_else(PoisonError::into_inner) = recognizer;
        if !on {
            return;
        }
        let backlog: Vec<i64> = read(&self.clips)
            .iter()
            .filter(|clip| {
                clip.meta.kind == ClipKind::Image
                    && (clip.codes.is_none() || clip.recognized.is_none())
            })
            .take(BACKLOG_IMAGES)
            .map(|clip| clip.meta.id)
            .collect();
        for id in backlog {
            self.queue_image(id);
        }
    }

    fn queue_image(&self, id: i64) {
        if let Some(jobs) = lock(&self.image_jobs).as_ref() {
            let _ = jobs.send(id);
        }
    }

    /// Reads what image clip `id` says, unless it was read already, and stores it.
    fn read_image(&self, id: i64) {
        let Some(recognizer) = self
            .recognizer
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return;
        };
        let has = |format: &str| {
            self.history
                .get(id)
                .ok()
                .flatten()
                .is_some_and(|meta| meta.formats.iter().any(|name| name == format))
        };
        let wants_codes = !has(image_text::QR_CODES);
        let wants_text = !has(image_text::RECOGNIZED) && recognizer.available();
        if !wants_codes && !wants_text {
            return;
        }
        let png = match self.history.format(id, content::PNG) {
            Ok(Some(png)) => png,
            Ok(None) => return,
            Err(err) => {
                log::warn!("could not read clip {id}: {err}");
                return;
            }
        };
        let mut changed = false;
        if wants_codes {
            let codes = image_text::qr_codes(&png).join("\n");
            changed |= self
                .history
                .set_format(id, image_text::QR_CODES, codes.as_bytes())
                .inspect_err(|err| log::warn!("could not store the codes of clip {id}: {err}"))
                .unwrap_or(false);
        }
        if wants_text {
            match recognizer.recognize_png(&png) {
                Ok(text) => {
                    changed |= self
                        .history
                        .set_format(id, image_text::RECOGNIZED, text.trim().as_bytes())
                        .inspect_err(|err| {
                            log::warn!("could not store the text of clip {id}: {err}");
                        })
                        .unwrap_or(false);
                }
                Err(error) => log::info!("no text recognized in clip {id}: {error}"),
            }
        }
        if changed {
            // Decrypted again with what was read. The list is swapped in one step, so a view
            // rendering meanwhile never sees the clip missing.
            self.reload_refreshing(Some(id));
            for view in lock(&self.views).iter() {
                view.notify();
            }
        }
    }

    /// Tells `notifier`'s view when images were read, until [`detach_view`](Self::detach_view).
    pub(crate) fn attach_view(&self, notifier: ViewNotifier) {
        lock(&self.views).push(notifier);
    }

    pub(crate) fn detach_view(&self, id: spellbar_core::ViewId) {
        lock(&self.views).retain(|view| view.id() != id);
    }

    /// Starts watching the clipboard. Copies are recorded until the returned watcher is
    /// dropped.
    pub fn watch(self: &Arc<Self>) -> spellbar_platform::Result<Watcher> {
        let filter = Arc::clone(self);
        let recorder = Arc::clone(self);
        let read_marked = Arc::clone(&self.read_marked);
        let watcher = Watcher::start_with(
            move || read_marked.load(Ordering::Relaxed),
            move |app| !filter.is_excluded(app),
            move |change| recorder.record(&change),
        )?;
        self.watching.store(true, Ordering::Relaxed);
        Ok(watcher)
    }

    /// Calls `listener` with the text of every copy made in another application that the
    /// privacy settings let through, while a watcher runs ([`Self::watch`] or
    /// [`Self::watch_copies`]).
    pub fn on_copy(&self, listener: impl Fn(&str) + Send + Sync + 'static) {
        lock(&self.copy_listeners).push(Arc::new(listener));
    }

    /// Watches the clipboard only for [`Self::on_copy`] listeners, recording nothing: for
    /// when clipboard history is off but something still follows copies. The same privacy
    /// settings apply.
    pub fn watch_copies(self: &Arc<Self>) -> spellbar_platform::Result<Watcher> {
        let filter = Arc::clone(self);
        let listener = Arc::clone(self);
        let read_marked = Arc::clone(&self.read_marked);
        Watcher::start_with(
            move || read_marked.load(Ordering::Relaxed),
            move |app| !filter.is_excluded(app),
            move |change| {
                if let Change::Copied { contents, .. } = &change
                    && let Some(text) = &contents.text
                {
                    listener.tell_copy(text);
                }
            },
        )
    }

    fn tell_copy(&self, text: &str) {
        let listeners: Vec<CopyListener> = lock(&self.copy_listeners).clone();
        for listener in listeners {
            listener(text);
        }
    }

    /// Applies the user's privacy settings (CLIP-2): the applications whose copies are not
    /// read, and whether to skip passwords, which covers copies marked as concealed or
    /// transient and the known password managers ([`DEFAULT_EXCLUDED_APPS`]).
    pub fn set_privacy(&self, excluded_apps: &[String], ignore_passwords: bool) {
        let defaults = DEFAULT_EXCLUDED_APPS
            .iter()
            .copied()
            .filter(|_| ignore_passwords);
        self.set_excluded_apps(defaults.chain(excluded_apps.iter().map(String::as_str)));
        self.read_marked.store(!ignore_passwords, Ordering::Relaxed);
    }

    /// Notes that the watcher was stopped, so the history view can say so.
    pub fn stopped_watching(&self) {
        self.watching.store(false, Ordering::Relaxed);
    }

    /// Replaces how many clips are kept and for how long, and applies it right away.
    pub fn set_limits(&self, max_items: usize, retention: Option<std::time::Duration>) {
        let options = spellbar_store::ClipboardOptions {
            max_items,
            retention,
            ..self.history.options()
        };
        if options != self.history.options() {
            self.history.set_options(options);
            self.prune();
        }
    }

    /// How many clips the history holds, and how many of them are pinned.
    pub fn counts(&self) -> (usize, usize) {
        let clips = read(&self.clips);
        let pinned = clips.iter().filter(|clip| clip.meta.is_pinned()).count();
        (clips.len(), pinned)
    }

    /// Replaces the applications whose copies are not read.
    pub fn set_excluded_apps<'a>(&self, apps: impl IntoIterator<Item = &'a str>) {
        *self
            .excluded
            .write()
            .unwrap_or_else(PoisonError::into_inner) =
            apps.into_iter().map(str::to_lowercase).collect();
    }

    fn is_excluded(&self, app: Option<&SourceApp>) -> bool {
        app.is_some_and(|app| app.is_one_of(read(&self.excluded).iter().map(String::as_str)))
    }

    /// The plain text of the `offset`-th most recently copied clip that has text: 0 is the
    /// latest copy. Pinned clips count by when they were last copied, like any other.
    pub fn recent_text(&self, offset: usize) -> Option<String> {
        let mut recent: Vec<(i64, i64)> = read(&self.clips)
            .iter()
            .filter(|clip| {
                matches!(
                    clip.meta.kind,
                    ClipKind::Text | ClipKind::Link | ClipKind::Color | ClipKind::Html
                )
            })
            .map(|clip| (clip.meta.last_copied_at, clip.meta.id))
            .collect();
        recent.sort_unstable_by(|a, b| b.cmp(a));
        let (_, id) = *recent.get(offset)?;
        match self.history.text(id) {
            Ok(text) => text,
            Err(err) => {
                log::warn!("could not read clip {id}: {err}");
                None
            }
        }
    }

    /// The latest clips, most recently copied first (pinned ones by when they were copied
    /// too): their ID, title and kind, at most `count`.
    pub fn recent(&self, count: usize) -> Vec<(i64, String, ClipKind)> {
        let mut clips: Vec<(i64, i64, String, ClipKind)> = read(&self.clips)
            .iter()
            .map(|clip| {
                (
                    clip.meta.last_copied_at,
                    clip.meta.id,
                    clip.title.clone(),
                    clip.meta.kind,
                )
            })
            .collect();
        clips.sort_unstable_by_key(|clip| std::cmp::Reverse((clip.0, clip.1)));
        clips
            .into_iter()
            .take(count)
            .map(|(_, id, title, kind)| (id, title, kind))
            .collect()
    }

    /// The plain text of clip `id`, if it has text.
    pub fn text_of(&self, id: i64) -> Option<String> {
        self.history
            .text(id)
            .inspect_err(|err| log::warn!("could not read clip {id}: {err}"))
            .ok()
            .flatten()
    }

    /// Records one clipboard change.
    pub fn record(&self, change: &Change) {
        let Change::Copied { contents, source } = change else {
            if let Change::Skipped { reason, .. } = change {
                log::debug!("clipboard copy not recorded: {reason:?}");
            }
            return;
        };
        let Some(encoded) = content::encode(contents) else {
            return;
        };
        let own = self
            .own_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if own == Some(identity_hash(&encoded.identity)) {
            return;
        }
        if let Some(text) = &contents.text {
            self.tell_copy(text);
        }
        self.copied_elsewhere();
        let mut formats: Vec<(&str, &[u8])> = encoded
            .formats
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice()))
            .collect();
        let size;
        if let Some(image) = &contents.image {
            size = format!("{}x{}", image.width, image.height);
            formats.push((IMAGE_SIZE, size.as_bytes()));
        }
        let clip = NewClip {
            kind: encoded.kind,
            formats: &formats,
            identity: &encoded.identity,
            source_app_id: source.as_ref().map(|app| app.id.as_str()),
            source_app_name: source.as_ref().map(|app| app.name.as_str()),
        };
        match self.history.add(&clip) {
            Ok(id) => {
                self.reload();
                if encoded.kind == ClipKind::Image {
                    self.queue_image(id);
                }
            }
            Err(err) => log::warn!("could not record a copy: {err}"),
        }
    }

    /// Reads the clips again, reusing what was already decrypted.
    fn reload(&self) {
        self.reload_refreshing(None);
    }

    /// Reads the clips again, reusing what was already decrypted except clip `refresh`, which
    /// is decrypted again because formats were added to it.
    fn reload_refreshing(&self, refresh: Option<i64>) {
        let _reloading = lock(&self.reloading);
        let metas = match self
            .history
            .list(self.history.options().max_items.saturating_add(1000))
        {
            Ok(metas) => metas,
            Err(err) => {
                log::warn!("could not read the clipboard history: {err}");
                return;
            }
        };
        let previous: HashMap<i64, Clip> = read(&self.clips)
            .iter()
            .filter(|clip| Some(clip.meta.id) != refresh)
            .map(|clip| (clip.meta.id, clip.clone()))
            .collect();
        let clips = metas
            .into_iter()
            .filter_map(|meta| match previous.get(&meta.id) {
                Some(known) => Some(Clip {
                    meta,
                    ..known.clone()
                }),
                None => self.load(meta),
            })
            .collect();
        *self.clips.write().unwrap_or_else(PoisonError::into_inner) = clips;
    }

    /// Decrypts what a clip needs for listing and searching.
    fn load(&self, meta: ClipMeta) -> Option<Clip> {
        let format = |name: &str| match self.history.format(meta.id, name) {
            Ok(bytes) => bytes,
            Err(err) => {
                log::warn!("could not read clip {}: {err}", meta.id);
                None
            }
        };
        let mut files = Vec::new();
        let mut image_size = None;
        let mut recognized = None;
        let mut codes = None;
        let full_text = match meta.kind {
            ClipKind::Files => {
                files =
                    content::parse_uri_list(&String::from_utf8_lossy(&format(content::URI_LIST)?));
                Some(
                    files
                        .iter()
                        .map(|path| path.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
            }
            ClipKind::Image => {
                image_size = format(IMAGE_SIZE).and_then(|size| {
                    let size = String::from_utf8_lossy(&size).into_owned();
                    let (width, height) = size.split_once('x')?;
                    Some((width.parse().ok()?, height.parse().ok()?))
                });
                if meta
                    .formats
                    .iter()
                    .any(|name| name == image_text::RECOGNIZED)
                {
                    recognized = format(image_text::RECOGNIZED)
                        .map(|bytes| Arc::<str>::from(String::from_utf8_lossy(&bytes).as_ref()));
                }
                if meta.formats.iter().any(|name| name == image_text::QR_CODES) {
                    codes = format(image_text::QR_CODES).map(|bytes| {
                        String::from_utf8_lossy(&bytes)
                            .lines()
                            .filter(|line| !line.is_empty())
                            .map(str::to_owned)
                            .collect()
                    });
                }
                None
            }
            _ => format(content::TEXT).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        };
        let (text, text_truncated) = match full_text {
            Some(text) => {
                let truncated = text.chars().nth(SEARCH_CHARS).is_some();
                let kept: String = text.chars().take(SEARCH_CHARS).collect();
                (Some(Arc::<str>::from(kept)), truncated)
            }
            None => (None, false),
        };
        let title = content::title(
            meta.kind,
            text.as_deref(),
            &files,
            image_size,
            recognized.as_deref(),
        );
        let mut haystack = title.to_lowercase();
        let joined_codes = codes.as_ref().map(|codes: &Vec<String>| codes.join("\n"));
        for part in [
            text.as_deref(),
            meta.source_app_name.as_deref(),
            recognized.as_deref(),
            joined_codes.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            haystack.push('\n');
            haystack.push_str(&part.to_lowercase());
        }
        let color = (meta.kind == ClipKind::Color)
            .then(|| text.as_deref().and_then(parse_color))
            .flatten();
        Some(Clip {
            meta,
            text,
            text_truncated,
            title,
            haystack: haystack.into(),
            files,
            image_size,
            color,
            recognized,
            codes,
        })
    }

    pub(crate) fn clips(&self) -> RwLockReadGuard<'_, Vec<Clip>> {
        read(&self.clips)
    }

    /// Whether a watcher records copies.
    pub fn is_watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }

    /// The contents to put back on the clipboard for a clip.
    pub(crate) fn contents(&self, id: i64) -> Result<Contents, ActionError> {
        let meta = self
            .history
            .get(id)
            .map_err(failed)?
            .ok_or_else(|| ActionError::ItemNotFound(id.to_string()))?;
        let mut error = None;
        let contents = content::decode(meta.kind, |name| match self.history.format(id, name) {
            Ok(bytes) => bytes,
            Err(err) => {
                error = Some(err);
                None
            }
        });
        match (contents, error) {
            (Some(contents), _) => Ok(contents),
            (None, Some(err)) => Err(failed(err)),
            (None, None) => Err(ActionError::Failed("This clip is empty".into())),
        }
    }

    /// Puts a clip back on the clipboard and moves it to the top of the history.
    pub(crate) fn copy(&self, id: i64, contents: &Contents) -> Result<(), ActionError> {
        self.prepare_write(id, contents)?;
        self.output.copy(contents).map_err(ActionError::Failed)
    }

    /// Pastes a clip into the frontmost application and moves it to the top of the history.
    pub(crate) fn paste(&self, id: i64, contents: &Contents) -> Result<(), ActionError> {
        self.prepare_write(id, contents)?;
        self.output.paste(contents).map_err(ActionError::Failed)
    }

    fn prepare_write(&self, id: i64, contents: &Contents) -> Result<(), ActionError> {
        *self
            .own_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            content::encode(contents).map(|encoded| identity_hash(&encoded.identity));
        self.history.touch(id).map_err(failed)?;
        self.reload();
        Ok(())
    }

    /// Puts `text` on the clipboard as a new copy, such as the text of an image.
    pub(crate) fn copy_text(&self, text: &str) -> Result<(), ActionError> {
        self.output
            .copy(&Contents::text(text))
            .map_err(ActionError::Failed)
    }

    pub(crate) fn set_pinned(&self, id: i64, pinned: bool) -> Result<(), ActionError> {
        self.history.set_pinned(id, pinned).map_err(failed)?;
        self.reload();
        Ok(())
    }

    pub(crate) fn delete(&self, id: i64) -> Result<(), ActionError> {
        self.history.delete(id).map_err(failed)?;
        self.reload();
        Ok(())
    }

    /// Deletes every clip, or every unpinned one. Returns how many were deleted.
    pub fn clear(&self, keep_pinned: bool) -> Result<usize, ActionError> {
        let deleted = self.history.clear(keep_pinned).map_err(failed)?;
        self.reload();
        Ok(deleted)
    }

    /// Applies retention and the size limit; call now and then.
    pub fn prune(&self) {
        match self.history.prune() {
            Ok(0) => {}
            Ok(_) => self.reload(),
            Err(err) => log::warn!("could not prune the clipboard history: {err}"),
        }
    }

    /// The PNG to show for an image clip in the detail pane.
    pub fn preview_image(&self, id: i64) -> Option<Vec<u8>> {
        let read = |name| self.history.format(id, name).ok().flatten();
        read(content::THUMBNAIL).or_else(|| read(content::PNG))
    }
}

fn identity_hash(identity: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    identity.hash(&mut hasher);
    hasher.finish()
}

#[allow(clippy::needless_pass_by_value, reason = "used with map_err")]
fn failed(err: spellbar_store::Error) -> ActionError {
    ActionError::Failed(err.to_string())
}

fn read<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The clipboard history commands.
pub fn commands(service: &Arc<ClipboardService>) -> CommandsProvider {
    let open = Arc::clone(service);
    let clear = Arc::clone(service);
    let history = Command::new(
        "history",
        "Clipboard History",
        move |_: &str, _: &ActionContext| {
            Ok(Outcome::Push(Box::new(ClipboardView::new(Arc::clone(
                &open,
            )))))
        },
    )
    .with_subtitle("Search, paste and pin what you copied")
    .with_icon(Icon::Glyph {
        name: "clipboard".into(),
    })
    .with_keywords(&[
        "clipboard",
        "copy",
        "paste",
        "history",
        "pasteboard",
        "clips",
    ])
    .with_action(Action::new("open", "Open Command").with_shortcut("Enter"));
    let clear = Command::new(
        "clear",
        "Clear Clipboard History",
        move |_: &str, context: &ActionContext| {
            if !context.confirmed {
                return Ok(ActionOutcome::Confirm {
                    confirmation: Confirmation {
                        title: "Clear Clipboard History?".into(),
                        message: Some(
                            "Everything you copied is deleted, except pinned clips. This cannot \
                             be undone."
                                .into(),
                        ),
                        confirm_title: "Clear History".into(),
                        destructive: true,
                    },
                }
                .into());
            }
            let deleted = clear.clear(true)?;
            Ok(ActionOutcome::Toast {
                style: ToastStyle::Success,
                message: match deleted {
                    0 => "The clipboard history is already empty".into(),
                    1 => "Deleted 1 clip".into(),
                    n => format!("Deleted {n} clips"),
                },
            }
            .into())
        },
    )
    .with_subtitle("Delete everything you copied, except pinned clips")
    .with_icon(Icon::Glyph {
        name: "trash".into(),
    })
    .with_keywords(&["clipboard", "clear", "delete", "history", "erase"]);
    let stop = Arc::clone(service);
    let stop_sequence = Command::new(
        "stop-sequence",
        "Stop Paste Sequence",
        move |_: &str, _: &ActionContext| {
            Ok(ActionOutcome::Hud {
                message: if stop.stop_sequence() {
                    "Paste Sequence Stopped".into()
                } else {
                    "No Paste Sequence Running".into()
                },
            }
            .into())
        },
    )
    .with_subtitle("Stop pasting clips one after another")
    .with_icon(Icon::Glyph {
        name: "clipboard".into(),
    })
    .with_keywords(&["clipboard", "paste", "sequence", "sequentially", "stop"]);
    CommandsProvider::new(
        "clipboard",
        SectionKind::Commands,
        vec![history, clear, stop_sequence],
    )
    .with_scope(
        spellbar_core::ScopeSpec::new(
            "clipboard",
            "Clipboard History",
            &["c"],
            spellbar_core::ScopeTarget::Command(spellbar_core::ItemId::new("clipboard", "history")),
        )
        .with_icon(Icon::Glyph {
            name: "clipboard".into(),
        })
        .with_placeholder("Search clipboard history…"),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use spellbar_core::ViewController;
    use spellbar_core::protocol::{Icon, ListView, View};
    use spellbar_platform::clipboard::{Image, Skipped};
    use spellbar_store::{ClipboardKey, ClipboardOptions, ManualClock, Store, StoreOptions};

    use super::*;

    #[derive(Default)]
    struct Recorder {
        copied: Mutex<Vec<Contents>>,
        pasted: Mutex<Vec<Contents>>,
        notes: Mutex<Vec<String>>,
        fail_copy: AtomicBool,
    }

    impl ClipboardOutput for Recorder {
        fn copy(&self, contents: &Contents) -> Result<(), String> {
            if self.fail_copy.load(Ordering::SeqCst) {
                return Err("the clipboard is busy".into());
            }
            self.copied
                .lock()
                .expect("not poisoned")
                .push(contents.clone());
            Ok(())
        }

        fn paste(&self, contents: &Contents) -> Result<(), String> {
            self.pasted
                .lock()
                .expect("not poisoned")
                .push(contents.clone());
            Ok(())
        }

        fn notify(&self, message: &str) {
            self.notes
                .lock()
                .expect("not poisoned")
                .push(message.to_owned());
        }

        fn notify_failure(&self, message: &str) {
            self.notes
                .lock()
                .expect("not poisoned")
                .push(format!("failed: {message}"));
        }

        fn has_focus(&self) -> bool {
            false
        }
    }

    /// The test clock; copies are a second apart so their order is clear.
    fn clock() -> Arc<ManualClock> {
        thread_local!(static CLOCK: Arc<ManualClock> = Arc::new(ManualClock::new(1_800_000_000_000)));
        CLOCK.with(Arc::clone)
    }

    fn service() -> (Arc<ClipboardService>, Arc<Recorder>) {
        let store = Store::open_in_memory_with(StoreOptions::default(), clock()).expect("works");
        let history = store
            .clipboard(
                ClipboardKey::generate().expect("works"),
                ClipboardOptions::default(),
            )
            .expect("works");
        let output = Arc::new(Recorder::default());
        (ClipboardService::new(history, output.clone()), output)
    }

    fn app(name: &str) -> SourceApp {
        SourceApp {
            id: format!("org.example.{name}"),
            name: name.into(),
        }
    }

    fn copy(service: &ClipboardService, contents: Contents, source: &str) {
        clock().advance(Duration::from_secs(1));
        service.record(&Change::Copied {
            contents,
            source: Some(app(source)),
        });
    }

    fn list(view: &mut ClipboardView, query: &str) -> ListView {
        match view.render(query) {
            View::List(list) => *list,
            other => panic!("expected a list, got {other:?}"),
        }
    }

    fn titles(list: &ListView) -> Vec<(Option<&str>, Vec<&str>)> {
        list.sections
            .iter()
            .map(|section| {
                (
                    section.title.as_deref(),
                    section
                        .items
                        .iter()
                        .map(|item| item.title.as_str())
                        .collect(),
                )
            })
            .collect()
    }

    fn ctx() -> ActionContext {
        ActionContext::with_query("")
    }

    #[test]
    fn copies_are_recorded_newest_first_and_deduplicated() {
        let (service, _) = service();
        copy(&service, Contents::text("first"), "Editor");
        copy(&service, Contents::text("second"), "Browser");
        copy(&service, Contents::text("first"), "Terminal");
        let clips = service.clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].title, "first");
        assert_eq!(clips[0].meta.copy_count, 2);
        assert_eq!(clips[0].meta.source_app_name.as_deref(), Some("Terminal"));
        assert_eq!(clips[1].title, "second");
    }

    fn copied_texts(recorder: &Recorder) -> Vec<String> {
        recorder
            .copied
            .lock()
            .expect("not poisoned")
            .iter()
            .filter_map(|contents| contents.text.clone())
            .collect()
    }

    fn id_of(service: &ClipboardService, title: &str) -> i64 {
        service
            .clips()
            .iter()
            .find(|clip| clip.title == title)
            .expect("the clip exists")
            .meta
            .id
    }

    #[test]
    fn sequences_paste_clips_in_the_order_they_were_copied() {
        let (service, recorder) = service();
        for text in ["one", "two", "three"] {
            copy(&service, Contents::text(text), "Editor");
        }
        assert_eq!(
            service
                .start_sequence(id_of(&service, "two"))
                .expect("starts"),
            2
        );
        assert_eq!(
            service.sequence_status(),
            Some(SequenceStatus {
                current: 1,
                total: 2
            })
        );
        // The watcher reports the sequence's own write; that is not a new copy.
        copy(&service, Contents::text("two"), "Editor");
        assert!(service.sequence_status().is_some());

        let first = service.paste_seen().expect("a sequence runs");
        let second = service.paste_seen().expect("a sequence runs");
        service.advance(first);
        assert_eq!(copied_texts(&recorder), ["two"], "a later paste wins");
        service.advance(second);
        assert_eq!(copied_texts(&recorder), ["two", "three"]);
        let last = service.paste_seen().expect("a sequence runs");
        service.advance(last);
        assert_eq!(service.sequence_status(), None);
        assert_eq!(
            *recorder.notes.lock().expect("not poisoned"),
            ["Paste Sequence Finished"]
        );
        // The history order is untouched by the sequence.
        assert_eq!(service.clips()[0].title, "three");
    }

    #[test]
    fn a_sequence_that_cannot_write_the_clipboard_stops_with_a_failure() {
        let (service, recorder) = service();
        for text in ["one", "two"] {
            copy(&service, Contents::text(text), "Editor");
        }
        service
            .start_sequence(id_of(&service, "one"))
            .expect("starts");
        recorder.fail_copy.store(true, Ordering::SeqCst);
        let paste = service.paste_seen().expect("a sequence runs");
        service.advance(paste);
        assert_eq!(service.sequence_status(), None);
        assert_eq!(
            *recorder.notes.lock().expect("not poisoned"),
            ["failed: Paste Sequence Stopped"]
        );
    }

    #[test]
    fn a_new_copy_ends_the_sequence() {
        let (service, _recorder) = service();
        copy(&service, Contents::text("one"), "Editor");
        copy(&service, Contents::text("two"), "Editor");
        service
            .start_sequence(id_of(&service, "one"))
            .expect("starts");
        copy(&service, Contents::text("something else"), "Browser");
        assert_eq!(service.sequence_status(), None);
        assert_eq!(service.paste_seen(), None);
        assert!(matches!(
            service.start_sequence(-1),
            Err(ActionError::ItemNotFound(_))
        ));
    }

    #[test]
    fn skipped_and_empty_copies_are_not_recorded() {
        let (service, _) = service();
        service.record(&Change::Skipped {
            reason: Skipped::Concealed,
            source: Some(app("Vault")),
        });
        copy(&service, Contents::text("   \n "), "Editor");
        assert!(service.clips().is_empty());
    }

    #[test]
    fn excluded_apps_match_id_name_or_executable() {
        let (service, _) = service();
        service.set_excluded_apps(["org.example.vault", "Keeper", "secrets"]);
        let excluded = |id: &str, name: &str| {
            service.is_excluded(Some(&SourceApp {
                id: id.into(),
                name: name.into(),
            }))
        };
        assert!(excluded("org.example.Vault", "Vault"));
        assert!(excluded("x", "keeper"));
        assert!(excluded(r"C:\Programs\Secrets.exe", "Secrets Manager"));
        assert!(!excluded("org.example.editor", "Editor"));
        assert!(!service.is_excluded(None));
        assert!(DEFAULT_EXCLUDED_APPS.iter().all(|app| !app.is_empty()));
    }

    #[test]
    fn the_view_shows_long_histories_in_pages() {
        let (service, _) = service();
        for number in 0..105 {
            copy(&service, Contents::text(format!("clip {number}")), "Editor");
        }
        let mut view = ClipboardView::new(Arc::clone(&service));
        let rows = |list: &ListView| list.sections.iter().map(|s| s.items.len()).sum::<usize>();
        let first = list(&mut view, "");
        assert_eq!(rows(&first), 100);
        assert_eq!(
            first.pagination,
            Some(spellbar_core::protocol::Pagination { has_more: true })
        );
        view.load_more();
        let all = list(&mut view, "");
        assert_eq!(rows(&all), 105);
        assert_eq!(
            all.pagination,
            Some(spellbar_core::protocol::Pagination { has_more: false })
        );
        // Another search starts at the first page again.
        let found = list(&mut view, "clip");
        assert_eq!(rows(&found), 100);
        view.load_more();
        assert_eq!(rows(&list(&mut view, "clip")), 105);
        view.set_dropdown("text");
        assert_eq!(rows(&list(&mut view, "clip")), 100);
    }

    #[test]
    fn the_view_searches_filters_and_groups_pinned_clips() {
        let (service, _) = service();
        copy(&service, Contents::text("hello world"), "Editor");
        copy(
            &service,
            Contents::text("https://example.com/docs"),
            "Browser",
        );
        copy(&service, Contents::text("#ff8800"), "Design");
        copy(
            &service,
            Contents {
                image: Some(Image {
                    width: 2,
                    height: 1,
                    rgba: vec![255; 8],
                }),
                ..Contents::default()
            },
            "Screenshots",
        );
        let mut view = ClipboardView::new(Arc::clone(&service));

        let all = list(&mut view, "");
        assert_eq!(
            titles(&all),
            [(
                Some("Recent"),
                vec![
                    "Image (2×1)",
                    "#ff8800",
                    "https://example.com/docs",
                    "hello world"
                ]
            )]
        );
        let color = &all.sections[0].items[1];
        assert_eq!(
            color.icon,
            Icon::Color {
                color: "#ff8800".into()
            }
        );
        assert!(
            color
                .detail
                .as_ref()
                .expect("works")
                .markdown
                .as_deref()
                .expect("works")
                .starts_with("![#ff8800](media:color/ff8800)")
        );

        // Every word must match the text, title or source application.
        assert_eq!(
            titles(&list(&mut view, "WORLD hel")),
            [(Some("Recent"), vec!["hello world"])]
        );
        assert_eq!(
            titles(&list(&mut view, "browser")),
            [(Some("Recent"), vec!["https://example.com/docs"])]
        );
        assert!(list(&mut view, "nothing like this").sections.is_empty());

        view.set_dropdown("links");
        assert_eq!(
            titles(&list(&mut view, "")),
            [(Some("Recent"), vec!["https://example.com/docs"])]
        );
        view.set_dropdown("all");

        let id = all.sections[0].items[3].id.clone();
        assert!(matches!(
            view.perform(&id, "pin", &ctx()),
            Ok(Outcome::Refresh)
        ));
        let pinned = list(&mut view, "");
        assert_eq!(pinned.sections[0].title.as_deref(), Some("Pinned"));
        assert_eq!(pinned.sections[0].items[0].title, "hello world");
        assert!(
            pinned.sections[0].items[0]
                .actions
                .iter()
                .any(|a| a.id == "unpin")
        );
    }

    #[test]
    fn pasting_moves_a_clip_up_without_recording_the_echo() {
        let (service, output) = service();
        copy(&service, Contents::text("older"), "Editor");
        copy(&service, Contents::text("newer"), "Browser");
        let mut view = ClipboardView::new(Arc::clone(&service));
        let older = list(&mut view, "older").sections[0].items[0].id.clone();

        clock().advance(Duration::from_secs(1));
        let outcome = view.perform(&older, "paste", &ctx()).expect("works");
        assert!(matches!(outcome, Outcome::Action(ActionOutcome::Close)));
        assert_eq!(
            output.pasted.lock().expect("not poisoned").as_slice(),
            [Contents::text("older")]
        );

        // The watcher then reports the app's own write, with the target app in front.
        copy(&service, Contents::text("older"), "Terminal");
        let clips = service.clips();
        assert_eq!(clips[0].title, "older");
        assert_eq!(clips[0].meta.copy_count, 2);
        assert_eq!(clips[0].meta.source_app_name.as_deref(), Some("Editor"));
        drop(clips);

        // A real copy of the same text later is recorded again.
        copy(&service, Contents::text("older"), "Terminal");
        assert_eq!(service.clips()[0].meta.copy_count, 3);
    }

    #[test]
    fn rich_text_pastes_as_plain_text_on_request() {
        let (service, output) = service();
        copy(
            &service,
            Contents {
                text: Some("bold".into()),
                html: Some("<b>bold</b>".into()),
                ..Contents::default()
            },
            "Browser",
        );
        let mut view = ClipboardView::new(Arc::clone(&service));
        let id = list(&mut view, "").sections[0].items[0].id.clone();
        view.perform(&id, "copy", &ctx()).expect("works");
        view.perform(&id, "paste-plain", &ctx()).expect("works");
        assert_eq!(
            output.copied.lock().expect("not poisoned")[0]
                .html
                .as_deref(),
            Some("<b>bold</b>")
        );
        assert_eq!(
            output.pasted.lock().expect("not poisoned").as_slice(),
            [Contents::text("bold")]
        );
    }

    #[test]
    fn deleting_all_asks_first_and_keeps_pinned_clips() {
        let (service, _) = service();
        copy(&service, Contents::text("keep"), "Editor");
        copy(&service, Contents::text("drop"), "Editor");
        let mut view = ClipboardView::new(Arc::clone(&service));
        let keep = list(&mut view, "keep").sections[0].items[0].id.clone();
        view.perform(&keep, "pin", &ctx()).expect("works");

        let asked = view.perform(&keep, "delete-all", &ctx()).expect("works");
        assert!(matches!(
            asked,
            Outcome::Action(ActionOutcome::Confirm { .. })
        ));
        assert_eq!(service.clips().len(), 2);

        let confirmed = ActionContext {
            confirmed: true,
            ..ctx()
        };
        view.perform(&keep, "delete-all", &confirmed)
            .expect("works");
        let clips = service.clips();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].title, "keep");
    }

    #[test]
    fn unknown_rows_and_actions_are_errors() {
        let (service, _) = service();
        copy(&service, Contents::text("x"), "Editor");
        let mut view = ClipboardView::new(Arc::clone(&service));
        let id = list(&mut view, "").sections[0].items[0].id.clone();
        assert!(matches!(
            view.perform("clip-999", "paste", &ctx()),
            Err(ActionError::ItemNotFound(_))
        ));
        assert!(matches!(
            view.perform("other", "paste", &ctx()),
            Err(ActionError::ItemNotFound(_))
        ));
        assert!(matches!(
            view.perform(&id, "fly", &ctx()),
            Err(ActionError::Unsupported { .. })
        ));
    }

    struct FakeRecognizer;

    impl TextRecognizer for FakeRecognizer {
        fn available(&self) -> bool {
            true
        }

        fn recognize_png(&self, _png: &[u8]) -> Result<String, String> {
            Ok("  Table for two at Marmalade Bistro \n".into())
        }
    }

    fn image_of(png: &[u8]) -> Contents {
        let image = image::load_from_memory(png).expect("decode").to_rgba8();
        Contents {
            image: Some(Image {
                width: image.width() as usize,
                height: image.height() as usize,
                rgba: image.into_raw(),
            }),
            ..Contents::default()
        }
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn copied_images_are_read_for_text_and_qr_codes() {
        let (service, recorder) = service();
        let png = image_text::tests::qr_png("https://example.org/menu");
        // Off: images are not read.
        copy(&service, image_of(&png), "Camera");
        std::thread::sleep(Duration::from_millis(200));
        assert!(service.clips()[0].codes.is_none());

        // On: the image copied before is read too.
        service.set_recognizer(Some(Arc::new(FakeRecognizer)));
        wait_for("the image to be read", || {
            let clips = service.clips();
            clips[0].recognized.is_some() && clips[0].codes.is_some()
        });
        let clip = service.clips()[0].clone();
        assert_eq!(
            clip.recognized.as_deref(),
            Some("Table for two at Marmalade Bistro")
        );
        assert_eq!(
            clip.codes.as_deref(),
            Some(&["https://example.org/menu".to_owned()][..])
        );
        let meta = service
            .history
            .get(clip.meta.id)
            .expect("get")
            .expect("clip");
        assert!(
            meta.formats
                .iter()
                .any(|name| name == image_text::RECOGNIZED)
        );

        let mut view = ClipboardView::new(Arc::clone(&service));
        let found = list(&mut view, "bistro");
        assert_eq!(found.sections[0].items.len(), 1, "found by its text");
        assert_eq!(
            list(&mut view, "example.org").sections[0].items.len(),
            1,
            "and its code"
        );
        let row = &found.sections[0].items[0];
        assert_eq!(
            row.title, "Table for two at Marmalade Bistro",
            "titled by the start of its text"
        );
        let ids: Vec<&str> = row
            .actions
            .iter()
            .map(|action| action.id.as_str())
            .collect();
        assert!(ids.contains(&"copy-text") && ids.contains(&"open-code"));
        assert!(ids.contains(&"copy-code"));
        let markdown = row
            .detail
            .as_ref()
            .and_then(|detail| detail.markdown.clone());
        let markdown = markdown.expect("preview");
        assert!(markdown.contains("Text in this image"), "{markdown}");
        assert!(
            markdown.contains("**QR code:** ` https://example.org/menu `"),
            "{markdown}"
        );

        view.perform(&row.id, "copy-text", &ctx())
            .expect("copy text");
        view.perform(&row.id, "copy-code", &ctx())
            .expect("copy code");
        assert_eq!(
            copied_texts(&recorder),
            [
                "Table for two at Marmalade Bistro",
                "https://example.org/menu"
            ]
        );

        // Turned off again: new images are not read.
        service.set_recognizer(None);
        copy(
            &service,
            image_of(&image_text::tests::qr_png("second")),
            "Camera",
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(service.clips()[0].codes.is_none());
    }
}
