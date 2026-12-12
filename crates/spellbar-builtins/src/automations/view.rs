//! The Automations page, the form that asks for an automation's input, and the output of a
//! shortcut.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use spellbar_core::protocol::{
    Accessory, ActionSpec as Action, ArgumentKind, ArgumentSpec as InlineArgument, DetailView,
    Dropdown, EmptyView, FormField, FormView, Icon, ListItem, ListSection, ListView, SearchBar,
    TextField, View,
};
use spellbar_core::{
    ActionContext, ActionError, ActionOutcome, Item, ItemKind, Outcome, ViewController,
    ViewNotifier,
};
use spellbar_platform::shortcuts::Shortcut;

use super::{Automations, RUN, input_argument, lock, shortcut_actions};

/// Asks for input in a form: on shortcuts.
const RUN_WITH_INPUT: &str = "run-with-input";
/// Reads the shortcuts again.
const REFRESH: &str = "refresh-shortcuts";
/// Row ID prefixes.
const SHORTCUT_ROW: &str = "shortcut:";
const SCRIPT_ROW: &str = "script:";

/// The user's automations: shortcuts by folder, then script commands.
pub struct AutomationsView {
    automations: Arc<Automations>,
    notifier: Arc<Mutex<Option<ViewNotifier>>>,
    /// The script items of the latest rendering, by row ID.
    scripts: HashMap<String, Item>,
}

impl std::fmt::Debug for AutomationsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutomationsView")
            .field("scripts", &self.scripts.len())
            .finish_non_exhaustive()
    }
}

impl AutomationsView {
    /// The page for `automations`. Shortcuts are read again when it opens.
    pub fn new(automations: Arc<Automations>) -> Self {
        Self {
            automations,
            notifier: Arc::new(Mutex::new(None)),
            scripts: HashMap::new(),
        }
    }

    /// Reads the shortcuts again on another thread and renders the page again after.
    fn refresh(&self) {
        if !self.automations.has_shortcuts_app() {
            return;
        }
        let automations = Arc::clone(&self.automations);
        let notifier = Arc::clone(&self.notifier);
        let spawned = std::thread::Builder::new()
            .name("shortcuts-list".into())
            .spawn(move || {
                automations.refresh();
                if let Some(notifier) = lock(&notifier).as_ref() {
                    notifier.notify();
                }
            });
        if let Err(error) = spawned {
            log::warn!("cannot read the shortcuts: {error}");
        }
    }

    fn shortcut_sections(&self) -> Vec<ListSection> {
        let mut sections: Vec<ListSection> = Vec::new();
        if let Some(problem) = self.automations.problem() {
            let mut row = ListItem::new(REFRESH, "Shortcuts Could Not Be Read")
                .with_subtitle(problem)
                .with_icon(Icon::Glyph {
                    name: "warning".into(),
                });
            row.actions = vec![Action::new(REFRESH, "Try Again").with_shortcut("Enter")];
            sections.push(ListSection {
                title: Some("Shortcuts".into()),
                items: vec![row],
            });
            return sections;
        }
        for shortcut in self.automations.shortcuts() {
            let title = shortcut.folder.as_ref().map_or_else(
                || "Shortcuts".to_owned(),
                |folder| format!("Shortcuts · {folder}"),
            );
            let row = shortcut_row(&shortcut);
            match sections
                .iter_mut()
                .find(|section| section.title.as_deref() == Some(title.as_str()))
            {
                Some(section) => section.items.push(row),
                None => sections.push(ListSection {
                    title: Some(title),
                    items: vec![row],
                }),
            }
        }
        sections
    }

    fn script_section(&mut self) -> Option<ListSection> {
        self.scripts.clear();
        let provider = self.automations.scripts()?;
        let items: Vec<ListItem> = provider
            .items()
            .iter()
            .filter(|item| item.kind == ItemKind::Command)
            .map(|item| {
                let id = format!("{SCRIPT_ROW}{}", item.id);
                let mut row =
                    ListItem::new(id.clone(), item.title.clone()).with_icon(item.icon.clone());
                row.subtitle.clone_from(&item.subtitle);
                row.keywords.clone_from(&item.keywords);
                row.accessories.clone_from(&item.accessories);
                if !item.arguments.is_empty() {
                    row.accessories.push(Accessory::Tag {
                        text: "Input".into(),
                    });
                }
                row.actions.clone_from(&item.actions);
                self.scripts.insert(id, item.clone());
                row
            })
            .collect();
        (!items.is_empty()).then(|| ListSection {
            title: Some("Script Commands".into()),
            items,
        })
    }

    fn perform_script(
        &self,
        item: &Item,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        let provider = self
            .automations
            .scripts()
            .ok_or_else(|| ActionError::ItemNotFound(item.id.to_string()))?;
        if action_id == RUN && !item.arguments.is_empty() {
            let item = item.clone();
            return Ok(Outcome::Push(Box::new(RunForm::new(
                item.title.clone(),
                item.arguments.clone(),
                move |arguments| {
                    let context = ActionContext {
                        arguments,
                        ..ActionContext::default()
                    };
                    provider.perform(&item, RUN, &context)
                },
            ))));
        }
        provider.perform(item, action_id, context)
    }
}

fn shortcut_row(shortcut: &Shortcut) -> ListItem {
    let mut row = ListItem::new(
        format!("{SHORTCUT_ROW}{}", shortcut.reference()),
        shortcut.name.clone(),
    )
    .with_icon(Icon::Glyph {
        name: "workflow".into(),
    });
    row.keywords = vec!["shortcut".into()];
    let mut actions = shortcut_actions();
    // In a list there is no input field: a form asks for it.
    actions.insert(
        1,
        Action::new(RUN_WITH_INPUT, "Run with Input…").with_shortcut("mod+i"),
    );
    row.actions = actions;
    row
}

impl ViewController for AutomationsView {
    fn title(&self) -> String {
        "Automations".into()
    }

    fn render(&mut self, _query: &str) -> View {
        let mut sections = self.shortcut_sections();
        sections.extend(self.script_section());
        let description = if self.automations.has_shortcuts_app() {
            "Shortcuts from the Shortcuts app and your script commands show up here. Create one \
             in the Shortcuts app, or with Create Script Command."
        } else {
            "Script commands are your automations on this system: any script with a Spellbar \
             header runs from the bar, with arguments. Start with Create Script Command."
        };
        ListView {
            search: SearchBar {
                placeholder: Some("Search automations…".into()),
                filtering: true,
                dropdown: None,
            },
            sections,
            empty: Some(EmptyView {
                title: "No Automations Yet".into(),
                description: Some(description.into()),
                icon: Icon::Glyph {
                    name: "workflow".into(),
                },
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
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if item_id == REFRESH {
            self.refresh();
            return Ok(Outcome::Refresh);
        }
        if let Some(item) = self.scripts.get(item_id) {
            return self.perform_script(item, action_id, context);
        }
        let shortcut = item_id
            .strip_prefix(SHORTCUT_ROW)
            .and_then(|reference| self.automations.find(reference))
            .ok_or_else(|| ActionError::ItemNotFound(item_id.to_owned()))?;
        if action_id == RUN_WITH_INPUT {
            let automations = Arc::clone(&self.automations);
            let name = shortcut.name.clone();
            return Ok(Outcome::Push(Box::new(RunForm::new(
                name,
                vec![input_argument()],
                move |arguments| {
                    automations.perform_shortcut(&shortcut, RUN, arguments.into_iter().next())
                },
            ))));
        }
        self.automations
            .perform_shortcut(&shortcut, action_id, None)
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *lock(&self.notifier) = Some(notifier);
        self.refresh();
    }
}

/// What a form does with the values.
type Submit = Box<dyn FnMut(Vec<String>) -> Result<Outcome, ActionError> + Send>;

/// Asks for an automation's arguments, then runs it.
pub(crate) struct RunForm {
    title: String,
    arguments: Vec<InlineArgument>,
    submit: Submit,
}

impl std::fmt::Debug for RunForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunForm")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

const SUBMIT: &str = "run";

impl RunForm {
    pub(crate) fn new(
        title: String,
        arguments: Vec<InlineArgument>,
        submit: impl FnMut(Vec<String>) -> Result<Outcome, ActionError> + Send + 'static,
    ) -> Self {
        Self {
            title,
            arguments,
            submit: Box::new(submit),
        }
    }

    fn field_id(index: usize) -> String {
        format!("argument-{index}")
    }
}

impl ViewController for RunForm {
    fn title(&self) -> String {
        self.title.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        let fields = self
            .arguments
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                let id = Self::field_id(index);
                match &argument.kind {
                    ArgumentKind::Dropdown { options } => {
                        let mut dropdown =
                            Dropdown::new(id, argument.placeholder.clone(), options.clone());
                        if argument.required {
                            dropdown = dropdown.required();
                        }
                        FormField::from(dropdown)
                    }
                    kind => {
                        let mut field = TextField::new(id, argument.placeholder.clone());
                        if argument.required {
                            field = field.required();
                        }
                        if *kind == ArgumentKind::Password {
                            field.password()
                        } else {
                            field.text()
                        }
                    }
                }
            })
            .collect();
        FormView::new(
            fields,
            vec![Action::new(SUBMIT, "Run").with_shortcut("mod+Enter")],
        )
        .into()
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if action_id != SUBMIT {
            return Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            });
        }
        let values = (0..self.arguments.len())
            .map(|index| {
                context
                    .form
                    .as_ref()
                    .and_then(|form| form.text(&Self::field_id(index)))
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        (self.submit)(values)
    }
}

/// What a shortcut returned, with Copy and Paste.
#[derive(Debug)]
pub struct OutputView {
    name: String,
    output: String,
}

const COPY: &str = "copy";
const PASTE: &str = "paste";

impl OutputView {
    /// The output of the shortcut `name`.
    pub fn new(name: String, output: String) -> Self {
        Self { name, output }
    }
}

impl ViewController for OutputView {
    fn title(&self) -> String {
        self.name.clone()
    }

    fn render(&mut self, _query: &str) -> View {
        let markdown = if self.output.is_empty() {
            "*The shortcut returned nothing.*".to_owned()
        } else {
            let longest = self
                .output
                .split(|c| c != '`')
                .map(str::len)
                .max()
                .unwrap_or(0);
            let fence = "`".repeat(longest.max(2) + 1);
            format!("{fence}\n{}\n{fence}", self.output)
        };
        View::Detail(Box::new(DetailView {
            markdown,
            metadata: Vec::new(),
            actions: vec![
                Action::new(COPY, "Copy Output").with_shortcut("Enter"),
                Action::new(PASTE, "Paste Output").with_shortcut("mod+Enter"),
            ],
            loading: false,
        }))
    }

    fn perform(
        &mut self,
        _item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        match action_id {
            COPY => Ok(ActionOutcome::CopyText {
                text: self.output.clone(),
            }
            .into()),
            PASTE => Ok(ActionOutcome::PasteText {
                text: self.output.clone(),
            }
            .into()),
            _ => Err(ActionError::Unsupported {
                item: String::new(),
                action: action_id.to_owned(),
            }),
        }
    }
}
