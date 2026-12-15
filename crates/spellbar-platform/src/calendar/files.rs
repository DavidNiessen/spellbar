//! Events from `.ics` files below folders: calendars sync tools such as vdirsyncer keep on
//! disk (a folder per calendar, a file per event, perhaps with `displayname` and `color`
//! files), and exported calendars (a file with many events).
//!
//! A file is a calendar of its own when it names itself (`X-WR-CALNAME`, `NAME`) or holds
//! several events; otherwise its folder is the calendar. Calendar IDs are the path of that
//! file or folder.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use jiff::Timestamp;

use super::ics::IcsFile;
use super::{Access, Calendar, CalendarStore, Event, Schedule};
use crate::pim::{files_below, vdir_meta};
use crate::{Error, Result};

/// A file as last read, kept until it changes.
#[derive(Debug)]
struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    file: Arc<IcsFile>,
    /// Whether it is a calendar of its own.
    own: bool,
}

/// The iCalendar files below some folders.
#[derive(Debug)]
pub struct IcsFolders {
    folders: Vec<PathBuf>,
    zone: String,
    cache: Mutex<HashMap<PathBuf, Cached>>,
}

impl IcsFolders {
    /// The `.ics` files in and below `folders` (files may be named too), with times without
    /// a zone in the system's zone.
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self::with_zone(folders, super::local_zone())
    }

    /// The same, with times without a zone in `zone` (an IANA name).
    pub fn with_zone(folders: Vec<PathBuf>, zone: impl Into<String>) -> Self {
        Self {
            folders,
            zone: zone.into(),
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The folders read.
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    fn read(&self, path: &Path) -> Option<(Arc<IcsFile>, bool)> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok();
        {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = cache.get(path)
                && cached.modified == modified
                && cached.len == metadata.len()
            {
                return Some((Arc::clone(&cached.file), cached.own));
            }
        }
        let bytes = std::fs::read(path)
            .inspect_err(|error| log::debug!("cannot read {}: {error}", path.display()))
            .ok()?;
        let file = Arc::new(IcsFile::parse(&String::from_utf8_lossy(&bytes)));
        let own = file.name().is_some() || file.event_uids() > 1;
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                path.to_path_buf(),
                Cached {
                    modified,
                    len: metadata.len(),
                    file: Arc::clone(&file),
                    own,
                },
            );
        Some((file, own))
    }

    /// The folder `path` was found below.
    fn root_of(&self, path: &Path) -> String {
        self.folders
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
            .map(|root| root.display().to_string())
            .unwrap_or_default()
    }
}

/// A calendar being put together from its files.
struct Gathered {
    calendar: Calendar,
    events: Vec<Event>,
}

impl CalendarStore for IcsFolders {
    fn name(&self) -> String {
        "iCalendar Files".into()
    }

    fn access(&self) -> Access {
        Access::Granted
    }

    fn schedule(&self, from: Timestamp, to: Timestamp) -> Result<Schedule> {
        let files = files_below(&self.folders, "ics");
        let mut calendars: BTreeMap<PathBuf, Gathered> = BTreeMap::new();
        for path in &files {
            let Some((file, own)) = self.read(path) else {
                continue;
            };
            if file.is_empty() {
                continue;
            }
            let home = if own {
                path.clone()
            } else {
                path.parent()
                    .map_or_else(|| path.clone(), Path::to_path_buf)
            };
            let gathered = calendars.entry(home.clone()).or_insert_with(|| {
                let fallback = home.file_stem().map_or_else(
                    || home.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                let (title, color) = if own {
                    (file.name().unwrap_or(fallback), file.color())
                } else {
                    (
                        vdir_meta(&home, "displayname").unwrap_or(fallback),
                        vdir_meta(&home, "color")
                            .and_then(|color| crate::pim::normalize_color(&color))
                            .or_else(|| file.color()),
                    )
                };
                Gathered {
                    calendar: Calendar {
                        id: home.display().to_string(),
                        title,
                        account: self.root_of(&home),
                        color,
                    },
                    events: Vec::new(),
                }
            });
            let id = gathered.calendar.id.clone();
            gathered
                .events
                .extend(
                    file.occurrences(from, to, &self.zone)
                        .into_iter()
                        .map(|mut event| {
                            event.calendar_id.clone_from(&id);
                            event.file = Some(path.clone());
                            event
                        }),
                );
        }
        self.cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|path, _| files.binary_search(path).is_ok());
        let mut schedule = Schedule::default();
        for gathered in calendars.into_values() {
            schedule.calendars.push(gathered.calendar);
            schedule.events.extend(gathered.events);
        }
        Ok(schedule)
    }

    fn open(&self, event: &Event) -> Result<()> {
        match &event.file {
            Some(file) => crate::shell::open_path(file),
            None => Err(Error::unsupported("opening an event without its file")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(uid: &str, start: &str) -> String {
        format!(
            "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:{uid}\nDTSTART:{start}\nDURATION:PT1H\nSUMMARY:{uid}\nEND:VEVENT\nEND:VCALENDAR\n"
        )
    }

    #[test]
    fn folders_of_single_events_and_exported_files_are_calendars() {
        let root = tempfile::tempdir().expect("temp dir");
        let work = root.path().join("account").join("work");
        std::fs::create_dir_all(&work).expect("folder");
        std::fs::write(work.join("displayname"), "Work\n").expect("name");
        std::fs::write(work.join("color"), "#FF8800\n").expect("color");
        std::fs::write(work.join("a.ics"), event("a", "20261214T090000Z")).expect("event");
        std::fs::write(work.join("b.ics"), event("b", "20261215T090000Z")).expect("event");
        std::fs::write(
            root.path().join("holidays.ics"),
            "BEGIN:VCALENDAR\nX-WR-CALNAME:Holidays\nBEGIN:VEVENT\nUID:h\nDTSTART;VALUE=DATE:20261225\nSUMMARY:Christmas\nEND:VEVENT\nEND:VCALENDAR\n",
        )
        .expect("export");
        let store = IcsFolders::with_zone(vec![root.path().to_path_buf()], "UTC");
        let schedule = store
            .schedule(
                "2026-12-14T00:00:00Z".parse().expect("from"),
                "2026-12-31T00:00:00Z".parse().expect("to"),
            )
            .expect("schedule");
        let calendars: Vec<_> = schedule
            .calendars
            .iter()
            .map(|calendar| (calendar.title.as_str(), calendar.color.as_deref()))
            .collect();
        assert_eq!(
            calendars,
            vec![("Work", Some("#ff8800")), ("Holidays", None)]
        );
        assert_eq!(
            schedule.calendars[0].account,
            root.path().display().to_string()
        );
        let mut events: Vec<_> = schedule
            .events
            .iter()
            .map(|event| (event.title.as_str(), event.calendar_id.as_str()))
            .collect();
        events.sort_unstable();
        let work_id = work.display().to_string();
        let holidays_id = root.path().join("holidays.ics").display().to_string();
        assert_eq!(
            events,
            vec![
                ("Christmas", holidays_id.as_str()),
                ("a", work_id.as_str()),
                ("b", work_id.as_str()),
            ]
        );
        assert!(schedule.events.iter().all(|event| event.file.is_some()));
    }
}
