//! Video call links in events, and which meeting to join next.
//!
//! A link comes from, in this order: a link of a known video call service in the conference
//! fields the source states as such, then in the event's URL, location or description; any web
//! link in the conference fields; any web link in the location, then in the URL field. Descriptions are not searched for other web links:
//! they are full of links to documents and agendas.

use jiff::{SignedDuration, Timestamp};
use spellbar_platform::calendar::{Event, EventStatus};

/// How long before its start a meeting counts as the next one to join over one that runs.
const SOON: SignedDuration = SignedDuration::from_mins(10);

/// A link to join a meeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingLink {
    /// The link.
    pub url: String,
    /// The service, when the link is of a known one: "Zoom", "Google Meet".
    pub service: Option<&'static str>,
}

impl MeetingLink {
    /// "Join Zoom Meeting", or "Join Meeting" for an unknown service.
    pub fn join_title(&self) -> String {
        match self.service {
            Some(service) => format!("Join {service}"),
            None => "Join Meeting".into(),
        }
    }
}

/// The link to join `event`, if it has one.
pub fn meeting_link(event: &Event) -> Option<MeetingLink> {
    let link = |url: String| MeetingLink {
        service: service(&url),
        url,
    };
    let conference: Vec<String> = event
        .conference
        .iter()
        .flat_map(|text| urls(text))
        .collect();
    if let Some(url) = conference.iter().find(|url| service(url).is_some()) {
        return Some(link(url.clone()));
    }
    for text in [&event.url, &event.location, &event.notes] {
        if let Some(url) = urls(text).into_iter().find(|url| service(url).is_some()) {
            return Some(link(url));
        }
    }
    if let Some(url) = conference.into_iter().find(|url| is_web(url)) {
        return Some(link(url));
    }
    [&event.location, &event.url]
        .into_iter()
        .find_map(|text| urls(text).into_iter().find(|url| is_web(url)))
        .map(link)
}

fn is_web(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// The web links in `text`, also in HTML and in `<…>` brackets.
pub(crate) fn urls(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| lower[at..].find(scheme))
        .min()
        .map(|offset| at + offset)
    {
        let rest = &text[start..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '<' | '>' | '"' | '\'' | '`' | '|' | '{' | '}' | '\\' | '^'
                    )
            })
            .unwrap_or(rest.len());
        let mut url = &rest[..end];
        // Sentence punctuation and closing brackets are not part of a link.
        loop {
            let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?']);
            let unbalanced = |open: char, close: char| {
                trimmed.ends_with(close)
                    && trimmed.matches(close).count() > trimmed.matches(open).count()
            };
            let trimmed = if unbalanced('(', ')') || unbalanced('[', ']') {
                &trimmed[..trimmed.len() - 1]
            } else {
                trimmed
            };
            if trimmed.len() == url.len() {
                break;
            }
            url = trimmed;
        }
        if url.len() > "https://".len() {
            found.push(url.replace("&amp;", "&"));
        }
        at = start + end.max(1);
    }
    found
}

/// The known video call service of `url`.
pub(crate) fn service(url: &str) -> Option<&'static str> {
    let rest = url.split_once("://")?.1;
    let split = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(split);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let path = path.to_ascii_lowercase();
    let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    let has_path = path.len() > 1;
    if (is("zoom.us") || is("zoomgov.com"))
        && ["/j/", "/my/", "/w/", "/s/", "/wc/"]
            .iter()
            .any(|prefix| path.starts_with(prefix))
    {
        return Some("Zoom");
    }
    if host == "meet.google.com" && has_path {
        return Some("Google Meet");
    }
    if ((host == "teams.microsoft.com" || host == "teams.microsoft.us")
        && (path.starts_with("/l/meetup-join") || path.starts_with("/meet/")))
        || (host == "teams.live.com" && path.starts_with("/meet/"))
    {
        return Some("Microsoft Teams");
    }
    if is("webex.com") && has_path {
        return Some("Webex");
    }
    if (host == "meet.goto.com"
        || host == "global.gotomeeting.com"
        || host == "app.gotomeeting.com"
        || host == "gotomeet.me")
        && has_path
    {
        return Some("GoTo Meeting");
    }
    if is("whereby.com") && has_path {
        return Some("Whereby");
    }
    if (host == "meet.jit.si" || host == "8x8.vc") && has_path {
        return Some("Jitsi Meet");
    }
    if host == "join.skype.com" && has_path {
        return Some("Skype");
    }
    if is("chime.aws") && has_path {
        return Some("Amazon Chime");
    }
    if host == "app.slack.com" && path.contains("/huddle/") {
        return Some("Slack Huddle");
    }
    if host == "facetime.apple.com" && path.starts_with("/join") {
        return Some("FaceTime");
    }
    None
}

/// The meeting to join at `now`: of the meetings with a link that have not ended and start
/// before `until`, the one whose start is closest to now among those running or starting
/// within ten minutes; else the next one. All-day and cancelled events are no meetings.
pub fn next_meeting(
    events: &[Event],
    now: Timestamp,
    until: Timestamp,
) -> Option<(usize, MeetingLink)> {
    let candidates: Vec<(usize, MeetingLink)> = events
        .iter()
        .enumerate()
        .filter(|(_, event)| {
            !event.all_day
                && event.status != EventStatus::Cancelled
                && event.end > now
                && event.start < until
        })
        .filter_map(|(at, event)| meeting_link(event).map(|link| (at, link)))
        .collect();
    let soon = now.checked_add(SOON).unwrap_or(now);
    let distance = |at: usize| events[at].start.duration_until(now).abs();
    candidates
        .iter()
        .filter(|(at, _)| events[*at].start <= soon)
        .min_by_key(|(at, _)| (distance(*at), events[*at].start))
        .or_else(|| candidates.iter().min_by_key(|(at, _)| events[*at].start))
        .cloned()
}
