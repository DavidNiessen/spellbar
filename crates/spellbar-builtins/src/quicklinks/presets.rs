//! Ready-made quicklinks: search engines and sites people search often. "Browse Quicklink
//! Presets" lists them; adding one copies it into the quicklinks file, where it can be edited
//! like any other.

/// A ready-made quicklink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// Stable identifier.
    pub id: &'static str,
    /// Name of the quicklink it creates.
    pub name: &'static str,
    /// The link, with an argument where the search terms go.
    pub link: &'static str,
    /// Which group it is listed in.
    pub group: Group,
}

/// The groups presets are listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// General web search engines.
    Web,
    /// Reference works: encyclopedias, dictionaries, translation, maps.
    Reference,
    /// Code, packages and documentation.
    Development,
    /// Video, music, shopping and news.
    Media,
}

impl Group {
    /// Every group, in the order they are listed.
    pub const ALL: [Self; 4] = [Self::Web, Self::Reference, Self::Development, Self::Media];

    /// The section title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Web => "Web Search",
            Self::Reference => "Reference",
            Self::Development => "Development",
            Self::Media => "Media & Shopping",
        }
    }
}

const fn preset(id: &'static str, name: &'static str, link: &'static str, group: Group) -> Preset {
    Preset {
        id,
        name,
        link,
        group,
    }
}

/// Every preset.
pub const PRESETS: &[Preset] = &[
    preset(
        "google",
        "Search Google",
        "https://www.google.com/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "duckduckgo",
        "Search DuckDuckGo",
        "https://duckduckgo.com/?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "bing",
        "Search Bing",
        "https://www.bing.com/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "brave",
        "Search Brave",
        "https://search.brave.com/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "ecosia",
        "Search Ecosia",
        "https://www.ecosia.org/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "startpage",
        "Search Startpage",
        "https://www.startpage.com/do/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "kagi",
        "Search Kagi",
        "https://kagi.com/search?q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "google-images",
        "Search Images",
        "https://www.google.com/search?tbm=isch&q={argument name=\"Query\"}",
        Group::Web,
    ),
    preset(
        "wikipedia",
        "Search Wikipedia",
        "https://en.wikipedia.org/w/index.php?search={argument name=\"Query\"}",
        Group::Reference,
    ),
    preset(
        "wiktionary",
        "Define Word",
        "https://en.wiktionary.org/w/index.php?search={argument name=\"Word\"}",
        Group::Reference,
    ),
    preset(
        "google-translate",
        "Translate",
        "https://translate.google.com/?sl=auto&tl={argument name=\"To\" options=\"en,de,fr,es,it,pt,nl,pl,ja,zh-CN\" default=\"en\"}&text={argument name=\"Text\"}",
        Group::Reference,
    ),
    preset(
        "openstreetmap",
        "Search Maps",
        "https://www.openstreetmap.org/search?query={argument name=\"Place\"}",
        Group::Reference,
    ),
    preset(
        "google-maps",
        "Directions",
        "https://www.google.com/maps/dir/?api=1&destination={argument name=\"Destination\"}",
        Group::Reference,
    ),
    preset(
        "wolfram-alpha",
        "Ask Wolfram|Alpha",
        "https://www.wolframalpha.com/input?i={argument name=\"Question\"}",
        Group::Reference,
    ),
    preset(
        "github",
        "Search GitHub",
        "https://github.com/search?q={argument name=\"Query\"}",
        Group::Development,
    ),
    preset(
        "github-repo",
        "Open GitHub Repository",
        "https://github.com/{argument name=\"Owner\"}/{argument name=\"Repository\"}",
        Group::Development,
    ),
    preset(
        "stack-overflow",
        "Search Stack Overflow",
        "https://stackoverflow.com/search?q={argument name=\"Query\"}",
        Group::Development,
    ),
    preset(
        "mdn",
        "Search MDN Web Docs",
        "https://developer.mozilla.org/search?q={argument name=\"Query\"}",
        Group::Development,
    ),
    preset(
        "npm",
        "Search npm",
        "https://www.npmjs.com/search?q={argument name=\"Package\"}",
        Group::Development,
    ),
    preset(
        "crates",
        "Search Crates",
        "https://crates.io/search?q={argument name=\"Crate\"}",
        Group::Development,
    ),
    preset(
        "docs-rs",
        "Open Rust Docs",
        "https://docs.rs/{argument name=\"Crate\"}",
        Group::Development,
    ),
    preset(
        "pypi",
        "Search PyPI",
        "https://pypi.org/search/?q={argument name=\"Package\"}",
        Group::Development,
    ),
    preset(
        "youtube",
        "Search YouTube",
        "https://www.youtube.com/results?search_query={argument name=\"Query\"}",
        Group::Media,
    ),
    preset(
        "reddit",
        "Search Reddit",
        "https://www.reddit.com/search/?q={argument name=\"Query\"}",
        Group::Media,
    ),
    preset(
        "hacker-news",
        "Search Hacker News",
        "https://hn.algolia.com/?q={argument name=\"Query\"}",
        Group::Media,
    ),
    preset(
        "amazon",
        "Search Amazon",
        "https://www.amazon.com/s?k={argument name=\"Product\"}",
        Group::Media,
    ),
    preset(
        "imdb",
        "Search IMDb",
        "https://www.imdb.com/find/?q={argument name=\"Title\"}",
        Group::Media,
    ),
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use spellbar_placeholders::{Arguments, Context, Template, jiff};

    use super::*;
    use crate::quicklinks::link::{LinkKind, Target, resolve};

    struct Nothing;

    impl Context for Nothing {
        fn now(&self) -> jiff::ZonedDateTime {
            "2026-12-12T10:00:00+00:00[UTC]".parse().expect("a time")
        }
        fn clipboard(&self, _offset: usize) -> Option<String> {
            None
        }
        fn selection(&self) -> Option<String> {
            None
        }
        fn snippet(&self, _name: &str) -> Option<String> {
            None
        }
        fn calculate(&self, _expression: &str) -> Option<String> {
            None
        }
        fn random_u64(&self) -> u64 {
            0
        }
    }

    #[test]
    fn every_preset_is_a_valid_web_link_with_an_argument() {
        let ids: HashSet<_> = PRESETS.iter().map(|preset| preset.id).collect();
        assert_eq!(ids.len(), PRESETS.len());
        for preset in PRESETS {
            let template = Template::parse(preset.link);
            assert!(template.diagnostics().is_empty(), "{}", preset.id);
            assert_eq!(LinkKind::of(preset.link), LinkKind::Web, "{}", preset.id);
            let specs = template.arguments();
            assert!(!specs.is_empty(), "{}", preset.id);
            let mut arguments = Arguments::new();
            for spec in &specs {
                let value = spec.options.first().map_or("a b/c", String::as_str);
                arguments.set(spec.id.clone(), value.to_owned());
            }
            let target = resolve(preset.link, &Nothing, &arguments, None).expect(preset.id);
            assert!(matches!(target, Target::Url(_)), "{}", preset.id);
        }
        for group in Group::ALL {
            assert!(PRESETS.iter().any(|preset| preset.group == group));
        }
    }
}
