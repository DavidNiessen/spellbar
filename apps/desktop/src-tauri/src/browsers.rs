//! Browser bookmarks, history and tabs in the desktop app (BROWSE-1): the installed
//! browsers, opening links in them, and asking them for their tabs on macOS.

use std::sync::Arc;

use spellbar_builtins::browsers::{
    Browser, BrowserApp, BrowserHost, BrowserPreferences, Browsers, BrowsersProvider, Folders, Os,
    Tab, commands,
};
use spellbar_builtins::general;
use spellbar_core::providers::ApplicationsProvider;
use spellbar_core::{Icon, SearchEngine};
use spellbar_platform::apps::{self, AppEntry, OpenTarget};

/// Registers bookmarks in root search and the browser commands, and starts reading.
pub fn start(
    engine: &SearchEngine,
    apps: Arc<ApplicationsProvider>,
    settings: &general::Browsers,
) -> Arc<Browsers> {
    let browsers = Browsers::new(
        Arc::new(DesktopHost { apps }),
        Os::current(),
        Folders::of_user(),
    );
    apply(&browsers, settings);
    engine.register(Arc::new(BrowsersProvider::new(&browsers)));
    engine.register(Arc::new(commands(&browsers)));
    browsers.start();
    browsers
}

/// Applies the browser settings.
pub fn apply(browsers: &Arc<Browsers>, settings: &general::Browsers) {
    browsers.set_preferences(BrowserPreferences {
        bookmarks_in_root: settings.bookmarks_in_root,
        history_in_root: settings.history_in_root,
    });
}

/// Carries out what browser commands ask of the app.
struct DesktopHost {
    apps: Arc<ApplicationsProvider>,
}

impl DesktopHost {
    fn entry(&self, browser: Browser) -> Option<AppEntry> {
        browser
            .app_ids()
            .iter()
            .find_map(|id| self.apps.entry_by_app_id(id))
            // Start menu entries on Windows are known by their names.
            .or_else(|| {
                self.apps
                    .find_entry(|entry| entry.name.eq_ignore_ascii_case(browser.name()))
            })
    }
}

impl BrowserHost for DesktopHost {
    fn app(&self, browser: Browser) -> Option<BrowserApp> {
        let entry = self.entry(browser)?;
        Some(BrowserApp {
            icon: Icon::App {
                app_id: entry.id.as_str().to_owned(),
            },
            name: entry.name,
        })
    }

    fn open(&self, browser: Option<Browser>, url: &str) -> Result<(), String> {
        match browser.and_then(|browser| self.entry(browser)) {
            Some(entry) => apps::open_with(&entry, OpenTarget::Url(url)),
            None => spellbar_platform::shell::open_url(url),
        }
        .map_err(|error| error.to_string())
    }

    fn can_list_tabs(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn tabs(&self) -> Result<Vec<Tab>, String> {
        #[cfg(target_os = "macos")]
        {
            use spellbar_builtins::browsers::tabs;

            let mut found = Vec::new();
            let mut refused = Vec::new();
            for browser in tabs::SCRIPTABLE {
                if self.entry(browser).is_none() {
                    continue;
                }
                match osascript(&tabs::list_script(browser)) {
                    Ok(output) => found.extend(tabs::parse(browser, &output)),
                    Err(error) => {
                        log::info!("could not ask {} for its tabs: {error}", browser.name());
                        refused.push(browser.name());
                    }
                }
            }
            if found.is_empty() && !refused.is_empty() {
                return Err(format!(
                    "Allow Spellbar to control {} in System Settings › Privacy & Security › Automation.",
                    refused.join(", ")
                ));
            }
            Ok(found)
        }
        #[cfg(not(target_os = "macos"))]
        Err("Browsers on this system do not tell other apps about their tabs.".into())
    }

    fn focus_tab(&self, tab: &Tab) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            osascript(&spellbar_builtins::browsers::tabs::focus_script(tab)).map(|_| ())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = tab;
            Err("Switching tabs is not available on this system.".into())
        }
    }
}

/// Runs an AppleScript and returns what it printed.
#[cfg(target_os = "macos")]
fn osascript(script: &str) -> Result<String, String> {
    let output = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}
