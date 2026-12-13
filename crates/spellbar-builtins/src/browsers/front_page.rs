//! The web site in front (BAR-15), told from the title of the browser window in front and
//! the browser history Spellbar reads anyway: browsers name their windows after the page's
//! title, which the history stores with its URL. Nothing is asked of the browser itself,
//! so no permission is needed and nothing leaves the computer.

use super::{Browsers, Found, Visit, host_of};

/// Separators browsers put between a page's title and their own name
/// ("Issues · spellbar — Mozilla Firefox").
const SUFFIX_SEPARATORS: [&str; 4] = [" - ", " — ", " – ", " | "];

/// Page titles shorter than this are too generic to tell a page by ("Home").
const MIN_TITLE_CHARS: usize = 5;

/// Words of an application's identifier or name that mark it as a browser.
const BROWSER_WORDS: [&str; 10] = [
    "chrome",
    "msedge",
    "edge",
    "brave",
    "vivaldi",
    "thebrowser",
    "chromium",
    "firefox",
    "safari",
    "arc",
];

/// Whether the application with this identifier or name is one of the browsers Spellbar
/// reads (`firefox`, `com.apple.Safari`, `C:\…\msedge.exe`, "Google Chrome").
pub fn is_browser(app_id: &str, app_name: &str) -> bool {
    [app_id, app_name].iter().any(|text| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| BROWSER_WORDS.contains(&word))
    })
}

/// The host of the newest visited page whose title the window title shows, alone or
/// followed by the browser's name.
pub(crate) fn page_host(visits: &[Found<Visit>], window_title: &str) -> Option<String> {
    let window_title = window_title.trim();
    visits
        .iter()
        .map(|found| &found.entry)
        .filter(|visit| visit.title.trim().chars().count() >= MIN_TITLE_CHARS)
        .find(|visit| {
            let title = visit.title.trim();
            window_title.strip_prefix(title).is_some_and(|rest| {
                rest.is_empty() || SUFFIX_SEPARATORS.iter().any(|sep| rest.starts_with(sep))
            })
        })
        .map(|visit| host_of(&visit.url).to_lowercase())
        .filter(|host| !host.is_empty())
}

impl Browsers {
    /// The host of the page in front, for a window of a browser titled `window_title`:
    /// looked up in the history read last, or read now when that is too old. Blocking: call
    /// it off the UI thread.
    pub fn front_page_host(&self, window_title: &str) -> Option<String> {
        if window_title.trim().is_empty() {
            return None;
        }
        let history = self.recent_history().unwrap_or_else(|| self.read_history());
        page_host(&history, window_title)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Browser;
    use super::*;

    fn visit(title: &str, url: &str) -> Found<Visit> {
        Found {
            browser: Browser::Firefox,
            profile: String::new(),
            entry: Visit {
                url: url.into(),
                title: title.into(),
                visits: 1,
                last_visit_ms: 0,
            },
        }
    }

    #[test]
    fn tells_the_site_from_the_window_title() {
        let visits = [
            visit(
                "Issues · spellbar",
                "https://github.com/acme/spellbar/issues",
            ),
            visit("Home", "https://example.org/"),
            visit("Inbox (3)", "https://mail.example.com/u/0"),
        ];
        let host = |title: &str| page_host(&visits, title);
        assert_eq!(
            host("Issues · spellbar — Mozilla Firefox").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            host("Inbox (3) - Google Chrome").as_deref(),
            Some("mail.example.com")
        );
        assert_eq!(host("Issues · spellbar").as_deref(), Some("github.com"));
        assert_eq!(host("Home - Firefox"), None, "too short to tell");
        assert_eq!(host("Issues · spellbar and more"), None);
        assert_eq!(host(""), None);
    }

    #[test]
    fn knows_browsers_by_identifier_or_name() {
        assert!(is_browser("firefox", "Firefox"));
        assert!(is_browser("com.apple.Safari", ""));
        assert!(is_browser(
            r"C:\Program Files\Microsoft\Edge\msedge.exe",
            ""
        ));
        assert!(is_browser("Google-chrome", ""));
        assert!(is_browser("company.thebrowser.Browser", "Arc"));
        assert!(!is_browser("org.gnome.Archive", "Archive Manager"));
        assert!(!is_browser("code", "Visual Studio Code"));
    }
}
