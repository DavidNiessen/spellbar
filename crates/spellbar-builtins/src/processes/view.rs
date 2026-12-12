//! The Processes list: applications with their processes added up, then the other
//! processes, sorted by CPU, memory or name, refreshing while it is open.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, DropdownOption, EmptyView, Icon, ItemDetail, ListItem,
    ListSection, ListView, Metadata, SearchBar, SearchDropdown, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Confirmation, Outcome, ToastStyle, ViewController,
    ViewNotifier,
};
use spellbar_platform::processes::{Listener, ProcessInfo};

use super::{Monitor, ProcessApp, Snapshot};
use crate::files::reveal_title;
use crate::format::{absolute_time, format_bytes};

const SHOW: &str = "show-processes";
const QUIT: &str = "quit";
const FORCE_QUIT: &str = "force-quit";
const QUIT_TREE: &str = "force-quit-tree";
const REVEAL: &str = "reveal";
const COPY_PID: &str = "copy-pid";
const COPY_PATH: &str = "copy-path";
const DETAILS: &str = "toggle-details";

/// Row IDs of applications start with this; processes are their PID.
const APP_PREFIX: &str = "app:";

/// The order of the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Sort {
    /// Busiest first.
    #[default]
    Cpu,
    /// Largest first.
    Memory,
    /// Alphabetical.
    Name,
}

impl Sort {
    const ALL: [Self; 3] = [Self::Cpu, Self::Memory, Self::Name];

    fn value(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Name => "name",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Cpu => "Sort by CPU",
            Self::Memory => "Sort by Memory",
            Self::Name => "Sort by Name",
        }
    }

    fn compare(self, a: &Usage<'_>, b: &Usage<'_>) -> Ordering {
        let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
        match self {
            Self::Cpu => b.cpu.total_cmp(&a.cpu).then_with(by_name),
            Self::Memory => b.memory.cmp(&a.memory).then_with(by_name),
            Self::Name => by_name(),
        }
    }
}

/// What a row adds up.
struct Usage<'a> {
    name: &'a str,
    cpu: f32,
    memory: u64,
}

/// The Processes list, or the processes of one application.
#[derive(Debug)]
pub struct ProcessesView {
    monitor: Arc<Monitor>,
    sort: Sort,
    details: bool,
    /// Only this application's processes.
    app: Option<ProcessApp>,
}

impl ProcessesView {
    /// The list of every process `monitor` samples.
    pub fn new(monitor: Arc<Monitor>) -> Self {
        Self {
            monitor,
            sort: Sort::default(),
            details: false,
            app: None,
        }
    }
}

/// The processes of an application, as indexes into the snapshot.
struct Group<'a> {
    app: &'a ProcessApp,
    members: Vec<usize>,
    cpu: f32,
    memory: u64,
}

fn groups(snapshot: &Snapshot) -> Vec<Group<'_>> {
    let mut groups: BTreeMap<&str, Group<'_>> = BTreeMap::new();
    for (at, app) in snapshot.apps.iter().enumerate() {
        let Some(app) = app else { continue };
        let process = &snapshot.processes[at];
        let group = groups.entry(app.id.as_str()).or_insert_with(|| Group {
            app,
            members: Vec::new(),
            cpu: 0.0,
            memory: 0,
        });
        group.members.push(at);
        group.cpu += process.cpu;
        group.memory += process.memory;
    }
    groups.into_values().collect()
}

/// Whether a process row matches the typed words.
fn matches(process: &ProcessInfo, ports: &[Listener], needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let port = needle.trim_start_matches(':');
    process.name.to_lowercase().contains(needle)
        || process.pid.to_string() == needle
        || process
            .exe
            .as_ref()
            .is_some_and(|exe| exe.to_string_lossy().to_lowercase().contains(needle))
        || ports
            .iter()
            .any(|listener| listener.port.to_string() == port)
}

fn percent(cpu: f32) -> String {
    if cpu >= 10.0 {
        format!("{cpu:.0}%")
    } else {
        format!("{cpu:.1}%")
    }
}

fn ports_text(ports: &[Listener]) -> Option<String> {
    let mut seen = HashSet::new();
    let list: Vec<String> = ports
        .iter()
        .filter(|listener| seen.insert(listener.port))
        .map(|listener| format!(":{}", listener.port))
        .collect();
    (!list.is_empty()).then(|| list.join(" "))
}

impl ProcessesView {
    fn process_row(&self, snapshot: &Snapshot, at: usize) -> ListItem {
        let process = &snapshot.processes[at];
        let ports = snapshot
            .ports
            .get(&process.pid)
            .map_or(&[][..], Vec::as_slice);
        let mut subtitle = format!("PID {}", process.pid);
        if let Some(text) = ports_text(ports) {
            subtitle = format!("{subtitle} · {text}");
        }
        let icon = snapshot.apps[at]
            .as_ref()
            .map_or_else(|| glyph("cpu"), |app| app.icon.clone());
        let mut item = ListItem::new(process.pid.to_string(), process.name.clone())
            .with_subtitle(subtitle)
            .with_icon(icon);
        if snapshot.measured {
            item = item.with_accessory(Accessory::Text {
                text: percent(process.cpu),
            });
        }
        item = item.with_accessory(Accessory::Text {
            text: format_bytes(process.memory),
        });
        item = item
            .with_action(Action::new(QUIT, "Quit Process").with_shortcut("Enter"))
            .with_action(
                Action::new(FORCE_QUIT, "Force Quit Process")
                    .with_shortcut("mod+Enter")
                    .destructive(),
            );
        if !descendants(snapshot, process.pid).is_empty() {
            item = item.with_action(
                Action::new(QUIT_TREE, "Force Quit with Child Processes")
                    .with_shortcut("ctrl+shift+x")
                    .destructive(),
            );
        }
        if process.exe.is_some() {
            item =
                item.with_action(Action::new(REVEAL, reveal_title()).with_shortcut("mod+shift+f"));
        }
        item = item.with_action(Action::new(COPY_PID, "Copy Process ID").with_shortcut("mod+."));
        if process.exe.is_some() {
            item =
                item.with_action(Action::new(COPY_PATH, "Copy Path").with_shortcut("mod+shift+c"));
        }
        item = item.with_action(self.details_action());
        if self.details {
            item = item.with_detail(detail(snapshot, at, ports));
        }
        item
    }

    fn details_action(&self) -> Action {
        Action::new(
            DETAILS,
            if self.details {
                "Hide Details"
            } else {
                "Show Details"
            },
        )
        .with_shortcut("mod+d")
    }

    fn group_row(snapshot: &Snapshot, group: &Group<'_>) -> ListItem {
        let count = group.members.len();
        let mut ports: Vec<Listener> = group
            .members
            .iter()
            .filter_map(|&at| snapshot.ports.get(&snapshot.processes[at].pid))
            .flatten()
            .cloned()
            .collect();
        ports.sort();
        let mut subtitle = if count == 1 {
            "1 process".to_owned()
        } else {
            format!("{count} processes")
        };
        if let Some(text) = ports_text(&ports) {
            subtitle = format!("{subtitle} · {text}");
        }
        let mut item = ListItem::new(
            format!("{APP_PREFIX}{}", group.app.id),
            group.app.name.clone(),
        )
        .with_subtitle(subtitle)
        .with_icon(group.app.icon.clone());
        if snapshot.measured {
            item = item.with_accessory(Accessory::Text {
                text: percent(group.cpu),
            });
        }
        item = item
            .with_accessory(Accessory::Text {
                text: format_bytes(group.memory),
            })
            .with_action(Action::new(SHOW, "Show Processes").with_shortcut("Enter"))
            .with_action(Action::new(QUIT, "Quit App").with_shortcut("mod+Enter"))
            .with_action(
                Action::new(FORCE_QUIT, "Force Quit App")
                    .with_shortcut("ctrl+x")
                    .destructive(),
            );
        item
    }

    fn sorted(&self, snapshot: &Snapshot, mut rows: Vec<usize>) -> Vec<usize> {
        rows.sort_by(|&a, &b| {
            let (a, b) = (&snapshot.processes[a], &snapshot.processes[b]);
            self.sort.compare(
                &Usage {
                    name: &a.name,
                    cpu: a.cpu,
                    memory: a.memory,
                },
                &Usage {
                    name: &b.name,
                    cpu: b.cpu,
                    memory: b.memory,
                },
            )
        });
        rows
    }

    fn sections(&self, snapshot: &Snapshot, needle: &str) -> Vec<ListSection> {
        let matching = |at: &usize| {
            let process = &snapshot.processes[*at];
            let ports = snapshot
                .ports
                .get(&process.pid)
                .map_or(&[][..], Vec::as_slice);
            matches(process, ports, needle)
        };
        if let Some(app) = &self.app {
            let members: Vec<usize> = (0..snapshot.processes.len())
                .filter(|&at| snapshot.apps[at].as_ref().is_some_and(|a| a.id == app.id))
                .filter(matching)
                .collect();
            let items = self
                .sorted(snapshot, members)
                .into_iter()
                .map(|at| self.process_row(snapshot, at))
                .collect::<Vec<_>>();
            return section(None, items).into_iter().collect();
        }
        let mut groups: Vec<Group<'_>> = groups(snapshot)
            .into_iter()
            .filter(|group| {
                needle.is_empty()
                    || group.app.name.to_lowercase().contains(needle)
                    || group.members.iter().any(matching)
            })
            .collect();
        groups.sort_by(|a, b| {
            self.sort.compare(
                &Usage {
                    name: &a.app.name,
                    cpu: a.cpu,
                    memory: a.memory,
                },
                &Usage {
                    name: &b.app.name,
                    cpu: b.cpu,
                    memory: b.memory,
                },
            )
        });
        let apps = groups
            .iter()
            .map(|group| Self::group_row(snapshot, group))
            .collect();
        let others: Vec<usize> = (0..snapshot.processes.len())
            .filter(|&at| snapshot.apps[at].is_none())
            .filter(matching)
            .collect();
        let others = self
            .sorted(snapshot, others)
            .into_iter()
            .map(|at| self.process_row(snapshot, at))
            .collect();
        section(Some("Applications"), apps)
            .into_iter()
            .chain(section(Some("Processes"), others))
            .collect()
    }

    fn end(
        &self,
        snapshot: &Snapshot,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let force = action_id != QUIT;
        // The processes to end, children before their parents, and what to call them.
        let (targets, name): (Vec<u32>, String) = if let Some(id) = item_id.strip_prefix(APP_PREFIX)
        {
            let group = groups(snapshot)
                .into_iter()
                .find(|group| group.app.id == id)
                .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
            let pids: HashSet<u32> = group
                .members
                .iter()
                .map(|&at| snapshot.processes[at].pid)
                .collect();
            // Quitting asks the app's main processes, which close their helpers; force
            // quitting ends every one.
            let targets = group
                .members
                .iter()
                .map(|&at| &snapshot.processes[at])
                .filter(|process| {
                    force || !process.parent.is_some_and(|parent| pids.contains(&parent))
                })
                .map(|process| process.pid)
                .collect();
            (targets, group.app.name.clone())
        } else {
            let process = find(snapshot, item_id)?;
            let mut targets = Vec::new();
            if action_id == QUIT_TREE {
                targets = descendants(snapshot, process.pid);
            }
            targets.push(process.pid);
            (targets, process.name.clone())
        };
        if !context.confirmed {
            let children = targets.len().saturating_sub(1);
            let (title, message, confirm) = match action_id {
                QUIT => (
                    format!("Quit “{name}”?"),
                    "It may ask to save your work first.".to_owned(),
                    "Quit",
                ),
                QUIT_TREE => (
                    format!("Force quit “{name}” and what it started?"),
                    format!(
                        "{children} child {} end at once too. Unsaved work in them is lost.",
                        if children == 1 {
                            "process"
                        } else {
                            "processes"
                        }
                    ),
                    "Force Quit",
                ),
                _ => (
                    format!("Force quit “{name}”?"),
                    "It ends at once. Unsaved work in it is lost.".to_owned(),
                    "Force Quit",
                ),
            };
            return Ok(ActionOutcome::Confirm {
                confirmation: Confirmation {
                    title,
                    message: Some(message),
                    confirm_title: confirm.into(),
                    destructive: force,
                },
            }
            .into());
        }
        let mut failure = None;
        for pid in &targets {
            if let Err(message) = self.monitor.source().end(*pid, force) {
                failure.get_or_insert(message);
            }
        }
        self.monitor.refresh();
        let (style, message) = match failure {
            Some(message) => (
                ToastStyle::Failure,
                format!("Could Not Quit {name}: {message}"),
            ),
            None if force => (ToastStyle::Success, format!("Force Quit {name}")),
            None => (ToastStyle::Success, format!("Asked {name} to Quit")),
        };
        Ok(ActionOutcome::Toast { style, message }.into())
    }
}

fn section(title: Option<&str>, items: Vec<ListItem>) -> Option<ListSection> {
    (!items.is_empty()).then(|| ListSection {
        title: title.map(Into::into),
        items,
    })
}

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn find<'a>(snapshot: &'a Snapshot, item_id: &str) -> Result<&'a ProcessInfo, ActionError> {
    let pid: u32 = item_id
        .parse()
        .map_err(|_| ActionError::ItemNotFound(item_id.into()))?;
    snapshot
        .processes
        .iter()
        .find(|process| process.pid == pid)
        .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))
}

/// Every process `pid` started, directly or not, deepest first.
pub(crate) fn descendants(snapshot: &Snapshot, pid: u32) -> Vec<u32> {
    let mut found = Vec::new();
    let mut seen = HashSet::from([pid]);
    let mut frontier = vec![pid];
    while let Some(parent) = frontier.pop() {
        for process in &snapshot.processes {
            if process.parent == Some(parent) && seen.insert(process.pid) {
                found.push(process.pid);
                frontier.push(process.pid);
            }
        }
    }
    // Children end before their parents, so a parent cannot start them again.
    found.reverse();
    found
}

fn detail(snapshot: &Snapshot, at: usize, ports: &[Listener]) -> ItemDetail {
    let process = &snapshot.processes[at];
    let label = |title: &str, text: String| Metadata::Label {
        title: title.into(),
        text,
    };
    let mut metadata = vec![label("Process ID", process.pid.to_string())];
    if let Some(parent) = process.parent {
        let name = snapshot
            .processes
            .iter()
            .find(|other| other.pid == parent)
            .map_or_else(String::new, |other| format!(" ({})", other.name));
        metadata.push(label("Parent", format!("{parent}{name}")));
    }
    if let Some(app) = &snapshot.apps[at] {
        metadata.push(label("Application", app.name.clone()));
    }
    if snapshot.measured {
        metadata.push(label("CPU", percent(process.cpu)));
    }
    metadata.push(label("Memory", format_bytes(process.memory)));
    if process.started > 0 {
        let ms = i64::try_from(process.started)
            .unwrap_or(i64::MAX)
            .saturating_mul(1000);
        metadata.push(label("Started", absolute_time(ms)));
    }
    if !ports.is_empty() {
        metadata.push(Metadata::Tags {
            title: "Listening On".into(),
            tags: ports
                .iter()
                .map(|listener| format!("{}:{}", listener.address, listener.port))
                .collect(),
        });
    }
    if let Some(exe) = &process.exe {
        metadata.push(Metadata::Separator);
        metadata.push(label("Executable", exe.display().to_string()));
    }
    let markdown = (!process.command.is_empty()).then(|| {
        let command = process.command.join(" ").replace("```", "` ` `");
        format!("```\n{command}\n```")
    });
    ItemDetail { markdown, metadata }
}

impl ViewController for ProcessesView {
    fn title(&self) -> String {
        self.app
            .as_ref()
            .map_or_else(|| "Processes".into(), |app| app.name.clone())
    }

    fn render(&mut self, query: &str) -> View {
        let snapshot = self.monitor.snapshot();
        let needle = query.trim().to_lowercase();
        let sections = self.sections(&snapshot, &needle);
        ListView {
            search: SearchBar {
                placeholder: Some("Search by name, PID or port…".into()),
                filtering: false,
                dropdown: Some(SearchDropdown {
                    tooltip: "Sort".into(),
                    options: Sort::ALL
                        .iter()
                        .map(|sort| DropdownOption::new(sort.value(), sort.title()))
                        .collect(),
                    value: self.sort.value().into(),
                }),
            },
            sections,
            empty: Some(EmptyView {
                title: if needle.is_empty() {
                    "No Processes".into()
                } else {
                    "No Matching Processes".into()
                },
                description: Some("Search by name, process ID or a port such as :3000.".into()),
                icon: glyph("activity"),
            }),
            show_detail: self.details,
            loading: !snapshot.measured,
            selected: None,
            pagination: None,
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let snapshot = self.monitor.snapshot();
        match action_id {
            DETAILS => {
                self.details = !self.details;
                Ok(Outcome::Refresh)
            }
            SHOW => {
                let id = item_id
                    .strip_prefix(APP_PREFIX)
                    .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
                let app = snapshot
                    .apps
                    .iter()
                    .flatten()
                    .find(|app| app.id == id)
                    .cloned()
                    .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
                Ok(Outcome::Push(Box::new(Self {
                    monitor: Arc::clone(&self.monitor),
                    sort: self.sort,
                    details: self.details,
                    app: Some(app),
                })))
            }
            QUIT | FORCE_QUIT | QUIT_TREE => self.end(&snapshot, item_id, action_id, context),
            COPY_PID => Ok(ActionOutcome::CopyText {
                text: find(&snapshot, item_id)?.pid.to_string(),
            }
            .into()),
            COPY_PATH | REVEAL => {
                let process = find(&snapshot, item_id)?;
                let exe = process
                    .exe
                    .as_ref()
                    .ok_or_else(|| ActionError::Failed("The executable is not known".into()))?;
                if action_id == COPY_PATH {
                    return Ok(ActionOutcome::CopyText {
                        text: exe.display().to_string(),
                    }
                    .into());
                }
                self.monitor
                    .host()
                    .reveal(exe)
                    .map_err(ActionError::Failed)?;
                Ok(ActionOutcome::Close.into())
            }
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }

    fn set_dropdown(&mut self, value: &str) {
        if let Some(sort) = Sort::ALL.into_iter().find(|sort| sort.value() == value) {
            self.sort = sort;
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.monitor.attach(notifier);
    }
}
