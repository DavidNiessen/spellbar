//! The project and SSH host lists.

use std::sync::Arc;

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, EmptyView, Icon, ItemDetail, ListItem, ListSection, ListView,
    Metadata, SearchBar, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Outcome, ViewController, ViewNotifier,
};

use super::{Developer, Project, SshHost, Status, ToolApp, web_url};
use crate::files::{display_folder, reveal_title};
use crate::format::absolute_time;

const OPEN_EDITOR: &str = "open-editor";
const OPEN_TERMINAL: &str = "open-terminal";
const REVEAL: &str = "reveal";
const OPEN_REMOTE: &str = "open-remote";
const COPY_PATH: &str = "copy-path";
const RESCAN: &str = "rescan";
const CONNECT: &str = "connect";
const COPY_COMMAND: &str = "copy-command";
const COPY_ADDRESS: &str = "copy-address";
const EDIT_CONFIG: &str = "edit-config";

fn glyph(name: &str) -> Icon {
    Icon::Glyph { name: name.into() }
}

fn done(result: Result<(), String>) -> Result<Outcome, ActionError> {
    result.map_err(ActionError::Failed)?;
    Ok(ActionOutcome::Close.into())
}

/// "Search Projects": the git repositories below the project folders.
#[derive(Debug)]
pub struct ProjectsView {
    developer: Arc<Developer>,
}

impl ProjectsView {
    /// The projects `developer` found, and finds.
    pub fn new(developer: Arc<Developer>) -> Self {
        Self { developer }
    }

    fn row(&self, project: &Project, tools: &Tools) -> ListItem {
        let home = self.developer.home();
        let status = self.developer.status(&project.path);
        let folder = display_folder(&project.path, home);
        let mut item = ListItem::new(project.path.to_string_lossy(), project.name.clone())
            .with_subtitle(
                project
                    .path
                    .parent()
                    .map_or_else(String::new, |parent| display_folder(parent, home)),
            )
            .with_icon(glyph("git-branch"))
            .with_keywords([folder.clone()]);
        if let Some(status) = status.as_ref().filter(|status| status.is_dirty()) {
            item = item.with_accessory(Accessory::Text {
                text: changes(status),
            });
        }
        if let Some(branch) = &project.branch {
            item = item.with_accessory(Accessory::Tag {
                text: branch.clone(),
            });
        }
        let open = tools.editor.as_ref().map_or_else(
            || "Open Folder".to_owned(),
            |app| format!("Open in {}", app.name),
        );
        item = item.with_action(Action::new(OPEN_EDITOR, open).with_shortcut("Enter"));
        if let Some(terminal) = &tools.terminal {
            item = item.with_action(
                Action::new(OPEN_TERMINAL, format!("Open in {}", terminal.name))
                    .with_shortcut("mod+Enter"),
            );
        }
        let web = project.remote.as_deref().and_then(web_url);
        if web.is_some() {
            item = item.with_action(
                Action::new(OPEN_REMOTE, "Open Repository Page").with_shortcut("mod+o"),
            );
        }
        item = item
            .with_action(Action::new(REVEAL, reveal_title()).with_shortcut("mod+shift+f"))
            .with_action(Action::new(COPY_PATH, "Copy Path").with_shortcut("mod+shift+c"))
            .with_action(Action::new(RESCAN, "Look for Projects Again").with_shortcut("mod+r"));

        let label = |title: &str, text: String| Metadata::Label {
            title: title.into(),
            text,
        };
        let mut metadata = vec![label("Folder", folder)];
        if let Some(branch) = &project.branch {
            metadata.push(label("Branch", branch.clone()));
        }
        match &status {
            Some(status) => {
                metadata.push(label(
                    "Changes",
                    if status.is_dirty() {
                        changes(status)
                    } else {
                        "None".into()
                    },
                ));
                if status.ahead > 0 || status.behind > 0 {
                    metadata.push(label(
                        "Upstream",
                        format!("{} ahead, {} behind", status.ahead, status.behind),
                    ));
                }
            }
            None => metadata.push(label("Changes", "…".into())),
        }
        if let Some(remote) = &project.remote {
            metadata.push(match &web {
                Some(url) => Metadata::Link {
                    title: "Remote".into(),
                    text: remote.clone(),
                    url: url.clone(),
                },
                None => label("Remote", remote.clone()),
            });
        }
        if project.changed_ms > 0 {
            metadata.push(label("Last Change", absolute_time(project.changed_ms)));
        }
        item.with_detail(ItemDetail {
            markdown: None,
            metadata,
        })
    }

    fn empty(&self) -> EmptyView {
        let roots: Vec<String> = self
            .developer
            .roots()
            .iter()
            .map(
                |root| match display_folder(root, self.developer.home()).as_str() {
                    // "No git repositories in ~." reads like a typo.
                    "~" => "your home folder".to_owned(),
                    folder => folder.to_owned(),
                },
            )
            .collect();
        EmptyView {
            title: "No Projects".into(),
            description: Some(format!(
                "No git repositories in {}. Choose project folders in Settings › Developer.",
                roots.join(", ")
            )),
            icon: glyph("git-branch"),
        }
    }
}

/// The editor and terminal, looked up once per rendering.
struct Tools {
    editor: Option<ToolApp>,
    terminal: Option<ToolApp>,
}

/// "3 changed, 1 untracked".
fn changes(status: &Status) -> String {
    let mut parts = Vec::new();
    if status.changed > 0 {
        parts.push(format!("{} changed", status.changed));
    }
    if status.untracked > 0 {
        parts.push(format!("{} untracked", status.untracked));
    }
    parts.join(", ")
}

impl ViewController for ProjectsView {
    fn title(&self) -> String {
        "Projects".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let (projects, scanned) = self.developer.projects();
        let host = self.developer.host();
        let tools = Tools {
            editor: host.editor(),
            terminal: host.terminal(),
        };
        let items: Vec<ListItem> = projects
            .iter()
            .map(|project| self.row(project, &tools))
            .collect();
        ListView {
            search: SearchBar {
                placeholder: Some("Search projects…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: if items.is_empty() {
                Vec::new()
            } else {
                vec![ListSection { title: None, items }]
            },
            empty: scanned.then(|| self.empty()),
            show_detail: true,
            loading: !scanned,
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
        if action_id == RESCAN {
            self.developer.scan_in_background();
            return Ok(Outcome::Refresh);
        }
        let (projects, _) = self.developer.projects();
        let project = projects
            .iter()
            .find(|project| project.path.to_string_lossy() == item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))?;
        let host = self.developer.host();
        match action_id {
            OPEN_EDITOR => done(host.open_in_editor(&project.path)),
            OPEN_TERMINAL => done(host.open_in_terminal(&project.path)),
            REVEAL => done(host.reveal(&project.path)),
            OPEN_REMOTE => {
                let url = project
                    .remote
                    .as_deref()
                    .and_then(web_url)
                    .ok_or_else(|| ActionError::Failed("The remote has no web page".into()))?;
                done(host.open_url(&url))
            }
            COPY_PATH => Ok(ActionOutcome::CopyText {
                text: project.path.to_string_lossy().into_owned(),
            }
            .into()),
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        self.developer.attach(notifier);
    }
}

/// "Search SSH Hosts": the hosts of the SSH config.
#[derive(Debug)]
pub struct SshHostsView {
    developer: Arc<Developer>,
    hosts: Vec<SshHost>,
}

impl SshHostsView {
    /// The hosts of `developer`'s SSH config, read now.
    pub fn new(developer: Arc<Developer>) -> Self {
        let hosts = developer.ssh_hosts();
        Self { developer, hosts }
    }

    fn find(&self, item_id: &str) -> Result<&SshHost, ActionError> {
        self.hosts
            .iter()
            .find(|host| host.alias == item_id)
            .ok_or_else(|| ActionError::ItemNotFound(item_id.into()))
    }
}

/// The command that connects to `host`.
fn ssh_command(host: &SshHost) -> Vec<String> {
    vec!["ssh".into(), host.alias.clone()]
}

impl ViewController for SshHostsView {
    fn title(&self) -> String {
        "SSH Hosts".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let terminal = self.developer.host().terminal();
        let connect = terminal.as_ref().map_or_else(
            || "Connect".to_owned(),
            |app| format!("Connect in {}", app.name),
        );
        let home = self.developer.home();
        let items: Vec<ListItem> = self
            .hosts
            .iter()
            .map(|host| {
                let mut item = ListItem::new(host.alias.clone(), host.alias.clone())
                    .with_subtitle(host.address())
                    .with_icon(glyph("server"))
                    .with_keywords(host.host_name.iter().chain(host.user.iter()).cloned());
                if let Some(jump) = &host.proxy_jump
                    && jump != "none"
                {
                    item = item.with_accessory(Accessory::Tag {
                        text: format!("via {jump}"),
                    });
                }
                let label = |title: &str, text: String| Metadata::Label {
                    title: title.into(),
                    text,
                };
                let mut metadata = vec![label("Address", host.address())];
                if let Some(identity) = &host.identity_file {
                    metadata.push(label("Identity", identity.clone()));
                }
                metadata.push(label("Defined In", display_folder(&host.file, home)));
                item.with_action(Action::new(CONNECT, connect.clone()).with_shortcut("Enter"))
                    .with_action(
                        Action::new(COPY_COMMAND, "Copy SSH Command").with_shortcut("mod+shift+c"),
                    )
                    .with_action(Action::new(COPY_ADDRESS, "Copy Address").with_shortcut("mod+."))
                    .with_action(Action::new(EDIT_CONFIG, "Edit SSH Config").with_shortcut("mod+e"))
                    .with_detail(ItemDetail {
                        markdown: None,
                        metadata,
                    })
            })
            .collect();
        let config = self.developer.ssh_config().map_or_else(
            || "~/.ssh/config".into(),
            |path| display_folder(&path, home),
        );
        ListView {
            search: SearchBar {
                placeholder: Some("Search SSH hosts…".into()),
                filtering: true,
                dropdown: None,
            },
            sections: if items.is_empty() {
                Vec::new()
            } else {
                vec![ListSection { title: None, items }]
            },
            empty: Some(EmptyView {
                title: "No SSH Hosts".into(),
                description: Some(format!("Hosts you add to {config} show up here.")),
                icon: glyph("server"),
            }),
            show_detail: false,
            loading: false,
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
        let host = self.find(item_id)?;
        match action_id {
            CONNECT => done(self.developer.host().run_in_terminal(&ssh_command(host))),
            COPY_COMMAND => Ok(ActionOutcome::CopyText {
                text: ssh_command(host).join(" "),
            }
            .into()),
            COPY_ADDRESS => Ok(ActionOutcome::CopyText {
                text: host.address(),
            }
            .into()),
            EDIT_CONFIG => done(self.developer.host().edit_file(&host.file)),
            other => Err(ActionError::Unsupported {
                item: item_id.into(),
                action: other.into(),
            }),
        }
    }
}
