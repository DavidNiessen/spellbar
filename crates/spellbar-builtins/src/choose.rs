//! Choosing among lines another program supplies (SET-7, dmenu-compatible): `spellbar choose`
//! reads lines from its standard input, the bar lists them, and the line the user picks goes
//! back to the program.
//!
//! [`ChooseView`] is the list. Whoever opened it waits on the [`ChoiceReceiver`] it came with
//! and gets exactly one [`Choice`]: the chosen lines, or [`Choice::Cancelled`] when the user
//! leaves the list, the view closes, or the waiting side gives up through a
//! [`ChoiceHandle`].

use std::fmt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use spellbar_core::protocol::{EmptyView, ListItem, ListSection, ListView, SearchBar};
use spellbar_core::{
    Accessory, ActionContext, ActionError, ActionOutcome, ActionSpec, Icon, Outcome,
    ViewController, ViewNotifier,
};

/// The most choices one list takes; more are left out.
pub const MAX_CHOICES: usize = 100_000;

/// Picks the selected row (single choice), or marks and unmarks it (several).
const CHOOSE: &str = "choose";
/// Ends a multiple choice with the marked rows.
const DONE: &str = "done";
/// Title of the list when the program gave no prompt.
const DEFAULT_TITLE: &str = "Choose";

/// How a choice ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// The chosen lines, in the order they were given.
    Chosen(Vec<String>),
    /// The user left without choosing, or the choice was given up.
    Cancelled,
}

/// What the list shows and allows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChooseOptions {
    /// Shown as the list's title and search placeholder.
    pub prompt: Option<String>,
    /// Let the user mark several lines and finish with "Done".
    pub multi: bool,
}

/// The one answer of a list, shared by the view and the handles that can cancel it.
struct Reply {
    sender: Mutex<Option<Sender<Choice>>>,
    notifier: Mutex<Option<ViewNotifier>>,
}

impl Reply {
    /// Sends `choice` unless an answer went out already. Returns whether this call answered.
    fn answer(&self, choice: Choice) -> bool {
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        sender.is_some_and(|sender| {
            // The receiver may be gone (the program quit); the list is answered either way.
            let _ = sender.send(choice);
            true
        })
    }

    fn answered(&self) -> bool {
        self.sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

/// Cancels a choice from outside the bar, such as when the bar hides or the waiting program
/// went away. Cheap to clone.
#[derive(Clone)]
pub struct ChoiceHandle(Arc<Reply>);

impl fmt::Debug for ChoiceHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChoiceHandle")
            .field("answered", &self.is_answered())
            .finish()
    }
}

impl ChoiceHandle {
    /// Ends the choice as cancelled, unless it ended already. The list then shows that it no
    /// longer waits.
    pub fn cancel(&self) {
        if self.0.answer(Choice::Cancelled) {
            let notifier = self
                .0
                .notifier
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(notifier) = notifier {
                notifier.notify();
            }
        }
    }

    /// Whether the choice ended.
    pub fn is_answered(&self) -> bool {
        self.0.answered()
    }
}

/// The waiting side of a [`ChooseView`].
#[derive(Debug)]
pub struct ChoiceReceiver {
    receiver: Receiver<Choice>,
    handle: ChoiceHandle,
}

impl ChoiceReceiver {
    /// A handle that cancels the choice.
    pub fn handle(&self) -> ChoiceHandle {
        self.handle.clone()
    }

    /// Waits until the choice ends.
    pub fn wait(self) -> Choice {
        self.receiver.recv().unwrap_or(Choice::Cancelled)
    }

    /// Waits at most `timeout`; `None` while the choice is still open.
    pub fn wait_timeout(&self, timeout: Duration) -> Option<Choice> {
        match self.receiver.recv_timeout(timeout) {
            Ok(choice) => Some(choice),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Choice::Cancelled),
        }
    }
}

/// The list of choices. Dropping it (the view closed) cancels the choice if it is still open.
pub struct ChooseView {
    choices: Vec<String>,
    options: ChooseOptions,
    marked: Vec<bool>,
    reply: Arc<Reply>,
}

impl fmt::Debug for ChooseView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChooseView")
            .field("choices", &self.choices.len())
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl ChooseView {
    /// A list of `choices` (at most [`MAX_CHOICES`]) and the receiver its answer goes to.
    pub fn new(mut choices: Vec<String>, options: ChooseOptions) -> (Self, ChoiceReceiver) {
        choices.truncate(MAX_CHOICES);
        let (sender, receiver) = mpsc::channel();
        let reply = Arc::new(Reply {
            sender: Mutex::new(Some(sender)),
            notifier: Mutex::new(None),
        });
        let view = Self {
            marked: vec![false; choices.len()],
            choices,
            options,
            reply: Arc::clone(&reply),
        };
        let receiver = ChoiceReceiver {
            receiver,
            handle: ChoiceHandle(reply),
        };
        (view, receiver)
    }

    fn index(&self, item_id: &str) -> Result<usize, ActionError> {
        item_id
            .parse::<usize>()
            .ok()
            .filter(|index| *index < self.choices.len())
            .ok_or_else(|| ActionError::Failed(format!("no choice {item_id:?}")))
    }

    fn row(&self, index: usize, choice: &str) -> ListItem {
        let mut row = ListItem::new(index.to_string(), choice).with_icon(Icon::Glyph {
            name: "text-lines".into(),
        });
        if self.options.multi {
            let marked = self.marked[index];
            if marked {
                row = row.with_accessory(Accessory::Tag {
                    text: "Selected".into(),
                });
            }
            row = row
                .with_action(
                    ActionSpec::new(CHOOSE, if marked { "Unselect" } else { "Select" })
                        .with_shortcut("Enter"),
                )
                .with_action(ActionSpec::new(DONE, "Done").with_shortcut("mod+Enter"));
        } else {
            row = row.with_action(ActionSpec::new(CHOOSE, "Choose").with_shortcut("Enter"));
        }
        row
    }

    /// The marked lines in their order, or the line at `fallback` when none is marked.
    fn marked_or(&self, fallback: usize) -> Vec<String> {
        let marked: Vec<String> = self
            .choices
            .iter()
            .zip(&self.marked)
            .filter(|(_, marked)| **marked)
            .map(|(choice, _)| choice.clone())
            .collect();
        if marked.is_empty() {
            vec![self.choices[fallback].clone()]
        } else {
            marked
        }
    }
}

impl Drop for ChooseView {
    fn drop(&mut self) {
        self.reply.answer(Choice::Cancelled);
    }
}

impl ViewController for ChooseView {
    fn title(&self) -> String {
        self.options
            .prompt
            .clone()
            .filter(|prompt| !prompt.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_TITLE.to_owned())
    }

    fn render(&mut self, _query: &str) -> spellbar_core::View {
        let search = SearchBar {
            placeholder: Some(self.options.prompt.clone().unwrap_or_else(|| {
                if self.options.multi {
                    "Search, then select with ↵".into()
                } else {
                    "Search".into()
                }
            })),
            filtering: true,
            dropdown: None,
        };
        if self.reply.answered() {
            return ListView {
                search,
                empty: Some(EmptyView {
                    title: "No Longer Waiting".into(),
                    description: Some(
                        "The program that asked for this choice stopped waiting for it.".into(),
                    ),
                    icon: Icon::Glyph {
                        name: "list-checks".into(),
                    },
                }),
                ..ListView::default()
            }
            .into();
        }
        let items = self
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| self.row(index, choice))
            .collect();
        ListView {
            search,
            sections: vec![ListSection { title: None, items }],
            empty: Some(EmptyView {
                title: "Nothing to Choose From".into(),
                description: Some("The program gave no lines to choose from.".into()),
                icon: Icon::Glyph {
                    name: "list-checks".into(),
                },
            }),
            ..ListView::default()
        }
        .into()
    }

    fn perform(
        &mut self,
        item_id: &str,
        action_id: &str,
        _context: &ActionContext,
    ) -> Result<Outcome, ActionError> {
        if self.reply.answered() {
            return Ok(ActionOutcome::Pop.into());
        }
        let index = self.index(item_id)?;
        match action_id {
            CHOOSE if self.options.multi => {
                self.marked[index] = !self.marked[index];
                Ok(Outcome::Refresh)
            }
            CHOOSE => {
                self.reply
                    .answer(Choice::Chosen(vec![self.choices[index].clone()]));
                Ok(ActionOutcome::Close.into())
            }
            DONE if self.options.multi => {
                self.reply.answer(Choice::Chosen(self.marked_or(index)));
                Ok(ActionOutcome::Close.into())
            }
            _ => Err(ActionError::Unsupported {
                item: item_id.to_owned(),
                action: action_id.to_owned(),
            }),
        }
    }

    fn attach(&mut self, notifier: ViewNotifier) {
        *self
            .reply
            .notifier
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(notifier);
    }
}

/// Splits what a program wrote into choices: one per line, without line endings (`\n` or
/// `\r\n`) and without empty lines. Invalid UTF-8 is replaced, so a stray byte never loses
/// the whole list.
pub fn parse_choices(input: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(input)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .take(MAX_CHOICES)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use spellbar_core::View;

    use super::*;

    fn titles(view: &View) -> Vec<String> {
        let View::List(list) = view else {
            panic!("a list");
        };
        list.sections
            .iter()
            .flat_map(|section| section.items.iter().map(|item| item.title.clone()))
            .collect()
    }

    fn rows(view: &View) -> Vec<ListItem> {
        let View::List(list) = view else {
            panic!("a list");
        };
        list.sections
            .iter()
            .flat_map(|section| section.items.clone())
            .collect()
    }

    fn lines(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn parses_lines_without_endings_or_blanks() {
        assert_eq!(
            parse_choices(b"one\r\ntwo\n\n  \nthree"),
            ["one", "two", "three"]
        );
        assert_eq!(parse_choices(b"caf\xe9\n"), ["caf\u{fffd}"]);
        assert!(parse_choices(b"").is_empty());
    }

    #[test]
    fn single_choice_answers_once() {
        let (mut view, receiver) =
            ChooseView::new(lines(&["red", "green", "blue"]), ChooseOptions::default());
        assert_eq!(view.title(), "Choose");
        let rendered = view.render("");
        assert_eq!(titles(&rendered), ["red", "green", "blue"]);
        let View::List(list) = &rendered else {
            panic!("a list");
        };
        assert!(list.search.filtering);
        let outcome = view
            .perform("1", CHOOSE, &ActionContext::default())
            .expect("choose");
        assert!(matches!(outcome.into_action(), Some(ActionOutcome::Close)));
        assert_eq!(receiver.wait(), Choice::Chosen(lines(&["green"])));
        // Once answered, the list says so and actions only leave it.
        assert!(titles(&view.render("")).is_empty());
        let again = view
            .perform("0", CHOOSE, &ActionContext::default())
            .expect("leave");
        assert!(matches!(again.into_action(), Some(ActionOutcome::Pop)));
    }

    #[test]
    fn multiple_choice_marks_then_finishes() {
        let options = ChooseOptions {
            prompt: Some("Pick fruit".into()),
            multi: true,
        };
        let (mut view, receiver) = ChooseView::new(lines(&["apple", "pear", "plum"]), options);
        assert_eq!(view.title(), "Pick fruit");
        for id in ["2", "0"] {
            let outcome = view
                .perform(id, CHOOSE, &ActionContext::default())
                .expect("mark");
            assert!(matches!(outcome, Outcome::Refresh));
        }
        let marked = rows(&view.render(""));
        assert_eq!(marked[0].actions[0].title, "Unselect");
        assert_eq!(marked[1].actions[0].title, "Select");
        assert!(
            matches!(&marked[2].accessories[..], [Accessory::Tag { text }] if text == "Selected")
        );
        assert!(receiver.wait_timeout(Duration::ZERO).is_none());
        view.perform("1", DONE, &ActionContext::default())
            .expect("done");
        // Marked lines come back in input order; the selected row only counts without marks.
        assert_eq!(receiver.wait(), Choice::Chosen(lines(&["apple", "plum"])));
    }

    #[test]
    fn done_without_marks_takes_the_selected_row() {
        let options = ChooseOptions {
            prompt: None,
            multi: true,
        };
        let (mut view, receiver) = ChooseView::new(lines(&["a", "b"]), options);
        view.perform("1", DONE, &ActionContext::default())
            .expect("done");
        assert_eq!(receiver.wait(), Choice::Chosen(lines(&["b"])));
    }

    #[test]
    fn closing_the_view_cancels() {
        let (view, receiver) = ChooseView::new(lines(&["a"]), ChooseOptions::default());
        drop(view);
        assert_eq!(receiver.wait(), Choice::Cancelled);
    }

    #[test]
    fn a_handle_cancels_from_outside() {
        let (mut view, receiver) = ChooseView::new(lines(&["a"]), ChooseOptions::default());
        let handle = receiver.handle();
        assert!(!handle.is_answered());
        handle.cancel();
        assert!(handle.is_answered());
        assert_eq!(receiver.wait(), Choice::Cancelled);
        let View::List(list) = view.render("") else {
            panic!("a list");
        };
        assert_eq!(
            list.empty.map(|empty| empty.title).as_deref(),
            Some("No Longer Waiting")
        );
        // A later pick changes nothing.
        handle.cancel();
        let outcome = view
            .perform("0", CHOOSE, &ActionContext::default())
            .expect("leave");
        assert!(matches!(outcome.into_action(), Some(ActionOutcome::Pop)));
    }

    #[test]
    fn unknown_rows_and_actions_fail() {
        let (mut view, _receiver) = ChooseView::new(lines(&["a"]), ChooseOptions::default());
        assert!(
            view.perform("7", CHOOSE, &ActionContext::default())
                .is_err()
        );
        assert!(
            view.perform("x", CHOOSE, &ActionContext::default())
                .is_err()
        );
        assert!(view.perform("0", DONE, &ActionContext::default()).is_err());
    }
}
