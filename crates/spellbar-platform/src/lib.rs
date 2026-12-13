//! Operating system integration for Spellbar.
//!
//! Each service has one platform-independent API whose implementation is selected at compile
//! time with `#[cfg(target_os = ...)]`. Services that a platform cannot provide return
//! [`Error::Unsupported`] instead of failing to compile, so callers never need their own `cfg`.
//!
//! - [`apps`]: discover installed applications, launch them, load their icons and watch for
//!   changes (APP-1, APP-2).
//! - [`calendar`]: calendars and their events from EventKit, Windows appointments,
//!   Evolution Data Server and iCalendar files, recurring events expanded (CAL-1).
//! - [`clipboard`]: reading, writing and watching the clipboard (CLIP-1, CLIP-2).
//! - [`color`]: picking a color from the screen, with the system's picker or a capture of
//!   the screen (COLOR-1).
//! - [`contacts`]: contacts from the system's address book and vCard files (CONTACT-1).
//! - [`content_search`]: the contents of files, searched through the index the operating
//!   system keeps: the macOS metadata index, Windows Search, LocalSearch (FILE-6).
//! - [`dictionary`]: definitions from the operating system's dictionary, where it has one
//!   (DICT-1).
//! - [`files`]: file types and icons, and the files the user recently opened (FILE-8).
//! - [`global_shortcuts`]: global shortcuts through the desktop portal on Wayland (BAR-1).
//! - [`insert`]: inserting text into the application in front through the clipboard, which
//!   is put back afterwards, for snippets (SNIP-1).
//! - [`keyboard`]: watching what the user types in any application and sending keystrokes,
//!   for snippet expansion (SNIP-1).
//! - [`ocr`]: recognising text in images with Vision, Windows OCR or Tesseract (FILE-5,
//!   CLIP-3).
//! - [`notifications`]: whether a desktop notification would reach the user, sending one on
//!   Linux, and the alert sound to play when none can (TIMER-1).
//! - [`power`]: whether the computer runs on battery, to pause background work.
//! - [`permissions`]: the privacy permissions macOS asks the user for, and whether the
//!   session is Wayland (SET-2).
//! - [`pim`]: what contacts and calendars share: access to their stores, folders of files.
//! - [`processes`]: running processes with their CPU and memory use and listening ports;
//!   quitting and force quitting them (APP-5).
//! - [`script`]: running script commands with their interpreter, output pipes and the login
//!   shell's `PATH`, and stopping them with everything they started (SCRIPT-1).
//! - [`secrets`]: secrets in the OS credential store.
//! - [`selection`]: the text selected in the application in front, for the `{selection}`
//!   placeholder and AI commands (AI-4).
//! - [`settings`]: the operating system's settings pages, and opening them (SYS-2).
//! - [`shell`]: opening URLs and files with their default application, revealing files.
//! - [`shortcuts`]: the user's automations in the macOS Shortcuts app: listing and running
//!   them with input (SYS-3).
//! - [`system`]: system commands such as lock, sleep, empty trash and dark mode (SYS-1).
//! - [`window`]: moving and sizing the windows of other applications, and switching between
//!   them (WIN-1, WIN-2).

#![warn(missing_docs)]

pub mod apps;
pub mod calendar;
pub mod clipboard;
pub mod color;
pub mod contacts;
pub mod content_search;
pub mod desktop_window;
pub mod dictionary;
mod error;
pub mod files;
pub mod global_shortcuts;
pub mod insert;
pub mod keyboard;
#[cfg(target_os = "macos")]
mod main_thread;
pub mod menus;
pub mod notifications;
pub mod ocr;
pub mod permissions;
pub mod pim;
pub mod power;
#[cfg(target_os = "linux")]
mod process;
pub mod processes;
pub mod script;
pub mod secrets;
pub mod selection;
pub mod settings;
pub mod shell;
pub mod shortcuts;
pub mod system;
pub mod thread;
pub mod window;

pub use error::{Error, Permission, Result};
