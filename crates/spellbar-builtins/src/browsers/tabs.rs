//! Open browser tabs, asked of the browsers with Apple Events on macOS. macOS asks the user
//! once per browser whether Spellbar may control it; browsers that do not run are not asked,
//! so listing tabs never starts one.

use super::locations::Browser;

/// An open tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Its browser.
    pub browser: Browser,
    /// Its window, counted from 1 in the browser's front-to-back order.
    pub window: u32,
    /// Its place in the window, counted from 1.
    pub index: u32,
    /// Its title.
    pub title: String,
    /// Its URL.
    pub url: String,
}

/// The browsers whose tabs can be listed: they answer Apple Events about their tabs.
pub const SCRIPTABLE: [Browser; 6] = [
    Browser::Safari,
    Browser::Chrome,
    Browser::Edge,
    Browser::Brave,
    Browser::Arc,
    Browser::Vivaldi,
];

/// The application name Apple Events address.
fn application(browser: Browser) -> &'static str {
    match browser {
        Browser::Brave => "Brave Browser",
        other => other.name(),
    }
}

/// An AppleScript that prints `window␉tab␉title␉url` for every tab of `browser`, one per
/// line, and nothing when the browser does not run.
pub fn list_script(browser: Browser) -> String {
    let app = application(browser);
    let title = if browser == Browser::Safari {
        "name"
    } else {
        "title"
    };
    format!(
        r#"set output to ""
if application "{app}" is running then
	set separator to character id 9
	set newline to character id 10
	tell application "{app}"
		repeat with w from 1 to (count of windows)
			repeat with t from 1 to (count of tabs of window w)
				set theTab to tab t of window w
				set output to output & (w as text) & separator & (t as text) & separator & ({title} of theTab) & separator & (URL of theTab) & newline
			end repeat
		end repeat
	end tell
end if
return output"#
    )
}

/// An AppleScript that brings `tab` to the front.
pub fn focus_script(tab: &Tab) -> String {
    let app = application(tab.browser);
    let (window, index) = (tab.window, tab.index);
    let select = if tab.browser == Browser::Safari {
        format!("set current tab of window {window} to tab {index} of window {window}")
    } else {
        format!("set active tab index of window {window} to {index}")
    };
    format!(
        r#"tell application "{app}"
	{select}
	set index of window {window} to 1
	activate
end tell"#
    )
}

/// The tabs a [`list_script`] printed.
pub fn parse(browser: Browser, output: &str) -> Vec<Tab> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let window = fields.next()?.trim().parse().ok()?;
            let index = fields.next()?.trim().parse().ok()?;
            // URLs have no tabs; titles may.
            let (title, url) = fields.next()?.rsplit_once('\t')?;
            let (title, url) = (title.to_owned(), url.trim_end().to_owned());
            // AppleScript prints `missing value` for a tab still loading.
            let clean = |text: String| {
                if text == "missing value" {
                    String::new()
                } else {
                    text
                }
            };
            Some(Tab {
                browser,
                window,
                index,
                title: clean(title),
                url: clean(url),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tabs() {
        let output = "1\t1\tSpellbar\thttps://example.com/\n1\t2\tA\ttab\twith tabs\thttps://a.example/\n2\t1\tmissing value\tmissing value\nbad line\n";
        let tabs = parse(Browser::Chrome, output);
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[0].title, "Spellbar");
        // A title may have tabs in it; the URL is last.
        assert_eq!(tabs[1].title, "A\ttab\twith tabs");
        assert_eq!(tabs[1].url, "https://a.example/");
        assert_eq!(tabs[2].title, "");
        assert_eq!(tabs[2].window, 2);
    }

    #[test]
    fn scripts_address_the_browser_and_never_start_it() {
        let script = list_script(Browser::Brave);
        assert!(script.contains("if application \"Brave Browser\" is running then"));
        assert!(script.contains("title of theTab"));
        assert!(list_script(Browser::Safari).contains("name of theTab"));
        let focus = focus_script(&Tab {
            browser: Browser::Safari,
            window: 2,
            index: 3,
            title: String::new(),
            url: String::new(),
        });
        assert!(focus.contains("set current tab of window 2 to tab 3 of window 2"));
    }
}
