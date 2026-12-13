//! Dates for the interface: age in the article list, date in the reader.

use chrono::{Datelike as _, Local, TimeZone as _};

/// Short age for the article list: `jetzt`, `5 Min.`, `3 Std.`, `2 T.`,
/// older than a week the date (`03.11.` or `03.11.25` in another year);
/// in English `now`, `5 min`, `3 h`, `2 d`, `3 Nov`, `3 Nov 25`.
pub fn age_label(published: i64, now: i64) -> String {
    let secs = (now - published).max(0);
    match secs {
        0..60 => crate::t!("time.now").into(),
        60..3_600 => crate::t!("time.minutes", n = secs / 60),
        3_600..86_400 => crate::t!("time.hours", n = secs / 3_600),
        86_400..604_800 => crate::t!("time.days", n = secs / 86_400),
        _ => {
            let (Some(date), Some(today)) = (local(published), local(now)) else {
                return String::new();
            };
            if date.year() == today.year() {
                date.format(crate::t!("time.format_day")).to_string()
            } else {
                date.format(crate::t!("time.format_day_year")).to_string()
            }
        }
    }
}

/// Date and time for the reader: `10.12.2026, 14:32` (`10 Dec 2026,
/// 14:32`).
pub fn date_time(ts: i64) -> String {
    local(ts)
        .map(|d| d.format(crate::t!("time.format_date_time")).to_string())
        .unwrap_or_default()
}

/// The year of `ts` (local time): „2024“.
pub fn year(ts: i64) -> String {
    local(ts).map(|d| d.year().to_string()).unwrap_or_default()
}

/// Time only: `14:32`.
pub fn clock(ts: i64) -> String {
    local(ts)
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Calendar days between `ts` and `now` in local time: `0` today, `1`
/// yesterday (never negative).
pub fn days_ago(ts: i64, now: i64) -> i64 {
    match (local(ts), local(now)) {
        (Some(a), Some(b)) => (b.date_naive() - a.date_naive()).num_days().max(0),
        _ => ((now - ts) / 86_400).max(0),
    }
}

/// The heading of a day in „Leicht“: `Heute`, `Gestern`, else the weekday
/// and date (`Dienstag, 08.12.`).
pub fn day_label(days: i64, now: i64) -> String {
    match days {
        0 => crate::t!("time.today").into(),
        1 => crate::t!("time.yesterday").into(),
        _ => local(now - days * 86_400)
            .map(|d| {
                let weekday = match d.weekday() {
                    chrono::Weekday::Mon => crate::t!("time.monday"),
                    chrono::Weekday::Tue => crate::t!("time.tuesday"),
                    chrono::Weekday::Wed => crate::t!("time.wednesday"),
                    chrono::Weekday::Thu => crate::t!("time.thursday"),
                    chrono::Weekday::Fri => crate::t!("time.friday"),
                    chrono::Weekday::Sat => crate::t!("time.saturday"),
                    chrono::Weekday::Sun => crate::t!("time.sunday"),
                };
                format!("{weekday}, {}", d.format(crate::t!("time.format_day")))
            })
            .unwrap_or_default(),
    }
}

fn local(ts: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_opt(ts, 0).single()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alter_in_kurzform() {
        // Mitte Juli 2026: 30 Tage zurück bleibt im selben Jahr.
        let now = 1_784_000_000;
        assert_eq!(age_label(now, now), "jetzt");
        assert_eq!(age_label(now + 30, now), "jetzt", "Zukunft zählt als jetzt");
        assert_eq!(age_label(now - 5 * 60, now), "5 Min.");
        assert_eq!(age_label(now - 3 * 3600 - 59, now), "3 Std.");
        assert_eq!(age_label(now - 2 * 86_400, now), "2 T.");
        let old = age_label(now - 30 * 86_400, now);
        assert!(old.len() == 6 && old.ends_with('.'), "{old}");
        let older = age_label(now - 400 * 86_400, now);
        assert_eq!(older.len(), 8, "{older}");
    }

    #[test]
    fn auf_englisch() {
        crate::i18n::pin_thread(crate::i18n::Lang::En);
        let now = 1_784_000_000;
        assert_eq!(age_label(now, now), "now");
        assert_eq!(age_label(now - 5 * 60, now), "5 min");
        assert_eq!(age_label(now - 3 * 3600, now), "3 h");
        assert_eq!(age_label(now - 2 * 86_400, now), "2 d");
        let old = age_label(now - 30 * 86_400, now);
        assert!(old.ends_with("Jun"), "{old}");
        let text = date_time(1_800_000_000);
        assert!(text.contains("Jan 2027, "), "{text}");
    }

    #[test]
    fn tage_zurueck() {
        let now = 1_784_000_000;
        assert_eq!(days_ago(now, now), 0);
        assert_eq!(days_ago(now + 999, now), 0);
        assert_eq!(days_ago(now - 3 * 86_400, now), 3);
        assert_eq!(day_label(0, now), "Heute");
        assert_eq!(day_label(1, now), "Gestern");
        assert!(day_label(3, now).contains(", "), "{}", day_label(3, now));
    }

    #[test]
    fn datum_mit_zeit() {
        let text = date_time(1_800_000_000);
        assert_eq!(text.len(), "15.01.2027, 08:00".len(), "{text}");
        assert!(text.contains(", "));
        assert_eq!(clock(1_800_000_000).len(), 5);
    }
}
