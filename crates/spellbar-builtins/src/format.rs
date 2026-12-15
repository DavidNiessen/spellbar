//! Sizes, times and shortcuts as the views show them.

/// `"512 bytes"`, `"1.5 KB"`, `"12 MB"`.
#[allow(
    clippy::cast_precision_loss,
    reason = "sizes are shown with one decimal place at most"
)]
pub(crate) fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return if bytes == 1 {
            "1 byte".into()
        } else {
            format!("{bytes} bytes")
        };
    }
    let mut value = bytes as f64;
    let mut unit = "";
    for name in UNITS {
        value /= 1000.0;
        unit = name;
        if value < 1000.0 {
            break;
        }
    }
    if value < 10.0 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// `"1 word"`, `"3 words"`: a count with its noun, plural with an `s` unless it is one.
pub(crate) fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// A shortcut with the command key, as text for this system: `"⌘N"` on macOS and `"Ctrl+N"`
/// elsewhere, for hints in empty views (the action panel shows its own key caps).
pub(crate) fn mod_shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

pub(crate) fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// `"Now"`, `"5m"`, `"3h"`, `"2d"`, then the date.
pub(crate) fn relative_time(then: i64, now: i64) -> String {
    let seconds = (now - then).max(0) / 1000;
    match seconds {
        0..60 => "Now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        86_400..604_800 => format!("{}d", seconds / 86_400),
        _ => local(then).map_or_else(String::new, |time| time.strftime("%b %-d").to_string()),
    }
}

/// The date and time in the local time zone, such as `"Dec 11, 2026 at 14:05"`.
pub(crate) fn absolute_time(ms: i64) -> String {
    local(ms).map_or_else(String::new, |time| {
        time.strftime("%b %-d, %Y at %H:%M").to_string()
    })
}

pub(crate) fn local(ms: i64) -> Option<jiff::ZonedDateTime> {
    let timestamp = jiff::Timestamp::from_millisecond(ms).ok()?;
    Some(timestamp.to_zoned_datetime(jiff::tz::TimeZone::system()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(format_bytes(1), "1 byte");
        assert_eq!(format_bytes(999), "999 bytes");
        assert_eq!(format_bytes(1500), "1.5 KB");
        assert_eq!(format_bytes(12_000_000), "12 MB");
        assert_eq!(format_bytes(2_500_000_000), "2.5 GB");
    }

    #[test]
    fn recent_times_are_relative() {
        let now = 1_800_000_000_000;
        assert_eq!(relative_time(now, now), "Now");
        assert_eq!(relative_time(now + 5000, now), "Now");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5m");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3h");
        assert_eq!(relative_time(now - 2 * 86_400_000, now), "2d");
        assert!(!relative_time(now - 30 * 86_400_000, now).is_empty());
    }
}
